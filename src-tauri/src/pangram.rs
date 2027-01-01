//! Checks an email for AI with Pangram, when you ask for it.

use crate::app::{load, text, Answer, App};
use kite_core::pangram::{self, count, Pangram, Problem, Reason, Verdict, API};
use kite_core::keychain;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::State;

/// Longer texts are only checked once you have agreed, because Pangram charges by length.
const LONG: usize = 2_000;

/// In memory only, by text. The same one is never paid for twice.
#[derive(Default)]
pub struct Checks {
    done: Mutex<HashMap<String, Verdict>>,
    /// Started, but not done yet.
    tasks: Mutex<HashMap<String, String>>,
    /// The sample mailbox stays out of the Keychain.
    sample_key: Mutex<Option<String>>,
}

fn key(app: &App) -> Answer<Option<String>> {
    if app.sample { Ok(app.pangram.sample_key.lock().unwrap().clone()) } else { keychain::load_pangram().map_err(text) }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Checked {
    Done { verdict: Verdict },
    /// Ask whether to go on with this many words.
    Long { words: usize },
    Failed { problem: Problem },
}

/// Checks the words you selected, or else what the sender of this email wrote above the signature and the quoted email.
#[tauri::command]
pub async fn check_for_ai(app: State<'_, App>, thread: i64, message: i64, selected: Option<String>, agreed: bool) -> Answer<Checked> {
    let words = match selected {
        Some(words) => words.trim().to_string(),
        None => {
            let thread = load(&app, thread)?;
            let mail = thread.messages.iter().find(|m| m.id == message).ok_or("That message is no longer here.")?;
            pangram::own_words(&mail.mail)
        }
    };
    let failed = |problem| Ok(Checked::Failed { problem });
    if words.is_empty() {
        return failed(Problem::new(Reason::Other, "There is no text in this email to check."));
    }
    if let Some(verdict) = app.pangram.done.lock().unwrap().get(&words) {
        return Ok(Checked::Done { verdict: verdict.clone() });
    }
    let Some(key) = key(&app)? else {
        return failed(Problem::new(Reason::Key, "Checking for AI needs an API key from Pangram."));
    };
    let length = count(&words);
    let started = app.pangram.tasks.lock().unwrap().get(&words).cloned();
    if length > LONG && !agreed && started.is_none() {
        return Ok(Checked::Long { words: length });
    }
    let result = if app.sample { kite_core::demo::verdict(&key, length) } else { ask(&app, &key, &words, started).await };
    match result {
        Ok(verdict) => {
            app.pangram.done.lock().unwrap().insert(words, verdict.clone());
            Ok(Checked::Done { verdict })
        }
        Err(problem) => failed(problem),
    }
}

async fn ask(app: &App, key: &str, words: &str, started: Option<String>) -> Result<Verdict, Problem> {
    let pangram = Pangram::new(API, key)?;
    let task = match started {
        Some(task) => task,
        None => {
            let task = pangram.start(words).await?;
            app.pangram.tasks.lock().unwrap().insert(words.into(), task.clone());
            task
        }
    };
    let result = pangram.result(&task).await;
    // Anything else is final, or it would be asked about for ever.
    if !matches!(&result, Err(p) if p.reason == Reason::Slow || p.transient) {
        app.pangram.tasks.lock().unwrap().remove(words);
    }
    result
}

#[derive(Serialize)]
pub struct Account {
    key: bool,
    /// What is left, in dollars.
    balance: Option<f64>,
    problem: Option<String>,
}

/// Whether there is a key, and whether it works. The key itself never goes back to the page.
#[tauri::command]
pub async fn pangram_account(app: State<'_, App>) -> Answer<Account> {
    let Some(key) = key(&app)? else { return Ok(Account { key: false, balance: None, problem: None }) };
    let balance = if app.sample {
        kite_core::demo::balance(&key)
    } else {
        match Pangram::new(API, &key) {
            Ok(pangram) => pangram.balance().await,
            Err(problem) => Err(problem),
        }
    };
    Ok(match balance {
        Ok(balance) => Account { key: true, balance, problem: None },
        Err(problem) => Account { key: true, balance: None, problem: Some(problem.message) },
    })
}

/// Keeps the key in the Keychain. Without one, removes it.
#[tauri::command(async)]
pub fn set_pangram_key(app: State<App>, key: Option<String>) -> Answer<()> {
    let key = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    if key.as_ref().is_some_and(|k| !k.bytes().all(|b| b.is_ascii_graphic())) {
        return Err("That doesn't look like an API key: it has spaces or unusual characters in it.".into());
    }
    if app.sample {
        *app.pangram.sample_key.lock().unwrap() = key;
        return Ok(());
    }
    match key {
        Some(key) => keychain::save_pangram(&key),
        None => keychain::delete_pangram(),
    }.map_err(text)
}
