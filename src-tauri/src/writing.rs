//! Emails you're writing, each in a window of its own.

use crate::app::{text, Answer};
use kite_core::actions::Target;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const PREFIX: &str = "write-";
const SIZE: (f64, f64) = (620.0, 620.0);

pub fn is_writing(label: &str) -> bool {
    label.starts_with(PREFIX)
}

fn windows(handle: &AppHandle) -> Vec<WebviewWindow> {
    handle.webview_windows().into_values().filter(|w| is_writing(w.label())).collect()
}

/// In points, from the top left of the main screen.
#[derive(Clone, Copy)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Beside the main window if the screen has room, or else as far right as it goes, since emails start on the left.
/// `open` other windows shift it, so that none hides another.
fn place(main: Area, screen: Area, open: usize) -> (f64, f64) {
    const GAP: f64 = 12.0;
    let (width, height) = SIZE;
    let shift = 28.0 * open as f64;
    let right = main.x + main.width + GAP;
    let (furthest, lowest) = (screen.x + screen.width - width, screen.y + screen.height - height);
    let (x, y) = if right <= furthest {
        (right, main.y + shift)
    } else if main.x - screen.x >= width + GAP {
        (main.x - width - GAP, main.y + shift)
    } else {
        (furthest - shift, main.y + main.height - height - shift)
    };
    (x.min(furthest).max(screen.x), y.min(lowest).max(screen.y))
}

fn spot(handle: &AppHandle, open: usize) -> Option<(f64, f64)> {
    let main = handle.get_webview_window("main")?;
    if !main.is_visible().ok()? || main.is_minimized().ok()? {
        return None;
    }
    let scale = main.scale_factor().ok()?;
    let area = |at: tauri::PhysicalPosition<i32>, size: tauri::PhysicalSize<u32>| {
        let (at, size) = (at.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
        Area { x: at.x, y: at.y, width: size.width, height: size.height }
    };
    let screen = main.current_monitor().ok()??;
    let free = screen.work_area();
    Some(place(area(main.outer_position().ok()?, main.outer_size().ok()?), area(free.position, free.size), open))
}

/// Opens a saved draft, or brings its window to the front. One you have just started is `fresh`. `target` is the conversation that "send and mark done" archives.
#[tauri::command]
pub async fn write(handle: AppHandle, id: i64, target: Option<Target>, note: Option<String>, fresh: Option<bool>) -> Answer<()> {
    let label = format!("{PREFIX}{id}");
    if let Some(open) = handle.get_webview_window(&label) {
        return open.show().and_then(|()| open.unminimize()).and_then(|()| open.set_focus()).map_err(text);
    }
    let mut address = Url::parse("http://localhost/compose.html").map_err(text)?;
    address.query_pairs_mut().append_pair("draft", &id.to_string());
    if let Some(target) = target {
        address.query_pairs_mut().append_pair("target", &serde_json::to_string(&target).map_err(text)?);
    }
    if fresh == Some(true) {
        address.query_pairs_mut().append_pair("fresh", "1");
    }
    if let Some(note) = note {
        address.query_pairs_mut().append_pair("note", &note);
    }
    let page = format!("compose.html?{}", address.query().unwrap_or_default());
    let links = handle.clone();
    let ready = Arc::new(tokio::sync::Notify::new());
    let loaded = ready.clone();
    let mut window = WebviewWindowBuilder::new(&handle, &label, WebviewUrl::App(page.into()))
        .title("New email")
        .inner_size(SIZE.0, SIZE.1)
        .min_inner_size(460.0, 380.0)
        // Tauri would keep dropped files to itself, and the page needs to know where they landed.
        .disable_drag_drop_handler()
        .on_navigation(move |url| crate::allow_navigation(&links, url))
        // Shown once there is something in it.
        .visible(false)
        .on_page_load(move |window, load| {
            if load.event() == PageLoadEvent::Finished {
                let _ = window.show().and_then(|()| window.set_focus());
                loaded.notify_one();
            }
        });
    #[cfg(target_os = "macos")]
    {
        window = window
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(16.0, 22.0));
    }
    window = match spot(&handle, windows(&handle).len()) {
        Some((x, y)) => window.position(x, y),
        None => window.center(),
    };
    // The window test keeps the main window on top, which would hide this one.
    #[cfg(debug_assertions)]
    if crate::selftest::enabled() {
        window = window.always_on_top(true);
    }
    let window = window.build().map_err(text)?;
    #[cfg(target_os = "macos")]
    window.run_on_main_thread({
        let window = window.clone();
        move || over_full_screen(&window)
    }).map_err(text)?;
    // The main page ignores the keyboard until then, so that what you type next doesn't act on mail.
    let _ = tokio::time::timeout(Duration::from_secs(5), ready.notified()).await;
    Ok(())
}

