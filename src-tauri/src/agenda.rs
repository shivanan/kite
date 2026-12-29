//! Commands for the calendar screen.

use crate::act::now;
use crate::app::{text, Answer, App};
use kite_core::agenda::{Calendar, Details, Showing};
use std::collections::BTreeMap;
use tauri::State;

fn day<T: std::str::FromStr>(value: &str) -> Answer<T> {
    value.parse().map_err(|_| "That isn't a date.".into())
}

#[tauri::command(async)]
pub fn calendars(app: State<App>) -> Answer<Vec<Calendar>> {
    app.store.calendars().map_err(text)
}

#[tauri::command(async)]
pub fn show_calendar(app: State<App>, id: i64, shown: bool) -> Answer<()> {
    app.store.show_calendar(id, shown).map_err(text)
}

/// Dates such as `2026-12-29`. Both days are included.
#[tauri::command(async)]
pub fn agenda(app: State<App>, from: String, to: String) -> Answer<Vec<Showing>> {
    app.store.agenda(day(&from)?, day(&to)?, now()).map_err(text)
}

#[tauri::command(async)]
pub fn busy_days(app: State<App>, from: String, to: String) -> Answer<BTreeMap<String, u32>> {
    app.store.busy_days(day(&from)?, day(&to)?).map_err(text)
}

#[tauri::command(async)]
pub fn event_details(app: State<App>, id: i64, key: String) -> Answer<Option<Details>> {
    app.store.event_details(id, &key, now()).map_err(text)
}

/// 0 is Sunday. `None` until you choose, which leaves it to macOS.
#[tauri::command(async)]
pub fn week_start(app: State<App>) -> Answer<Option<u8>> {
    Ok(app.store.setting("week_start").map_err(text)?.and_then(|d| d.parse().ok()))
}

#[tauri::command(async)]
pub fn set_week_start(app: State<App>, day: u8) -> Answer<()> {
    app.store.set_setting("week_start", &(day % 7).to_string()).map_err(text)
}
