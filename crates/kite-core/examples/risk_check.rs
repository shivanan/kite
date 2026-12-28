//! Step 1 checks that need a real Google account. A developer tool, not part of the app.
//!
//!   cargo run --example risk_check -- login path/to/client_secret.json
//!   cargo run --example risk_check -- check
//!   cargo run --example risk_check -- send you@example.com   (emails that account itself)

use kite_core::gmail::{Gmail, API};
use kite_core::oauth::{self, OAuthClient};
use kite_core::send::{self, Recovery, SEND_ID_HEADER};
use kite_core::{keychain, Error};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// No secrets here: only when each account signed in.
#[derive(Serialize, Deserialize)]
struct Login {
    email: String,
    signed_in_at: u64,
}

fn log_path() -> Outcome<PathBuf> {
    let dir = PathBuf::from(std::env::var("HOME")?).join("Library/Application Support/kite");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("login-test.json"))
}

fn read_log() -> Outcome<Vec<Login>> {
    match std::fs::read(log_path()?) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[tokio::main]
async fn main() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["login", file] => login(file).await,
        ["check"] => check().await,
        ["send", email] => send_check(email).await,
        _ => Err("usage: login <client_secret.json> | check | send <email>".into()),
    }
}

async fn login(file: &str) -> Outcome {
    let client = OAuthClient::from_google_json(&std::fs::read_to_string(file)?)?;
    println!("Opening Google sign-in in your browser...");
    let (credentials, token) = oauth::login(&client, |url| open::that_detached(url)).await?;
    let email = Gmail::new(API, &token.access_token)?.profile().await?.email_address;
    keychain::save(&email, &credentials)?;

    let mut log = read_log()?;
    log.retain(|l| l.email != email);
    log.push(Login { email: email.clone(), signed_in_at: now() });
    std::fs::write(log_path()?, serde_json::to_vec_pretty(&log)?)?;

    println!("Signed in as {email}. The login is in your Keychain.");
    match token.refresh_token_expires_in {
        Some(s) => println!("WARNING: Google says this login expires in {:.1} days. Is the app still in \"Testing\"?", s as f64 / 86400.0),
        None => println!("Google set no expiry on this login. Run `check` after 8 days to confirm."),
    }
    Ok(())
}

async fn check() -> Outcome {
    let log = read_log()?;
    if log.is_empty() {
        return Err("no accounts yet; run `login` first".into());
    }
    for l in log {
        let days = now().saturating_sub(l.signed_in_at) as f64 / 86400.0;
        match connect(&l.email).await {
            Ok(_) if days > 7.5 => println!("PASS  {}: login still works after {days:.1} days", l.email),
            Ok(_) => println!("WAIT  {}: works after {days:.1} days; needs more than 7.5", l.email),
            Err(e @ Error::LoginExpired(_)) => println!("FAIL  {}: after {days:.1} days: {e}", l.email),
            Err(e) => println!("ERROR {}: {e}", l.email),
        }
    }
    Ok(())
}

async fn connect(email: &str) -> kite_core::Result<Gmail> {
    let token = oauth::refresh(&keychain::load(email)?).await?;
    let gmail = Gmail::new(API, &token.access_token)?;
    gmail.profile().await?;
    Ok(gmail)
}

async fn send_check(email: &str) -> Outcome {
    let gmail = connect(email).await?;
    let send_id = send::new_send_id();
    let message_id = format!("<{send_id}@kite.invalid>");
    let mail = format!(
        "From: {email}\r\nTo: {email}\r\nSubject: Kite send check\r\nMessage-ID: {message_id}\r\n\
         {SEND_ID_HEADER}: {send_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         Kite sent this to check that it can recognise its own sent mail.\r\n"
    );
    let pending = send::prepare(&gmail, mail.as_bytes(), &send_id).await?;
    report("before sending, an unchanged draft is safe to retry", send::recover(&gmail, &pending).await? == Recovery::Retry);

    // Drop the reply, as if the connection was lost right after Gmail accepted it.
    gmail.send_draft(&pending.draft_id).await?;

    let recovered = send::recover(&gmail, &pending).await?;
    report("after a lost reply, the sent copy is found", matches!(recovered, Recovery::Sent { .. }));
    report("sending the same draft twice is refused", matches!(gmail.send_draft(&pending.draft_id).await, Err(Error::NotFound)));
    if let Recovery::Sent { message_id: id } = recovered {
        let kept = gmail.message_headers(&id).await?.header("Message-ID") == Some(&message_id);
        println!("INFO  Gmail kept our Message-ID: {kept}");
    }
    Ok(())
}

fn report(what: &str, ok: bool) {
    println!("{}  {what}", if ok { "PASS" } else { "FAIL" });
}
