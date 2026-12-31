//! Answers assistants, and runs `kite mcp`, which they start to get here. See `kite_core::assistants` for what they may do.

use crate::app::App;
use kite_core::assistants::{self as rules, text, Answer};
use kite_core::mcp::{self, Call, Reply};
use kite_core::logins;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

/// Speaks with the assistant that started this, until it hangs up.
pub fn go_between() {
    // For trying it with the sample mailbox, which has a folder of its own.
    let folder = std::env::var_os("KITE_FOLDER").map(PathBuf::from).map_or_else(logins::data_dir, Ok);
    let socket = match folder {
        Ok(folder) => mcp::socket(&folder),
        Err(e) => return eprintln!("{e}"),
    };
    let done = mcp::serve(std::io::stdin().lock(), std::io::stdout(), &rules::tools(), rules::INSTRUCTIONS, |call| mcp::pass_on(&socket, &call));
    if let Err(e) = done {
        eprintln!("{e}");
    }
}

/// Waits for calls from `kite mcp`. Each is checked against what you allow at that moment.
pub fn listen(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let path = mcp::socket(&handle.state::<App>().folder);
        // Left behind if Kite crashed. Only one Kite runs in a folder, so nobody is using it.
        let _ = std::fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(e) => return eprintln!("assistants can't reach Kite: {e}"),
        };
        if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            return eprintln!("assistants can't reach Kite: {e}");
        }
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = answer(&handle, stream).await {
                            eprintln!("could not answer an assistant: {e}");
                        }
                    });
                }
                Err(e) => {
                    eprintln!("an assistant could not connect: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    });
}

async fn answer(handle: &AppHandle, stream: UnixStream) -> std::io::Result<()> {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    BufReader::new(read.take(mcp::LONGEST)).read_line(&mut line).await?;
    let reply = match serde_json::from_str::<Call>(&line) {
        Ok(call) => match run(handle, &call).await {
            Ok(answer) => Reply::Done(answer.to_string()),
            Err(why) => Reply::Refused(why),
        },
        Err(_) => Reply::Refused("Kite didn't understand that.".into()),
    };
    write.write_all(format!("{}\n", serde_json::to_string(&reply)?).as_bytes()).await
}

async fn run(handle: &AppHandle, call: &Call) -> Answer<Value> {
    let app = handle.state::<App>();
    let allowed = app.store.allowed(&call.tool)?;
    let (what, answer) = match call.tool.as_str() {
        "list_accounts" => ("Listed your accounts", rules::list_accounts(&app.store, &allowed)?),
        _ => return Err("Kite has no such tool.".into()),
    };
    app.store.log(None, "assistant", &format!("{what} ({})", call.client), None).map_err(text)?;
    Ok(answer)
}
