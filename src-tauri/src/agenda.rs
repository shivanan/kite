//! Commands for the calendar screen.

use crate::act::{now, Undo};
use crate::app::{load, text, Answer, App};
use crate::notify::{self, Allowed};
use kite_core::agenda::{Calendar, Coming, Details, Planned, Showing, Taken};
use kite_core::calendar::About;
use kite_core::event_changes::{Conflict, EventChange, Fields, Form, Which};
use kite_core::event_emails::{self, Suggested};
use kite_core::invitations::Invitation;
use kite_core::google_calendar::{GoogleCalendar, API};
use kite_core::oauth::{AccessToken, Credentials};
use kite_core::store::Account;
use kite_core::sync::Status;
use kite_core::{keychain, logins, oauth, Error};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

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
pub fn coming_up(app: State<App>) -> Answer<Option<Vec<Coming>>> {
    app.store.coming_up(now()).map_err(text)
}

/// What takes up your time today, for planning the rest of it.
#[tauri::command(async)]
pub fn day_plan(app: State<App>) -> Answer<Vec<Planned>> {
    app.store.day_plan(now()).map_err(text)
}

#[tauri::command(async)]
pub fn block_time(handle: AppHandle, app: State<App>, calendar: i64, start: String, end: String) -> Answer<bool> {
    let changes = app.store.block_time(calendar, &start, &end, now()).map_err(text)?;
    Ok(changed(&handle, &app, changes, "block the time"))
}

/// Makes blocked time fit around a meeting: `times` are the starts and ends it gets, and none remove it.
#[tauri::command(async)]
pub fn fit_block(handle: AppHandle, app: State<App>, id: i64, key: String, times: Vec<(String, String)>) -> Answer<bool> {
    let changes = app.store.fit_block(id, &key, &times, now()).map_err(text)?;
    Ok(changed(&handle, &app, changes, "change the blocked time"))
}

#[tauri::command(async)]
pub fn busy_days(app: State<App>, from: String, to: String) -> Answer<BTreeMap<String, u32>> {
    app.store.busy_days(day(&from)?, day(&to)?).map_err(text)
}

