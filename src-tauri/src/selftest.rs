//! Debug builds only: drives the real window with real key and mouse events.
//! Run with KITE_SELFTEST=1.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_foundation::{NSPoint, NSProcessInfo, NSString};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Url, WebviewWindow};

static LINKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static REMOTE_LOADS: AtomicUsize = AtomicUsize::new(0);
static IMAGE_LOADS: AtomicUsize = AtomicUsize::new(0);

pub fn enabled() -> bool {
    std::env::var_os("KITE_SELFTEST").is_some()
}

pub fn record_link(url: &Url) {
    LINKS.lock().unwrap().push(url.to_string());
}

pub fn record_image() {
    IMAGE_LOADS.fetch_add(1, Ordering::SeqCst);
}

#[tauri::command]
pub fn selftest_image_loads() -> usize {
    IMAGE_LOADS.load(Ordering::SeqCst)
}

/// Returns the port of a local server that counts every connection, or `None` outside a self-test.
#[tauri::command]
pub fn selftest_start(window: WebviewWindow) -> Option<u16> {
    if !enabled() {
        return None;
    }
    // macOS stops drawing covered windows, which would stall the timing checks.
    window.set_always_on_top(true).unwrap();
    window.set_focus().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            REMOTE_LOADS.fetch_add(1, Ordering::SeqCst);
            let _ = (&stream).write_all(b"HTTP/1.1 204 No Content\r\n\r\n");
        }
    });
    Some(port)
}

/// The main window, or the one called `label`.
fn aim(window: WebviewWindow, label: Option<String>) -> Option<WebviewWindow> {
    label.map_or(Some(window.clone()), |label| window.get_webview_window(&label))
}

/// What quitting does before Kite closes.
#[tauri::command]
pub async fn selftest_send_rest(app: AppHandle) -> Result<(), String> {
    crate::later::send_rest(&app).await
}

/// The label of the window with an email's source.
#[tauri::command]
pub fn selftest_source(app: AppHandle) -> Option<String> {
    app.webview_windows().into_keys().find(|l| l.starts_with("source-"))
}

/// Chooses something from the Kite menu in the menu bar, and returns all that is in it.
#[tauri::command]
pub fn selftest_menu(choose: String) -> Vec<String> {
    let menu = MainThreadMarker::new().and_then(|m| NSApplication::sharedApplication(m).mainMenu()).and_then(|m| m.itemAtIndex(0)).and_then(|i| i.submenu()).unwrap();
    let titles: Vec<_> = (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)).map(|i| i.title().to_string()).collect();
    if let Some(at) = titles.iter().position(|t| *t == choose) {
        menu.performActionForItemAtIndex(at as isize);
    }
    titles
}

/// The names of every window with an email being written.
#[tauri::command]
pub fn selftest_windows(app: AppHandle) -> Vec<String> {
    let mut all: Vec<_> = app.webview_windows().into_keys().filter(|l| crate::writing::is_writing(l)).collect();
    all.sort_by_key(|l| (l.len(), l.clone()));
    all
}

/// Whether Cmd+` can reach a window, and where its left edge is. macOS handles that key before any app sees it,
/// so pretend key presses can't try it.
#[tauri::command]
pub async fn selftest_reachable(app: AppHandle, label: String) -> Option<(bool, f64)> {
    let window = app.get_webview_window(&label)?;
    let (send, answer) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let ns = unsafe { &*(window.ns_window().unwrap() as *const NSWindow) };
        let skipped = ns.collectionBehavior().contains(objc2_app_kit::NSWindowCollectionBehavior::IgnoresCycle);
        let _ = send.send((!skipped && !ns.isExcludedFromWindowsMenu() && ns.canBecomeKeyWindow(), ns.frame().origin.x));
    }).ok()?;
    answer.recv().ok()
}

