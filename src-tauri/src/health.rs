//! Commands for looking after Kite itself: status, activity, backups and removing accounts.

use crate::app::{text, Answer, App};
use kite_core::log::Entry;
use kite_core::store::Counts;
use kite_core::sync::Status;
use kite_core::updates::Updates;
use kite_core::{backup, logins};
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize)]
pub struct AccountHealth {
    id: i64,
    email: String,
    status: Option<Status>,
    checked: Option<i64>,
    counts: Counts,
    /// `None` if its calendar isn't connected.
    calendar: Option<Status>,
    /// Changes to events that Google hasn't received.
    #[serde(rename = "eventChanges")]
    event_changes: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    accounts: Vec<AccountHealth>,
    /// Whether Kite downloads all mail, however old.
    all_mail: bool,
    /// Newest first.
    activity: Vec<Entry>,
    backed_up: Option<i64>,
    /// In bytes.
    size: u64,
    free: u64,
    folder: String,
    /// Of Kite, and whether there is a newer one.
    updates: Updates,
}

#[tauri::command(async)]
pub fn overview(handle: AppHandle, app: State<App>) -> Answer<Overview> {
    let mut accounts = vec![];
    for a in app.store.accounts().map_err(text)? {
        accounts.push(AccountHealth {
            status: app.status.lock().unwrap().get(&a.id).cloned(),
            checked: app.checked.lock().unwrap().get(&a.id).copied(),
            counts: app.store.counts(a.id).map_err(text)?,
            event_changes: app.store.event_changes_waiting(Some(a.id)).map_err(text)?,
            calendar: app.calendar_status.lock().unwrap().get(&a.id).cloned(),
            id: a.id,
            email: a.email,
        });
    }
    Ok(Overview {
        accounts,
        all_mail: app.store.all_mail().map_err(text)?,
        activity: app.store.activity(200).map_err(text)?,
        backed_up: backup::list(&app.folder).first().map(|(_, at)| *at),
        size: std::fs::metadata(backup::database(&app.folder)).map_err(text)?.len(),
        free: backup::free_space(&app.folder).map_err(text)?,
        folder: app.folder.to_string_lossy().into(),
        updates: app.store.updates(&crate::updates::version(&handle)).map_err(text)?,
    })
}

/// What happened while starting, once.
#[tauri::command]
pub fn startup_note(app: State<App>) -> Option<String> {
    app.note.lock().unwrap().take()
}

#[tauri::command(async)]
pub fn back_up(app: State<App>) -> Answer<()> {
    app.store.tend().map_err(text)
}

#[tauri::command(async)]
pub fn retry_downloads(app: State<App>) -> Answer<()> {
    app.store.retry_failed().map_err(text)?;
    app.wake_syncs();
    Ok(())
}

/// Forgets an account on this computer. Its mail in Gmail stays as it is.
#[tauri::command]
pub async fn remove_account(handle: AppHandle, app: State<'_, App>, id: i64) -> Answer<()> {
    let account = app.store.accounts().map_err(text)?.into_iter().find(|a| a.id == id).ok_or("That account is already gone.")?;
    app.stop(id).await;
    let (store, sample) = (app.store.clone(), app.sample);
    let removed = tauri::async_runtime::spawn_blocking(move || {
        store.remove_account(id).map_err(text)?;
        let _ = store.log(None, "user", "Removed an account", None);
        // Should it come back one day, you decide again.
        if let Ok(mut access) = store.assistants() {
            access.accounts.retain(|a| *a != account.email);
            let _ = store.set_assistants(&access);
        }
        let login = if sample { Ok(()) } else { logins::forget(&account.email) };
        // The mail is gone from Kite either way. This also wipes it from the file.
        if let Err(e) = store.compact() {
            let _ = store.log(None, "kite", "Could not shrink the mail file", Some(&e.to_string()));
        }
        login.map_err(|e| format!("The mail was removed, but the login is still in the Keychain: {e}"))
    });
    let result = removed.await.map_err(text)?;
    let _ = handle.emit("mail-changed", ());
    result
}

/// Backs up every hour. The first one waits until Kite has settled.
pub fn tend(handle: AppHandle) {
    let counting = handle.clone();
    std::thread::spawn(move || count_files(&counting));
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        let mut last = String::new();
        loop {
            let problem = handle.state::<App>().store.tend().err().map(text).unwrap_or_default();
            if !problem.is_empty() && problem != last {
                let _ = handle.emit("notice", format!("Kite could not back up. {problem}"));
                let _ = handle.state::<App>().store.log(None, "kite", "Could not back up", Some(&problem));
            }
            last = problem;
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

/// After an upgrade, finds out how many attachments older mail has. In small steps, so nothing waits for it.
fn count_files(handle: &AppHandle) {
    let mut counted = 0;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        match handle.state::<App>().store.count_files(200) {
            Ok(0) => break,
            Ok(n) => counted += n,
            Err(e) => {
                eprintln!("could not count attachments: {e}");
                break;
            }
        }
        // The list on screen is among the first.
        if counted <= 1000 {
            let _ = handle.emit("mail-changed", ());
        }
    }
    if counted > 0 {
        let _ = handle.emit("mail-changed", ());
    }
}

/// Shows a problem when there is no window to show it in.
pub fn complain(problem: &str) {
    eprintln!("{problem}");
    let script = "on run argv\ndisplay alert \"Kite\" message (item 1 of argv)\nend run";
    let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", script, problem]).status();
}
