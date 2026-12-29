//! Windows with an email's raw source.

use crate::app::{load, text, Answer, App};
use kite_core::{demo, email_html::source_page};
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindowBuilder};

pub const SCHEME: &str = "kite-source";
const PREFIX: &str = "source-";

/// Opens the source of one email, or brings its window to the front.
#[tauri::command]
pub async fn view_source(handle: AppHandle, app: State<'_, App>, thread: i64, message: i64) -> Answer<()> {
    let label = format!("{PREFIX}{message}");
    let show = |label: &str| {
        let open = handle.get_webview_window(label)?;
        Some(open.show().and_then(|()| open.unminimize()).and_then(|()| open.set_focus()).map_err(text))
    };
    if let Some(shown) = show(&label) {
        return shown;
    }
    let thread = load(&app, thread)?;
    let mail = &thread.messages.iter().find(|m| m.id == message).ok_or("This email is no longer in Gmail.")?.mail;
    let raw = if app.sample {
        demo::source(mail)
    } else {
        let syncer = app.syncer(thread.account_id).ok_or("Connect this account to see the source.")?;
        syncer.source(&mail.gmail_id).await.map_err(text)?
    };
    // Asked for twice while it was on its way.
    if let Some(shown) = show(&label) {
        return shown;
    }
    app.sources.lock().unwrap().insert(message, source_page(&raw));
    let url = Url::parse(&format!("{SCHEME}://localhost/{message}")).map_err(text)?;
    let window = WebviewWindowBuilder::new(&handle, &label, WebviewUrl::CustomProtocol(url))
        .title(format!("Source: {}", mail.subject))
        .inner_size(860.0, 760.0)
        .min_inner_size(360.0, 240.0)
        // Only the page itself. It has no links.
        .on_navigation(|url| url.scheme() == SCHEME);
    // The window test keeps the main window on top, which would hide this one.
    #[cfg(debug_assertions)]
    let window = window.always_on_top(crate::selftest::enabled());
    let window = window.build().map_err(text)?;
    #[cfg(target_os = "macos")]
    window.run_on_main_thread({
        let window = window.clone();
        move || crate::writing::over_full_screen(&window)
    }).map_err(text)?;
    Ok(())
}

pub fn page(handle: &AppHandle, path: &str) -> Option<String> {
    let message = path.trim_start_matches('/').parse().ok()?;
    handle.state::<App>().sources.lock().unwrap().get(&message).cloned()
}

/// Attachments can make a source large, so it goes with its window.
pub fn closed(handle: &AppHandle, label: &str) {
    if let Some(message) = label.strip_prefix(PREFIX).and_then(|id| id.parse().ok()) {
        handle.state::<App>().sources.lock().unwrap().remove(&message);
    }
}
