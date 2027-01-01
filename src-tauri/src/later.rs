//! Commands for what happens later: snooze, reminders, splits, snippets, and staying open for them.

use crate::act::{changed, ensure_label, Undo};
use crate::app::{text, Answer, App};
use kite_core::actions::Target;
use kite_core::compose::State;
use kite_core::snippets::Snippet;
use kite_core::splits::{GmailTab, Split};
use kite_core::store::SNOOZED;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Emitter, Manager};

/// Takes conversations out of the inbox until `until`, in milliseconds since 1970.
#[tauri::command]
pub async fn snooze(handle: AppHandle, app: tauri::State<'_, App>, targets: Vec<Target>, until: i64, what: String) -> Answer<bool> {
    if until <= crate::act::now() {
        return Err("Choose a time in the future.".into());
    }
    for account in app.store.accounts().map_err(text)? {
        if targets.iter().any(|t| matches!(app.store.labels_on(&[*t]), Ok(Some((a, _))) if a == account.id)) {
            ensure_label(&app, account.id, SNOOZED).await?;
        }
    }
    let (edits, timers) = app.store.snooze(&targets, until, "user").map_err(text)?;
    remember(&handle, &app, Undo::Timers { edits, timers, what })
}

/// Brings snoozed conversations back now and forgets reminders.
#[tauri::command(async)]
pub fn cancel_timers(handle: AppHandle, app: tauri::State<App>, targets: Vec<Target>, what: String) -> Answer<bool> {
    let (edits, timers) = app.store.cancel_timers(&targets, "user").map_err(text)?;
    remember(&handle, &app, Undo::Timers { edits, timers, what })
}

fn remember(handle: &AppHandle, app: &App, undo: Undo) -> Answer<bool> {
    if matches!(&undo, Undo::Timers { edits, timers, .. } if edits.is_empty() && timers.is_empty()) {
        return Ok(false);
    }
    app.undo.lock().unwrap().push(undo);
    changed(handle);
    app.wake_syncs();
    Ok(true)
}

#[tauri::command(async)]
pub fn splits(app: tauri::State<App>, account: Option<i64>) -> Answer<Vec<Split>> {
    app.store.splits(account).map_err(text)
}

#[tauri::command(async)]
pub fn add_split(app: tauri::State<App>, name: String, query: String) -> Answer<i64> {
    app.store.add_split(&name, &query).map_err(text)
}

#[tauri::command(async)]
pub fn gmail_tabs(app: tauri::State<App>) -> Answer<Vec<GmailTab>> {
    app.store.gmail_tabs().map_err(text)
}

#[tauri::command(async)]
pub fn set_gmail_tabs(app: tauri::State<App>, names: Vec<String>) -> Answer<()> {
    app.store.set_gmail_tabs(&names).map_err(text)
}

#[tauri::command(async)]
pub fn remove_split(app: tauri::State<App>, id: i64) -> Answer<()> {
    app.store.remove_split(id).map_err(text)
}

#[tauri::command(async)]
pub fn snippets(app: tauri::State<App>) -> Answer<Vec<Snippet>> {
    app.store.snippets().map_err(text)
}

#[tauri::command(async)]
pub fn save_snippet(app: tauri::State<App>, id: Option<i64>, name: String, html: String) -> Answer<()> {
    app.store.save_snippet(id, &name, &html).map_err(text)
}

#[tauri::command(async)]
pub fn delete_snippet(app: tauri::State<App>, id: i64) -> Answer<()> {
    app.store.delete_snippet(id).map_err(text)
}

// Staying open

const QUIT: &str = "quit";
const UPDATES: &str = "updates";
static ASKED: AtomicBool = AtomicBool::new(false);

/// The usual menu, with a check for updates below About, and a Quit that can warn first. The system's own Quit item can't be stopped.
pub fn menu(handle: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(handle)?;
    if let Some(app_menu) = menu.items()?.first().and_then(|m| m.as_submenu().cloned()) {
        app_menu.insert(&MenuItem::with_id(handle, UPDATES, "Check for Updates…", true, None::<&str>)?, 1)?;
        let last = app_menu.items()?.len().saturating_sub(1);
        app_menu.remove_at(last)?;
        app_menu.append(&MenuItem::with_id(handle, QUIT, "Quit Kite", true, Some("CmdOrCtrl+Q"))?)?;
    }
    Ok(menu)
}

pub fn on_menu(handle: &AppHandle, id: &str) {
    if id == UPDATES {
        show(handle);
        let _ = handle.emit_to("main", "check-for-updates", ());
    }
    if id != QUIT {
        return;
    }
    let count = handle.state::<App>().store.scheduled().unwrap_or(0);
    // Asking again means yes, so a stuck window can't keep Kite open.
    if ASKED.swap(true, Ordering::Relaxed) {
        return handle.exit(0);
    }
    if count == 0 {
        return save_and_quit(handle);
    }
    show(handle);
    let _ = handle.emit("quit-asked", count);
}

/// What you're writing is saved first, and what you've just sent goes out.
fn save_and_quit(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let problem = if crate::writing::close_all(&handle).await {
            match send_rest(&handle).await {
                Ok(()) => return handle.exit(0),
                Err(problem) => problem,
            }
        } else {
            "An email you're writing could not be saved. Quit again to quit without it.".into()
        };
        show(&handle);
        let _ = handle.emit("notice", problem);
        // Changing your mind brings the question back later.
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        ASKED.store(false, Ordering::Relaxed);
    });
}

/// Sends the emails that are still in their undo window: you did send them. An error says why Kite should stay open.
/// Quitting again doesn't wait for this.
pub async fn send_rest(handle: &AppHandle) -> Answer<()> {
    let app = handle.state::<App>();
    send_events(handle).await;
    let waiting = app.store.send_all_now(crate::act::now()).map_err(text)?;
    if waiting.is_empty() {
        return Ok(());
    }
    show(handle);
    let _ = handle.emit("notice", "Sending your email before Kite quits…");
    changed(handle);
    // A large attachment can take a while.
    for _ in 0..600 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let mut left = vec![];
        for id in &waiting {
            left.extend(app.store.draft(*id).map_err(text)?);
        }
        if left.is_empty() {
            return Ok(());
        }
        if !left.iter().any(|d| matches!(d.state, State::Queued | State::Sending)) {
            return Err("An email could not be sent, so Kite stayed open. It is in Drafts, with the reason.".into());
        }
    }
    Err("Your email hasn't gone out yet, so Kite stayed open. Check your connection, or quit again to quit anyway.".into())
}

/// Changes to events go out as well. They are kept if they can't, so they never hold Kite open for long.
async fn send_events(handle: &AppHandle) {
    let app = handle.state::<App>();
    let left = || app.store.event_changes_waiting(None).unwrap_or(0) > 0;
    if !left() || app.store.send_events_now().is_err() {
        return;
    }
    app.wake_event_senders();
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if !left() {
            return;
        }
    }
}

/// The answer to the warning.
#[tauri::command]
pub fn quit(handle: AppHandle, yes: bool) {
    ASKED.store(yes, Ordering::Relaxed);
    if yes {
        save_and_quit(&handle);
    }
}

pub fn show(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show().and_then(|()| window.unminimize()).and_then(|()| window.set_focus());
    }
}

/// macOS slows down apps without a visible window, which would make timers late. The Mac can still sleep.
#[cfg(target_os = "macos")]
pub fn stay_awake() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let reason = NSString::from_str("Mail due later");
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &reason);
    // It lasts as long as this object does.
    std::mem::forget(activity);
}
