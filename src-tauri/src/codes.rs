//! One-time codes and sign-in links from new mail: the cards above the inbox, and Cmd+Shift+C from any app.

use crate::act::now;
use crate::app::{text, Answer, App};
use kite_core::codes::{self, Found, What};
use kite_core::mail::Mail;
use kite_core::people;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Listener, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::Notify;

const SHORTCUT: &str = "Command+Shift+C";
/// How long a copied code stays on the clipboard.
const KEEP: Duration = Duration::from_secs(90);

#[derive(Default)]
pub struct Codes {
    /// What each recent email has. An email never changes, so it is read once.
    known: Mutex<HashMap<i64, Option<Found>>>,
    /// Cmd+Shift+C is Kite's at the moment, in every app.
    everywhere: AtomicBool,
    changed: Notify,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    thread: i64,
    message: i64,
    account_id: i64,
    sender: String,
    initials: String,
    tone: &'static str,
    /// When it arrived.
    date: i64,
    #[serde(flatten)]
    found: Found,
}

impl Card {
    pub fn new(thread: i64, message: i64, account_id: i64, mail: &Mail, found: Found) -> Self {
        Self { thread, message, account_id, sender: mail.from_name.clone(), initials: people::initials(&mail.from_name), tone: people::sender_tone(mail, &[]), date: mail.date, found }
    }
}

#[derive(Serialize)]
pub struct Tray {
    cards: Vec<Card>,
    /// The shortcut works from any app.
    everywhere: bool,
}

/// What still works, newest first. A sender's newest code replaces the ones before it.
fn cards(app: &App) -> Answer<Vec<Card>> {
    let now = now();
    let recent = app.store.recent_mail(now - codes::RECENT).map_err(text)?;
    let mut known = app.codes.known.lock().unwrap();
    known.retain(|id, _| recent.iter().any(|r| r.message == *id));
    let mut cards: Vec<Card> = vec![];
    let mut seen = vec![];
    for r in recent {
        let found = known.entry(r.message).or_insert_with(|| codes::find(&r.mail)).clone();
        let Some(found) = found else { continue };
        let source = (r.account, r.mail.from_addr.clone(), found.name);
        if seen.contains(&source) {
            continue;
        }
        seen.push(source);
        if found.until > now {
            cards.push(Card::new(r.thread, r.message, r.account, &r.mail, found));
        }
    }
    Ok(cards)
}

#[tauri::command(async)]
pub fn recent_codes(app: State<App>) -> Answer<Tray> {
    Ok(Tray { cards: cards(&app)?, everywhere: app.codes.everywhere.load(Ordering::Relaxed) })
}

/// Copies a code or link, and takes it off the clipboard again later.
#[tauri::command(async)]
pub fn copy_secret(secret: String) {
    clipboard::copy(&secret);
}

/// Follows the inbox. The shortcut belongs to Kite only while there is a code to copy, because other apps use it too.
pub fn watch(handle: AppHandle) {
    let listener = handle.clone();
    handle.listen("mail-changed", move |_| listener.state::<App>().codes.changed.notify_one());
    tauri::async_runtime::spawn(async move {
        loop {
            let app = handle.state::<App>();
            let next = cards(&app).unwrap_or_default().iter().filter(|c| matches!(c.found.what, What::Code { .. })).map(|c| c.found.until).min();
            claim(&handle, next.is_some());
            let wait = next.map_or(Duration::from_secs(3600), |until| Duration::from_millis((until - now()).max(0) as u64 + 100));
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = app.codes.changed.notified() => {}
            }
        }
    });
}

fn claim(handle: &AppHandle, wanted: bool) {
    let everywhere = &handle.state::<App>().codes.everywhere;
    // Tests must leave your keyboard alone.
    if everywhere.load(Ordering::Relaxed) == wanted || crate::notify::tested() {
        return;
    }
    let shortcuts = handle.global_shortcut();
    let done = if wanted { shortcuts.register(SHORTCUT) } else { shortcuts.unregister(SHORTCUT) };
    match done {
        Ok(()) => {
            everywhere.store(wanted, Ordering::Relaxed);
            let _ = handle.emit("codes-changed", ());
        }
        // Another app may have it. It still works inside Kite.
        Err(e) => eprintln!("could not change the shortcut for codes: {e}"),
    }
}

pub fn shortcut() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new().with_handler(|handle, _, event| {
        if event.state != ShortcutState::Pressed {
            return;
        }
        // In Kite's own window it is for the email you are reading.
        if handle.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false)) {
            let _ = handle.emit("copy-code", ());
            return;
        }
        let newest = cards(&handle.state::<App>()).unwrap_or_default().into_iter().find_map(|c| match c.found.what {
            What::Code { value, .. } => Some((c.sender, value)),
            What::Link { .. } => None,
        });
        if let Some((sender, value)) = newest {
            clipboard::copy(&value);
            crate::hud::show(handle, &format!("Copied the code from {sender}"), "The clipboard clears in 90 seconds");
        }
    }).build()
}

pub mod clipboard {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::{ns_string, NSString};

    /// Tests have a clipboard of their own, so that yours keeps what is on it.
    fn board() -> Retained<NSPasteboard> {
        if crate::notify::tested() { NSPasteboard::pasteboardWithName(ns_string!("app.kite.mail.test")) } else { NSPasteboard::generalPasteboard() }
    }

    pub fn copy(secret: &str) {
        let board = board();
        board.clearContents();
        // SAFETY: a constant that AppKit provides.
        board.setString_forType(&NSString::from_str(secret), unsafe { NSPasteboardTypeString });
        // Clipboard managers leave these out of their history (nspasteboard.org).
        board.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"));
        board.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.TransientType"));
        let copied = board.changeCount();
        std::thread::spawn(move || {
            std::thread::sleep(super::KEEP);
            clear(copied);
        });
    }

    /// Unless something else was copied since.
    fn clear(copied: isize) {
        let board = board();
        if board.changeCount() == copied {
            board.clearContents();
        }
    }

    #[cfg(debug_assertions)]
    pub fn read() -> String {
        assert!(crate::notify::tested());
        // SAFETY: a constant that AppKit provides.
        board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()).unwrap_or_default()
    }

    /// As if the time was up, after something else was copied or not.
    #[cfg(debug_assertions)]
    pub fn time_is_up(other: bool) -> String {
        assert!(crate::notify::tested());
        let count = board().changeCount();
        clear(if other { count - 1 } else { count });
        read()
    }
}
