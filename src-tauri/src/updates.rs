//! Tells you about new versions of Kite. Installing them is up to you.

use crate::app::{text, Answer, App};
use crate::act::now;
use kite_core::updates::{self, Updates};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

/// The version of this app, as in `tauri.conf.json`.
pub fn version(handle: &AppHandle) -> String {
    handle.package_info().version.to_string()
}

#[tauri::command(async)]
pub fn updates(handle: AppHandle, app: State<App>) -> Answer<Updates> {
    app.store.updates(&version(&handle)).map_err(text)
}

/// Asks GitHub now.
#[tauri::command]
pub async fn check_updates(handle: AppHandle) -> Answer<Updates> {
    let app = handle.state::<App>();
    // The sample mailbox never goes online.
    if !app.sample {
        let latest = updates::latest(updates::LATEST).await?;
        app.store.update_checked(latest.as_deref(), now()).map_err(text)?;
        let _ = handle.emit("updates-changed", ());
    }
    app.store.updates(&version(&handle)).map_err(text)
}

#[tauri::command(async)]
pub fn set_update_checks(app: State<App>, on: bool) -> Answer<()> {
    app.store.set_update_checks(on).map_err(text)
}

/// Not about this version again.
#[tauri::command(async)]
pub fn dismiss_update(app: State<App>, version: String) -> Answer<()> {
    app.store.dismiss_update(&version).map_err(text)
}

/// Opens the page of the newer version in your browser.
#[tauri::command(async)]
pub fn open_update(handle: AppHandle, version: String) -> Answer<()> {
    crate::act::open_url(handle, updates::page(&version).ok_or("That isn't a version of Kite.")?)
}

/// Looks once a day. If that fails, it tries again an hour later and says nothing: you didn't ask.
pub fn watch(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            if handle.state::<App>().store.update_check_due(now()).unwrap_or(false) {
                if let Err(e) = check_updates(handle.clone()).await {
                    eprintln!("could not look for updates: {e}");
                }
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}
