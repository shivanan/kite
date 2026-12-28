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
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
struct Key {
    key: String,
    meta: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    repeat: bool,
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
        if let Some(key) = read(press) {
            if let Err(e) = app.emit_to("main", "reader-key", key) {
                eprintln!("could not forward a key press: {e}");
            }
        }
        // Pass it on unchanged so scrolling and copying still work.
        event.as_ptr()
    });
    let monitor =
        unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) };
    // Lives as long as the app.
    std::mem::forget(monitor);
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
    fn names_match_the_browser() {
        assert_eq!(name("j").unwrap(), "j");
        assert_eq!(name("\u{1b}").unwrap(), "Escape");
        assert_eq!(name("\u{19}").unwrap(), "Tab");
        assert!(name("\u{f704}").is_none() && name("").is_none());
    }
}