#[tauri::command(async)]
pub fn busy_times(app: State<App>, from: String, to: String) -> Answer<Vec<Taken>> {
    app.store.busy_times(day(&from)?, day(&to)?).map_err(text)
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

// Changing events

/// An event to edit, with who it belongs to if that isn't you.
#[tauri::command(async)]
pub fn event_form(app: State<App>, id: i64, key: String) -> Answer<Form> {
    app.store.event_form(id, &key).map_err(text)
}

/// What a copy of an event starts out with.
#[tauri::command(async)]
pub fn event_copy(app: State<App>, id: i64, key: String) -> Answer<Form> {
    app.store.event_copy(id, &key).map_err(text)
}

/// Returns whether anything was different.
pub fn changed(handle: &AppHandle, app: &App, changes: Vec<EventChange>, what: &str) -> bool {
    if changes.is_empty() {
        return false;
    }
    app.undo.lock().unwrap().push(Undo::Event { changes, what: what.into() });
    app.wake_event_senders();
    let _ = handle.emit("calendar-changed", ());
    true
}

/// What an event about this conversation could be.
#[tauri::command(async)]
pub fn suggest_event(app: State<App>, thread: i64) -> Answer<Suggested> {
    let thread = load(&app, thread)?;
    let mut me: Vec<String> = vec![];
    for account in app.store.accounts().map_err(text)? {
        me.extend(app.store.aliases(account.id).map_err(text)?.into_iter().map(|a| a.email.to_lowercase()));
        me.push(account.email.to_lowercase());
    }
    Ok(event_emails::suggest(&thread, &me))
}

/// `email` is the conversation it was made from, if any. `notify` is whether Google emails the guests, which is always for you to say.
#[tauri::command(async)]
pub fn add_event(handle: AppHandle, app: State<App>, fields: Fields, notify: bool, email: Option<i64>) -> Answer<bool> {
    let changes = app.store.add_event(&fields, notify, now()).map_err(text)?;
    if let (Some(thread), Some(added)) = (email, changes.first()) {
        app.store.link_email(added.account, &added.event, thread).map_err(text)?;
    }
    Ok(changed(&handle, &app, changes, "add the event"))
}

#[tauri::command(async)]
pub fn change_event(handle: AppHandle, app: State<App>, id: i64, key: String, which: Which, fields: Fields, notify: bool) -> Answer<bool> {
    let changes = app.store.change_event(id, &key, which, &fields, notify, now()).map_err(text)?;
    Ok(changed(&handle, &app, changes, "change the event"))
}

#[tauri::command(async)]
pub fn delete_event(handle: AppHandle, app: State<App>, id: i64, key: String, which: Which, notify: bool) -> Answer<bool> {
    let changes = app.store.delete_event(id, &key, which, notify, now()).map_err(text)?;
    Ok(changed(&handle, &app, changes, "delete the event"))
}

/// The event on your calendar that a calendar file is about, if you can still answer it.
#[tauri::command(async)]
pub fn invitation(app: State<App>, file: i64, about: About) -> Answer<Option<Invitation>> {
    let Some(file) = app.store.file(file).map_err(text)? else { return Ok(None) };
    app.store.invitation(file.account_id, &about, now()).map_err(text)
}

#[tauri::command(async)]
pub fn answer_event(handle: AppHandle, app: State<App>, id: i64, key: String, which: Which, answer: String, notify: bool) -> Answer<bool> {
    let changes = app.store.answer_event(id, &key, which, &answer, notify, now()).map_err(text)?;
    Ok(changed(&handle, &app, changes, "answer the invitation"))
}

/// Events that you and somebody else changed, for you to choose.
#[tauri::command(async)]
pub fn event_conflicts(app: State<App>) -> Answer<Vec<Conflict>> {
    app.store.event_conflicts().map_err(text)
}

#[tauri::command(async)]
pub fn resolve_conflict(handle: AppHandle, app: State<App>, id: i64, mine: bool) -> Answer<()> {
    app.store.resolve_conflict(id, mine).map_err(text)?;
    app.wake_event_senders();
    let _ = handle.emit("calendar-changed", ());
    Ok(())
}

#[derive(Serialize)]
pub struct Reminders {
    on: bool,
    /// Whether macOS lets Kite show them.
    allowed: Allowed,
}

#[tauri::command(async)]
pub fn reminders(app: State<App>) -> Answer<Reminders> {
    Ok(Reminders { on: app.store.reminders_on().map_err(text)?, allowed: notify::allowed() })
}

#[tauri::command(async)]
pub fn set_reminders(app: State<App>, on: bool) -> Answer<()> {
    app.store.set_reminders(on, now()).map_err(text)?;
    if on {
        notify::ask();
    }
    Ok(())
}

/// Shows reminders as they come due, while Kite runs.
pub fn remind(handle: AppHandle) {
    std::thread::spawn(move || {
        let (mut look_at, mut asked, mut last) = (0, false, String::new());
        loop {
            // Short, because a sleeping Mac stops this clock too.
            std::thread::sleep(Duration::from_secs(5));
            // Google may have sent new events, so once a minute at least.
            if now() < look_at {
                continue;
            }
            look_at = now() + 60_000;
            let app = handle.state::<App>();
            if !app.store.calendars().is_ok_and(|all| !all.is_empty()) {
                continue;
            }
            match app.store.due_reminders(now()) {
                Ok((due, next)) => {
                    look_at = next.map_or(look_at, |next| next.min(look_at));
                    if !asked && app.store.reminders_on().unwrap_or_default() {
                        asked = true;
                        notify::ask();
                    }
                    let shown = due.is_empty() || notify::allowed() == Allowed::Yes;
                    for reminder in due {
                        if shown {
                            notify::show(&reminder);
                        } else {
                            // Better than nothing, if Kite is in view.
                            let _ = handle.emit("notice", format!("{}: {}", reminder.title, reminder.about));
                        }
                    }
                }
                Err(e) => {
                    let e = e.to_string();
                    if e != last {
                        let _ = app.store.log(None, "kite", "Could not work out reminders", Some(&e));
                    }
                    last = e;
                }
            }
        }
    });
}

#[derive(Serialize)]
pub struct CalendarAccount {
    id: i64,
    connected: bool,
    status: Option<Status>,
}

/// Which accounts have their calendar in Kite, and how each is doing.
#[tauri::command(async)]
pub fn calendar_accounts(app: State<App>) -> Answer<Vec<CalendarAccount>> {
    let mut accounts = vec![];
    for account in app.store.accounts().map_err(text)? {
        let connected = !app.store.calendar_places(account.id).map_err(text)?.is_empty();
        accounts.push(CalendarAccount { id: account.id, connected, status: app.calendar_status.lock().unwrap().get(&account.id).cloned() });
    }
    Ok(accounts)
}

/// Signs in to an account's calendar through the browser. The login for its mail stays as it is.
#[tauri::command]
pub async fn connect_calendar(handle: AppHandle, app: State<'_, App>, id: i64) -> Answer<()> {
    if app.sample {
        return Err("Sample mode never connects to Google.".into());
    }
    let account = app.store.accounts().map_err(text)?.into_iter().find(|a| a.id == id).ok_or("That account is gone.")?;
    let client = keychain::load(keychain::MAIL, &account.email).map_err(text)?.client;
    let (credentials, token) = oauth::login(&client, oauth::CALENDAR, Some(&account.email), |url| open::that_detached(url)).await.map_err(text)?;
    keep_calendar(&handle, &app, &account, &credentials, &token).await
}

/// Starts using a login for an account's calendar, after checking that it is for that calendar.
pub async fn keep_calendar(handle: &AppHandle, app: &App, account: &Account, credentials: &Credentials, token: &AccessToken) -> Answer<()> {
    if !token.allows(oauth::CALENDAR) {
        return Err(text(Error::NotAllowed));
    }
    let listed = GoogleCalendar::new(API, &token.access_token).map_err(text)?.calendars().await.map_err(text)?;
    // Google names your main calendar after your address, so this shows who signed in.
    let signed_in = listed.iter().find(|c| c.primary).map(|c| c.id.clone()).unwrap_or_default();
    if !signed_in.eq_ignore_ascii_case(&account.email) {
        return Err(format!("You signed in as {signed_in}, but this is the calendar of {}. Nothing was changed.", account.email));
    }
    keychain::save(keychain::CALENDAR, &account.email, credentials).map_err(text)?;
    if let Err(e) = logins::signed_in_again(&account.email) {
        let _ = app.store.log(Some(account.id), "kite", "Could not note when you signed in", Some(&e.to_string()));
    }
    app.store.set_calendars(account.id, &listed).map_err(text)?;
    let _ = app.store.log(Some(account.id), "user", "Connected the calendar", None);
    app.start_calendar(handle, account);
    let _ = handle.emit("calendar-changed", ());
    Ok(())
}