/// What a script in another window's page returns, as JSON.
#[tauri::command]
pub async fn selftest_ask(app: AppHandle, label: String, script: String) -> Option<String> {
    assert!(enabled());
    let (send, answer) = std::sync::mpsc::channel();
    app.get_webview_window(&label)?.eval_with_callback(script, move |said| drop(send.send(said))).ok()?;
    answer.recv_timeout(std::time::Duration::from_secs(2)).ok()
}

fn post(window: &WebviewWindow, make: impl Fn(&NSWindow, f64) -> Option<objc2::rc::Retained<NSEvent>> + Send + 'static) {
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let main = MainThreadMarker::new().unwrap();
            let ns = unsafe { &*(target.ns_window().unwrap() as *const NSWindow) };
            let now = NSProcessInfo::processInfo().systemUptime();
            NSApplication::sharedApplication(main).postEvent_atStart(&make(ns, now).unwrap(), false);
        })
        .unwrap();
}

#[tauri::command]
pub fn selftest_key(window: WebviewWindow, key: String, code: u16, mods: String, label: Option<String>) {
    assert!(enabled());
    let Some(window) = aim(window, label) else { return };
    for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
        let text = key.clone();
        let mut flags = NSEventModifierFlags::empty();
        for (name, flag) in [("cmd", NSEventModifierFlags::Command), ("shift", NSEventModifierFlags::Shift), ("alt", NSEventModifierFlags::Option), ("ctrl", NSEventModifierFlags::Control)] {
            flags.set(flag, mods.contains(name));
        }
        // As a real keyboard does: Ctrl+N is the 14th control character.
        let typed = if mods.contains("ctrl") { key.chars().map(|c| (c as u8 & 0x1f) as char).collect() } else { key.clone() };
        post(&window, move |ns, now| {
            let (typed, text) = (NSString::from_str(&typed), NSString::from_str(&text));
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind, NSPoint::new(0.0, 0.0), flags, now, ns.windowNumber(), None, &typed, &text, false, code,
            )
        });
    }
}

/// `x` and `y` are page coordinates from the top left.
#[tauri::command]
pub fn selftest_click(window: WebviewWindow, x: f64, y: f64, shift: Option<bool>, label: Option<String>) {
    assert!(enabled());
    let Some(window) = aim(window, label) else { return };
    let flags = if shift == Some(true) { NSEventModifierFlags::Shift } else { NSEventModifierFlags::empty() };
    for (kind, pressure) in [(NSEventType::LeftMouseDown, 1.0), (NSEventType::LeftMouseUp, 0.0)] {
        post(&window, move |ns, now| {
            let height = ns.contentView().unwrap().frame().size.height;
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, NSPoint::new(x, height - y), flags, now, ns.windowNumber(), None, 0, 1, pressure,
            )
        });
    }
}

