//! Answers assistants, has the settings for them, and runs `kite mcp`, which they start to get here. See `kite_core::assistants` for what they may do.

use crate::act::{self, now, Undo};
use crate::app::{self, search_gmail, App};
use kite_core::assistants::{self as rules, text, Access, Answer, Given};
use kite_core::actions::{Action, Target};
use kite_core::compose::{Content, Kind};
use kite_core::event_changes::EventChange;
use kite_core::log::Entry;
use kite_core::mcp::{self, Call, Reply};
use kite_core::logins;
use kite_core::store::{Account, SNOOZED};
use serde::Serialize;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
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
                    tokio::time::sleep(Duration::from_secs(1)).await;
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

async fn run(handle: &AppHandle, call: &Call) -> Answer {
    let app = handle.state::<App>();
    let allowed = app.store.allowed(&call.tool)?;
    let (store, given) = (&app.store, Given(&call.arguments));
    let (what, answer) = match call.tool.as_str() {
        "list_accounts" => ("Listed your accounts", rules::list_accounts(store, &allowed)?),
        "search_mail" => ("Searched your mail", search(handle, &allowed, &given).await?),
        "read_conversation" => {
            download(&app, &allowed, &given).await?;
            ("Read a conversation", rules::read_conversation(store, &allowed, &given)?)
        }
        "see_calendar" => ("Looked at your calendar", rules::see_calendar(store, &allowed, &given, now())?),
        "read_event" => ("Read an event", rules::read_event(store, &allowed, &given, now())?),
        "find_free_times" => ("Looked for free times", rules::find_free_times(store, &allowed, &given, now())?),
        "write_draft" => {
            let (account, content) = rules::new_draft(store, &allowed, &given)?;
            ("Wrote a draft", keep_draft(handle, call, account, content)?)
        }
        "write_reply" => {
            let words = rules::as_html(given.needed("text")?);
            let (target, thread) = rules::conversation(store, &allowed, given.needed("conversation")?)?;
            let kind = if given.yes("to_everyone") { Kind::ReplyAll } else { Kind::Reply };
            let (account, answer) = act::start_answer(&app, target.thread, rules::to_answer(&target, &thread)?, kind).await?;
            ("Wrote a reply", keep_draft(handle, call, account, Content { html: words, ..answer })?)
        }
        // These reach the activity list by themselves.
        "archive" | "label" => return sort(handle, &allowed, call),
        "add_event" => return plan(handle, call, "added an event", rules::add_event(store, &allowed, &given, now())?),
        "change_event" => return plan(handle, call, "changed an event", rules::change_event(store, &allowed, &given, now())?),
        "snooze" => return snooze(handle, &allowed, call).await,
        _ => return Err("Kite has no such tool.".into()),
    };
    app.store.log(None, "assistant", &format!("{what} ({})", call.client), None).map_err(text)?;
    Ok(answer)
}

fn conversations(n: usize) -> String {
    if n == 1 { "a conversation".into() } else { format!("{n} conversations") }
}

/// Archives or labels.
fn sort(handle: &AppHandle, allowed: &[Account], call: &Call) -> Answer {
    let (app, given) = (handle.state::<App>(), Given(&call.arguments));
    let found = rules::targets(&app.store, allowed, &given)?;
    // All of it is checked before any of it is done.
    let mut work = vec![];
    for (account, targets) in found {
        let action = if call.tool == "archive" { Action::Archive } else { rules::label_change(&app.store, account, &given)? };
        work.push((targets, action));
    }
    let (mut edits, mut count) = (vec![], 0);
    for (targets, action) in work {
        count += targets.len();
        edits.extend(app.store.act(&targets, &action, "assistant").map_err(text)?);
    }
    let done = if call.tool == "archive" { "archived" } else { "labelled" };
    finish(handle, call, Undo::Labels { what: format!("{} {done} {}", call.client, conversations(count)), edits })
}

async fn snooze(handle: &AppHandle, allowed: &[Account], call: &Call) -> Answer {
    let (app, given) = (handle.state::<App>(), Given(&call.arguments));
    let until = rules::moment(&given, "until")?;
    if until <= now() {
        return Err("`until` has already passed.".into());
    }
    let found = rules::targets(&app.store, allowed, &given)?;
    for account in found.keys() {
        act::ensure_label(&app, *account, SNOOZED).await?;
    }
    let targets: Vec<Target> = found.into_values().flatten().collect();
    let (edits, timers) = app.store.snooze(&targets, until, "assistant").map_err(text)?;
    finish(handle, call, Undo::Timers { what: format!("{} snoozed {}", call.client, conversations(targets.len())), edits, timers })
}

