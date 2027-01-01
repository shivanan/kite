//! Keeps shortcuts working while an email has focus.
//!
//! The email frame runs no scripts, so key presses inside it never reach Kite's page.
//! This reads them natively and forwards them; the page uses them only when the frame has focus.
#![cfg(target_os = "macos")]

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use serde::Serialize;
use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};

/// Whether an email has focus. The page keeps this up to date.
pub static READING: AtomicBool = AtomicBool::new(false);
/// Whether the main window is in front, rather than the print window.
pub static IN_FRONT: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Serialize)]
struct Key {
    key: String,
    meta: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    repeat: bool,
    /// It stopped here, so the page is the only one to hear of it.
    caught: bool,
}

/// Call once, on the main thread.
pub fn forward(app: AppHandle) {
    let last = Cell::new(None);
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
        let press = unsafe { event.as_ref() };
        // WebKit sends a key again when the page leaves it unhandled. The copy keeps its timestamp.
        let id = Some((press.timestamp(), press.keyCode()));
        if last.replace(id) == id {
            return event.as_ptr();
        }
        // Typing in the print window is not meant for the main one.
        if !IN_FRONT.load(Ordering::Relaxed) {
            return event.as_ptr();
        }
        let mut ours = false;
        if let Some(mut key) = read(press) {
            ours = READING.load(Ordering::Relaxed) && is_shortcut(&key);
            key.caught = ours;
            if let Err(e) = app.emit_to("main", "reader-key", key) {
                eprintln!("could not forward a key press: {e}");
            }
        }
        // Shortcuts stop here, or macOS would beep or Tab would leave the email.
        // Everything else passes on unchanged, so scrolling and copying still work.
        if ours { std::ptr::null_mut() } else { event.as_ptr() }
    });
    let monitor =
        unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) };
    // Lives as long as the app.
    std::mem::forget(monitor);
}

fn is_shortcut(key: &Key) -> bool {
    match (key.meta, key.ctrl, key.alt) {
        (true, false, true) => key.key == "0",
        (true, false, false) => "koOpPfFuU=+-_0)/;".contains(&key.key) || matches!(key.key.as_str(), "K" | "Z"),
        (false, true, false) => key.key.chars().all(|c| c.is_ascii_digit()),
        (false, false, false) => !matches!(key.key.as_str(), " " | "ArrowUp" | "ArrowDown"),
        _ => false,
    }
}

fn read(event: &NSEvent) -> Option<Key> {
    let flags = event.modifierFlags();
    let has = |f| flags.contains(f);
    Some(Key {
        key: name(&event.charactersIgnoringModifiers()?.to_string())?,
        meta: has(NSEventModifierFlags::Command),
        ctrl: has(NSEventModifierFlags::Control),
        alt: has(NSEventModifierFlags::Option),
        shift: has(NSEventModifierFlags::Shift),
        repeat: event.isARepeat(),
        caught: false,
    })
}

/// Translates to the names browsers use for `KeyboardEvent.key`.
fn name(chars: &str) -> Option<String> {
    let name = match chars.chars().next()? {
        '\r' | '\u{3}' => "Enter",
        '\t' | '\u{19}' => "Tab",
        '\u{1b}' => "Escape",
        '\u{7f}' => "Backspace",
        '\u{f700}' => "ArrowUp",
        '\u{f701}' => "ArrowDown",
        '\u{f702}' => "ArrowLeft",
        '\u{f703}' => "ArrowRight",
        '\u{f704}'..='\u{f8ff}' => return None,
        _ => chars,
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn scrolling_and_copying_are_left_to_macos() {
        let key = |key: &str, meta| super::Key { key: key.into(), meta, ctrl: false, alt: false, shift: false, repeat: false, caught: false };
        assert!(super::is_shortcut(&key("j", false)) && super::is_shortcut(&key("Tab", false)) && super::is_shortcut(&key("k", true)));
        assert!(!super::is_shortcut(&key(" ", false)) && !super::is_shortcut(&key("c", true)) && !super::is_shortcut(&key("q", true)));
        assert!(super::is_shortcut(&key("Z", true)) && !super::is_shortcut(&key("z", true)));
    }

    #[test]
    fn names_match_the_browser() {
        assert_eq!(name("j").unwrap(), "j");
        assert_eq!(name("\u{1b}").unwrap(), "Escape");
        assert_eq!(name("\u{19}").unwrap(), "Tab");
        assert!(name("\u{f704}").is_none() && name("").is_none());
    }
}