/// Drags the mouse from one place to another. Page coordinates from the top left.
#[tauri::command]
pub async fn selftest_drag(window: WebviewWindow, from: (f64, f64), to: (f64, f64), label: String) {
    assert!(enabled());
    let Some(window) = aim(window, Some(label)) else { return };
    let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    for (kind, (x, y)) in [
        (NSEventType::LeftMouseDown, from), (NSEventType::LeftMouseDragged, middle), (NSEventType::LeftMouseDragged, to), (NSEventType::LeftMouseUp, to),
    ] {
        post(&window, move |ns, now| {
            let height = ns.contentView().unwrap().frame().size.height;
            let pressure = if kind == NSEventType::LeftMouseUp { 0.0 } else { 1.0 };
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, NSPoint::new(x, height - y), NSEventModifierFlags::empty(), now, ns.windowNumber(), None, 0, 1, pressure,
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

/// Where the test has got to, for when it hangs. Run with KITE_TRACE=1 to see it.
#[tauri::command]
pub fn selftest_note(stage: String) {
    if std::env::var_os("KITE_TRACE").is_some() {
        eprintln!("{stage}");
    }
}

/// The check to pause after, for taking a picture.
#[tauri::command]
pub fn selftest_pause() -> Option<String> {
    std::env::var("KITE_PAUSE_AT").ok()
}

/// Presses the window's close button. Returns whether Kite only hid it, then brings it back as the Dock would.
#[tauri::command]
pub async fn selftest_close(app: AppHandle, window: WebviewWindow, label: Option<String>) -> bool {
    if let Some(writing) = label.and_then(|l| app.get_webview_window(&l)) {
        writing.close().unwrap();
        return true;
    }
    window.close().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let hidden = !window.is_visible().unwrap();
    crate::later::show(&app);
    std::thread::sleep(std::time::Duration::from_millis(300));
    hidden && window.is_visible().unwrap()
}

/// Adds the conversation from the design and a very long one, and says their IDs.
#[tauri::command]
pub fn selftest_showcase(app: tauri::State<crate::app::App>) -> Vec<i64> {
    let store = &app.store;
    kite_core::demo::showcase(store, crate::act::now()).unwrap();
    store.thread_rows(1, &["showcase".into(), "long".into(), "visit".into()]).unwrap().iter().map(|t| t.id).collect()
}

/// Two emails arrive, one with a code and one with a sign-in link.
#[tauri::command]
pub fn selftest_code(app: AppHandle) {
    assert!(enabled());
    kite_core::demo::codes(&app.state::<crate::app::App>().store, crate::act::now()).unwrap();
    tauri::Emitter::emit(&app, "mail-changed", ()).unwrap();
}

/// As if an assistant had used Kite.
#[tauri::command]
pub fn selftest_assistants(app: tauri::State<crate::app::App>) {
    assert!(enabled() && app.sample);
    kite_core::demo::assistants(&app.store).unwrap();
}

/// Somebody asks to meet tomorrow.
#[tauri::command]
pub fn selftest_meeting(app: AppHandle) {
    assert!(enabled());
    kite_core::demo::meeting(&app.state::<crate::app::App>().store, crate::act::now()).unwrap();
    tauri::Emitter::emit(&app, "mail-changed", ()).unwrap();
}

/// What is on the test's own clipboard, and once more after its time is up.
#[tauri::command]
pub fn selftest_clipboard(other: Option<bool>) -> String {
    assert!(enabled());
    match other {
        Some(other) => crate::codes::clipboard::time_is_up(other),
        None => crate::codes::clipboard::read(),
    }
}

/// Shows the message over other apps, unseen like everything here.
#[tauri::command]
pub fn selftest_hud(app: AppHandle) {
    assert!(enabled());
    crate::hud::show(&app, "Copied the code from GitHub", "The clipboard clears in 90 seconds");
    if let Some(folder) = std::env::var_os("KITE_PICTURES") {
        crate::hud::picture(&app, std::path::Path::new(&folder).join("hud.png"));
    }
}

/// Makes the accounts look as if they were still downloading, stuck, or done.
#[tauri::command]
pub fn selftest_status(app: AppHandle, state: String) {
    use kite_core::sync::Status;
    assert!(enabled());
    let kite = app.state::<crate::app::App>();
    for (account, waiting) in kite.store.accounts().unwrap().iter().zip([1_200, 340]) {
        let status = match state.as_str() {
            "downloading" => Status::Downloading { waiting },
            "stuck" => Status::Retrying { reason: "No connection.".into() },
            _ => Status::UpToDate { failed: 0 },
        };
        kite.status.lock().unwrap().insert(account.id, status);
    }
    tauri::Emitter::emit(&app, "status", ()).unwrap();
}

#[tauri::command]
pub fn selftest_theme(window: WebviewWindow, dark: bool, label: Option<String>) {
    assert!(enabled());
    let Some(window) = aim(window, label) else { return };
    window.set_theme(Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light })).unwrap();
}

/// Whether Quick Look is open. Closes it again.
#[tauri::command]
pub async fn selftest_look(app: AppHandle) -> bool {
    let (send, answer) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let main = MainThreadMarker::new().unwrap();
        let open = crate::quick_look::is_open(main);
        if open {
            crate::quick_look::close(main);
        }
        send.send(open).unwrap();
    }).unwrap();
    answer.recv().unwrap()
}