/// Shows a change to your mail at once, says who made it, and lets Z take it back.
fn finish(handle: &AppHandle, call: &Call, undo: Undo) -> Answer {
    let app = handle.state::<App>();
    let (changed, what) = match &undo {
        Undo::Labels { edits, what } => (!edits.is_empty(), what.clone()),
        Undo::Timers { edits, timers, what } => (!edits.is_empty() || !timers.is_empty(), what.clone()),
        _ => (true, call.client.clone()),
    };
    if !changed {
        return Ok(json!({"done": false, "why": "It was so already."}));
    }
    app.undo.lock().unwrap().push(undo);
    act::changed(handle);
    app.wake_syncs();
    let _ = handle.emit("mail-changed", ());
    let _ = handle.emit("notice", format!("{what}. Z undoes it."));
    Ok(json!({"done": true, "note": "The user can undo it in Kite with Z."}))
}

/// The same for a change to your calendar.
fn plan(handle: &AppHandle, call: &Call, done: &str, changes: Vec<EventChange>) -> Answer {
    let what = format!("{} {done}", call.client);
    if !crate::agenda::changed(handle, &handle.state::<App>(), changes, &what) {
        return Ok(json!({"done": false, "why": "It was so already."}));
    }
    let _ = handle.emit("notice", format!("{what}. Z undoes it."));
    Ok(json!({"done": true, "note": "Nobody was invited or told. The user can undo it in Kite with Z."}))
}

fn keep_draft(handle: &AppHandle, call: &Call, account: i64, content: Content) -> Answer {
    handle.state::<App>().store.new_draft(account, &content, now()).map_err(text)?;
    let _ = handle.emit("drafts-changed", ());
    let _ = handle.emit("notice", format!("{} wrote a draft. It is in Drafts, for you to check and send.", call.client));
    Ok(json!({"saved": "In Kite's Drafts. It hasn't been sent: the user has to do that.", "from": content.from, "to": content.to, "cc": content.cc, "subject": content.subject}))
}

/// Gets the older emails of a conversation that aren't on this Mac yet. Without them, what is here still helps.
async fn download(app: &App, allowed: &[Account], given: &Given<'_>) -> Answer<()> {
    let (_, thread) = rules::conversation(&app.store, allowed, given.needed("conversation")?)?;
    if let Some(syncer) = app.syncer(thread.account_id) {
        let _ = tokio::time::timeout(Duration::from_secs(20), syncer.complete_thread(&thread.gmail_id)).await;
    }
    Ok(())
}

/// Looks on this Mac first, and in Gmail if asked to or if only Gmail understands the query.
async fn search(handle: &AppHandle, allowed: &[Account], given: &Given<'_>) -> Answer {
    let app = handle.state::<App>();
    let accounts = given.accounts(allowed)?;
    if !given.yes("all_of_gmail") {
        if let Some((rows, more)) = rules::search(&app.store, &accounts, given)? {
            return rules::found(&app.store, allowed, &rows, more);
        }
    }
    let (query, limit) = (given.needed("query")?, rules::rows_wanted(given)?);
    if accounts.iter().all(|a| app.syncer(a.id).is_none()) {
        return Err("Only Gmail can answer that, and Kite isn't connected to it.".into());
    }
    let (mut rows, mut more) = (vec![], false);
    for account in &accounts {
        let found = search_gmail(app.clone(), Some(account.id), query.into(), None).await?;
        more |= !found.next.is_empty();
        rows.extend(found.rows);
    }
    rows.sort_by_key(|r| -r.date);
    more |= rows.len() > limit;
    rows.truncate(limit);
    rules::found(&app.store, allowed, &rows, more)
}

#[derive(Serialize)]
pub struct Settings {
    access: Access,
    /// Every account there is, to choose from.
    accounts: Vec<String>,
    /// This copy of Kite, which assistants have to start.
    program: String,
    /// What they asked for, newest first.
    recent: Vec<Entry>,
}

#[tauri::command(async)]
pub fn assistants(app: State<App>) -> app::Answer<Settings> {
    let mut recent = app.store.activity(1000).map_err(text)?;
    recent.retain(|e| e.who == "assistant");
    recent.truncate(50);
    Ok(Settings {
        access: app.store.assistants().map_err(text)?,
        accounts: app.store.accounts().map_err(text)?.into_iter().map(|a| a.email).collect(),
        program: std::env::current_exe().map_err(text)?.to_string_lossy().into(),
        recent,
    })
}

#[tauri::command(async)]
pub fn set_assistants(app: State<App>, access: Access) -> app::Answer<()> {
    app.store.set_assistants(&access).map_err(text)
}
