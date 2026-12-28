#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod reader_keys;
#[cfg(debug_assertions)]
mod selftest;

use tauri::{Url, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
fn render_email(html: String) -> String {
    kite_core::email_html::render(&html)
}

/// The window only ever shows Kite itself. Links go to the browser.
fn allow_navigation(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "about" => true,
        "http" if cfg!(debug_assertions) && url.port() == Some(1420) => true,
        "http" | "https" | "mailto" => {
            if let Err(e) = open_link(url) {
                eprintln!("could not open a link: {e}");
            }
            false
        }
        _ => false,
    }
}

fn open_link(url: &Url) -> std::io::Result<()> {
    #[cfg(debug_assertions)]
    if selftest::enabled() {
        selftest::record_link(url);
        return Ok(());
    }
    open::that_detached(url.as_str())
}

fn main() {
    let builder = tauri::Builder::default();
    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(tauri::generate_handler![
        render_email,
        selftest::selftest_start,
        selftest::selftest_key,
        selftest::selftest_click,
        selftest::selftest_finish
    ]);
    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(tauri::generate_handler![render_email]);

    builder
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Kite")
                .inner_size(1100.0, 720.0)
                .on_navigation(allow_navigation)
                .build()?;
            #[cfg(target_os = "macos")]
            reader_keys::forward(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Kite could not start");
}