/// When Kite fills the screen, an email opens over it instead of on another desktop.
#[cfg(target_os = "macos")]
pub fn over_full_screen(window: &WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    if let Ok(ns) = window.ns_window() {
        // Safe on the main thread, while `window` keeps it alive.
        let ns = unsafe { &*(ns as *const NSWindow) };
        ns.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary);
    }
}

/// Shown in the Window menu and Mission Control.
#[tauri::command]
pub fn name_window(window: WebviewWindow, title: String) -> Answer<()> {
    window.set_title(&title).map_err(text)
}

#[derive(Clone, Serialize)]
struct Written {
    message: Option<String>,
    options: Option<serde_json::Value>,
}

/// The page has saved, sent or discarded its email. The main window says so, and offers to undo it.
#[tauri::command]
pub async fn written(handle: AppHandle, window: WebviewWindow, message: Option<String>, options: Option<serde_json::Value>) -> Answer<()> {
    if !is_writing(window.label()) {
        return Err("Only for windows with an email in them.".into());
    }
    handle.emit_to("main", "written", Written { message, options }).map_err(text)?;
    // Unless you're busy somewhere else.
    if window.is_focused().unwrap_or(false) {
        crate::later::show(&handle);
    }
    window.destroy().map_err(text)
}

/// Asks a window to save its email and close. It stays open if saving fails.
pub fn ask_to_close(handle: &AppHandle, label: &str) {
    // The name goes along because every page hears every event.
    let _ = handle.emit("put-away", label);
}

/// Saves and closes every email being written. Returns `false` if one is still open.
pub async fn close_all(handle: &AppHandle) -> bool {
    for window in windows(handle) {
        ask_to_close(handle, window.label());
    }
    for _ in 0..60 {
        if windows(handle).is_empty() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tauri::command]
pub async fn put_away(handle: AppHandle) -> Answer<()> {
    if close_all(&handle).await {
        return Ok(());
    }
    Err("An email you're writing could not be saved. Close its window first.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_windows_stay_off_the_email_and_on_the_screen() {
        let area = |x, y, width, height| Area { x, y, width, height };
        let main = area(100.0, 50.0, 1440.0, 900.0);
        assert_eq!(place(main, area(0.0, 25.0, 2560.0, 1400.0), 0), (1552.0, 50.0), "beside it");
        assert_eq!(place(area(1000.0, 50.0, 1440.0, 900.0), area(0.0, 25.0, 2560.0, 1400.0), 0), (368.0, 50.0), "or on the left");
        let small = area(0.0, 25.0, 1920.0, 1055.0);
        assert_eq!(place(area(240.0, 60.0, 1440.0, 900.0), small, 0), (1300.0, 340.0), "or as far right as it goes");
        assert_eq!(place(area(240.0, 60.0, 1440.0, 900.0), small, 1), (1272.0, 312.0), "not exactly over the last one");
        let (x, y) = place(area(-900.0, 700.0, 1000.0, 900.0), small, 60);
        assert!((0.0..=1300.0).contains(&x) && (25.0..=460.0).contains(&y), "always reachable: {x}, {y}");
    }
}