/// Whether to take the website's pictures instead of testing. See `scripts/site-pictures.sh`.
pub fn on_tour() -> bool {
    std::env::var_os("KITE_TOUR").is_some()
}

#[tauri::command]
pub fn selftest_tour(app: AppHandle) -> bool {
    if on_tour() {
        assert!(enabled());
        kite_core::demo::tour(&app.state::<crate::app::App>().store, crate::act::now()).unwrap();
        tauri::Emitter::emit(&app, "mail-changed", ()).unwrap();
    }
    on_tour()
}

/// As if GitHub had said that this is the newest version.
#[tauri::command]
pub fn selftest_update(handle: tauri::AppHandle, app: tauri::State<crate::app::App>, version: String) {
    assert!(enabled() && app.sample);
    app.store.update_checked(Some(&version), crate::act::now()).unwrap();
    let _ = tauri::Emitter::emit(&handle, "updates-changed", ());
}

/// As if only the mail from `since` on were here, or all of it again.
#[tauri::command]
pub fn selftest_older(app: tauri::State<crate::app::App>, since: Option<i64>) {
    assert!(enabled() && app.sample);
    app.store.pretend_older(since).unwrap();
}

/// Whether somebody wants to look at pictures of this run.
#[tauri::command]
pub fn selftest_pictures() -> bool {
    std::env::var_os("KITE_PICTURES").is_some()
}

/// Saves a picture of Kite's window to the file named by KITE_PICTURES and `name`.
#[tauri::command]
pub async fn selftest_preview(window: WebviewWindow, name: String, label: Option<String>) {
    let Some(window) = aim(window, label) else { return };
    let Some(folder) = std::env::var_os("KITE_PICTURES") else { return };
    if crate::backstage::enabled() {
        return crate::backstage::picture(&window, std::path::Path::new(&folder).join(format!("{name}.png")));
    }
    let (send, number) = std::sync::mpsc::channel();
    let target = window.clone();
    window.run_on_main_thread(move || {
        let ns = unsafe { &*(target.ns_window().unwrap() as *const NSWindow) };
        send.send(ns.windowNumber()).unwrap();
    }).unwrap();
    let path = std::path::Path::new(&folder).join(format!("{name}.png"));
    let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-o", &format!("-l{}", number.recv().unwrap())]).arg(path).status();
}

#[tauri::command]
pub fn selftest_focus(window: WebviewWindow, label: Option<String>) {
    assert!(enabled());
    let Some(window) = aim(window, label) else { return };
    window.set_focus().unwrap();
}

/// The page for one email, exactly as a conversation would show it.
#[tauri::command]
pub fn selftest_render(html: String, images: bool) -> String {
    use kite_core::{email_html::{self, View}, mail::Mail, store::StoredMail};
    let mail = Mail { html: Some(html), ..Mail::default() };
    email_html::thread_page(&[StoredMail { id: 1, unread: false, mail, file_ids: vec![] }], &View { show_images: images, ..View::default() })
}

#[tauri::command]
pub fn selftest_remote_loads() -> usize {
    REMOTE_LOADS.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn selftest_finish(app: AppHandle, mut results: Vec<(String, bool)>, info: String) {
    assert!(enabled());
    let links = LINKS.lock().unwrap().clone();
    results.push(("links open outside Kite, once".into(), links == ["https://example.com/kite"]));
    for (what, ok) in &results {
        println!("{}  {what}", if *ok { "PASS" } else { "FAIL" });
    }
    println!("INFO  {info}; links: {links:?}");
    app.get_webview_window("main").unwrap().hide().unwrap();
    app.exit(if results.iter().all(|r| r.1) { 0 } else { 1 });
}
