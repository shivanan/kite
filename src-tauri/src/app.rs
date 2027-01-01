//! Commands the interface can call, and the syncs behind them.

use kite_core::attachments::{self, Listed};
use kite_core::email_html::{self, counts, has_remote_images, is_image, thread_page, View};
use kite_core::calendar_sync::{self, CalendarSyncer};
use kite_core::event_sender::{self, EventSender};
use kite_core::gmail::{Gmail, API};
use kite_core::google_calendar::{self, GoogleCalendar};
use kite_core::oauth::{self, OAuthClient};
use crate::act::{now, Undo};
use kite_core::outbox::{self, Outbox};
use kite_core::store::{Account, Filter, Store, StoredFile, StoredMail, Thread, ThreadRow};
use kite_core::sync::{Control, Event, Status, Syncer};
use kite_core::{calendar, dates, demo, keychain, logins, people};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

pub type Answer<T> = Result<T, String>;

/// Embedded images kept in memory at most, in bytes.
const IMAGE_CACHE: usize = 64_000_000;

pub struct App {
    pub store: Arc<Store>,
    /// Made-up mail, no network.
    pub sample: bool,
    /// Where Kite keeps its files.
    pub folder: PathBuf,
    pub undo: Mutex<Vec<Undo>>,
    in_use: AtomicBool,
    running: Mutex<HashMap<i64, Running>>,
    pub status: Mutex<HashMap<i64, Status>>,
    /// When each account last matched Gmail.
    pub checked: Mutex<HashMap<i64, i64>>,
    /// The syncs of connected calendars, apart from the mail so that neither can stop the other.
    calendars: Mutex<HashMap<i64, RunningCalendar>>,
    pub calendar_status: Mutex<HashMap<i64, Status>>,
    /// The sync problem already in the activity list, so each is listed once.
    noted: Mutex<HashMap<i64, String>>,
    /// Something to say once the window is ready.
    pub note: Mutex<Option<String>>,
    /// Embedded images by file ID. In memory only, because attachments are never kept.
    images: Mutex<HashMap<i64, Vec<u8>>>,
    /// The conversation last searched: its messages and the text of their folded quotes.
    quotes: Mutex<(Vec<i64>, Vec<String>)>,
    /// The pages of open source windows, by message.
    pub sources: Mutex<HashMap<i64, String>>,
    /// Where Kite's own links in an email page lead. Different on every start, so no email can guess it.
    pub actions: String,
    pub symbols: HashMap<&'static str, String>,
    /// Ends a sign-in that is waiting for the browser.
    stop_signing_in: Notify,
    /// The address of that sign-in.
    signing_in: Mutex<Option<String>>,
    pub codes: crate::codes::Codes,
    pub pangram: crate::pangram::Checks,
}

struct RunningCalendar {
    control: Arc<Control>,
    sender_wake: Arc<Notify>,
    tasks: [tauri::async_runtime::JoinHandle<()>; 2],
}

struct Running {
    syncer: Syncer,
    control: Arc<Control>,
    outbox_wake: Arc<Notify>,
    tasks: [tauri::async_runtime::JoinHandle<()>; 2],
}

pub fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl App {
    pub fn new(store: Store, folder: PathBuf, sample: bool) -> Self {
        Self {
            store: Arc::new(store),
            sample,
            folder,
            undo: Mutex::default(),
            in_use: AtomicBool::new(true),
            running: Mutex::default(),
            status: Mutex::default(),
            checked: Mutex::default(),
            calendars: Mutex::default(),
            calendar_status: Mutex::default(),
            noted: Mutex::default(),
            note: Mutex::default(),
            images: Mutex::default(),
            quotes: Mutex::default(),
            sources: Mutex::default(),
            actions: format!("https://kite.invalid/{}/", kite_core::send::new_send_id()),
            #[cfg(target_os = "macos")]
            symbols: objc2::MainThreadMarker::new().map(crate::symbols::all).unwrap_or_default(),
            #[cfg(not(target_os = "macos"))]
            symbols: HashMap::new(),
            stop_signing_in: Notify::new(),
            signing_in: Mutex::default(),
            codes: crate::codes::Codes::default(),
            pangram: crate::pangram::Checks::default(),
        }
    }

    /// Something is waiting to go to Gmail.
    pub fn wake_outboxes(&self) {
        self.running.lock().unwrap().values().for_each(|r| r.outbox_wake.notify_one());
    }

    /// Something is waiting to go to Google Calendar.
    pub fn wake_event_senders(&self) {
        self.calendars.lock().unwrap().values().for_each(|c| c.sender_wake.notify_one());
    }

    pub fn wake_syncs(&self) {
        self.running.lock().unwrap().values().for_each(|r| r.control.wake.notify_one());
        self.calendars.lock().unwrap().values().for_each(|c| c.control.wake.notify_one());
    }

    /// Checks for mail more often while the window is in front.
    pub fn set_in_use(&self, in_use: bool) {
        self.in_use.store(in_use, Ordering::Relaxed);
        for r in self.running.lock().unwrap().values() {
            r.control.in_use.store(in_use, Ordering::Relaxed);
            if in_use {
                r.control.wake.notify_one();
                r.outbox_wake.notify_one();
            }
        }
        for c in self.calendars.lock().unwrap().values() {
            c.control.in_use.store(in_use, Ordering::Relaxed);
            if in_use {
                c.control.wake.notify_one();
                c.sender_wake.notify_one();
            }
        }
    }

    pub fn syncer(&self, account: i64) -> Option<Syncer> {
        self.running.lock().unwrap().get(&account).map(|r| r.syncer.clone())
    }

    fn set_status(&self, handle: &AppHandle, account: i64, status: Status) {
        match &status {
            Status::UpToDate { .. } => {
                self.checked.lock().unwrap().insert(account, now());
                self.noted.lock().unwrap().remove(&account);
            }
            Status::Retrying { reason } | Status::Stopped { reason } => {
                let last = self.noted.lock().unwrap().insert(account, reason.clone());
                if last.as_ref() != Some(reason) {
                    let _ = self.store.log(Some(account), "kite", "Could not sync", Some(reason));
                }
            }
            _ => {}
        }
        self.status.lock().unwrap().insert(account, status);
        let _ = handle.emit("status", ());
    }

    /// Reads the login from the Keychain and starts syncing, replacing any earlier sync.
    pub fn start(&self, handle: &AppHandle, account: &Account) {
        let gmail = keychain::load(keychain::MAIL, &account.email).and_then(|c| Gmail::signed_in(API, c));
        let gmail = match gmail {
            Ok(gmail) => gmail,
            Err(e) => return self.set_status(handle, account.id, Status::Stopped { reason: e.to_string() }),
        };
        let syncer = Syncer::new(self.store.clone(), account.id, gmail.clone());
        let control = Arc::new(Control::default());
        control.in_use.store(self.in_use.load(Ordering::Relaxed), Ordering::Relaxed);
        let (id, reporter) = (account.id, handle.clone());
        let task = tauri::async_runtime::spawn(syncer.clone().run(control.clone(), move |event| match event {
            Event::Status(status) => reporter.state::<App>().set_status(&reporter, id, status),
            Event::MailChanged => {
                reporter.state::<App>().wake_outboxes();
                let _ = reporter.emit("mail-changed", ());
            }
            Event::Returned(count) => {
                reporter.state::<App>().wake_outboxes();
                returned(&reporter, count);
            }
        }));
        let outbox_wake = Arc::new(Notify::new());
        let (reporter, sync_wake) = (handle.clone(), control.clone());
        let outbox = Outbox::new(self.store.clone(), id, gmail).run(outbox_wake.clone(), now, move |event| {
            let _ = match event {
                outbox::Event::Delivered => {
                    sync_wake.wake.notify_one();
                    Ok(())
                }
                outbox::Event::Sent(late) => reporter.emit("notice", late.unwrap_or("Sent.".into())).and_then(|()| reporter.emit("drafts-changed", ())),
                outbox::Event::Problem(problem) => {
                    let _ = reporter.emit("mail-changed", ());
                    reporter.emit("notice", problem).and_then(|()| reporter.emit("drafts-changed", ()))
                }
                outbox::Event::Waiting(reason) => reporter.emit("notice", format!("Your changes are saved here and will reach Gmail later. {reason}")),
            };
        });
        let tasks = [task, tauri::async_runtime::spawn(outbox)];
        if let Some(old) = self.running.lock().unwrap().insert(id, Running { syncer, control, outbox_wake, tasks }) {
            old.tasks.iter().for_each(|t| t.abort());
        }
    }
}

impl App {
    fn set_calendar_status(&self, handle: &AppHandle, account: i64, status: Status) {
        let before = self.calendar_status.lock().unwrap().insert(account, status.clone());
        if before.as_ref() == Some(&status) {
            return;
        }
        if let Status::Retrying { reason } | Status::Stopped { reason } = &status {
            let _ = self.store.log(Some(account), "kite", "Could not sync the calendar", Some(reason));
        }
        let _ = handle.emit("calendar-changed", ());
    }

    /// Starts syncing an account's calendar if it was connected, replacing any earlier sync.
    pub fn start_calendar(&self, handle: &AppHandle, account: &Account) {
        match self.store.calendar_places(account.id) {
            Ok(places) if !places.is_empty() => {}
            Ok(_) => return,
            Err(e) => return self.set_calendar_status(handle, account.id, Status::Stopped { reason: e.to_string() }),
        }
        let google = keychain::load(keychain::CALENDAR, &account.email).and_then(|c| GoogleCalendar::signed_in(google_calendar::API, c));
        let google = match google {
            Ok(google) => google,
            Err(e) => return self.set_calendar_status(handle, account.id, Status::Stopped { reason: e.to_string() }),
        };
        let control = Arc::new(Control::default());
        control.in_use.store(self.in_use.load(Ordering::Relaxed), Ordering::Relaxed);
        let (id, reporter) = (account.id, handle.clone());
        let syncer = CalendarSyncer::new(self.store.clone(), id, google.clone());
        let task = tauri::async_runtime::spawn(syncer.run(control.clone(), move |event| match event {
            calendar_sync::Event::Status(status) => reporter.state::<App>().set_calendar_status(&reporter, id, status),
            calendar_sync::Event::Changed => {
                let _ = reporter.emit("calendar-changed", ());
            }
        }));
        let sender_wake = Arc::new(Notify::new());
        let (reporter, sync) = (handle.clone(), control.clone());
        let sender = EventSender::new(self.store.clone(), id, google).run(sender_wake.clone(), now, move |event| {
            let notice = match event {
                event_sender::Event::Delivered => {
                    sync.wake.notify_one();
                    let _ = reporter.emit("calendar-changed", ());
                    return;
                }
                event_sender::Event::Problem(problem) => problem,
                event_sender::Event::Conflict => "Somebody else changed an event that you changed too. Open your calendar to choose.".into(),
                event_sender::Event::Waiting(reason) => format!("Your changes are saved here and will reach Google Calendar later. {reason}"),
            };
            let _ = reporter.emit("notice", notice);
        });
        let tasks = [task, tauri::async_runtime::spawn(sender)];
        if let Some(old) = self.calendars.lock().unwrap().insert(id, RunningCalendar { control, sender_wake, tasks }) {
            old.tasks.iter().for_each(|t| t.abort());
        }
    }

    /// Stops an account's sync and outbox, and waits until neither can write any more.
    pub async fn stop(&self, account: i64) {
        let running = self.running.lock().unwrap().remove(&account);
        for task in running.into_iter().flat_map(|r| r.tasks) {
            task.abort();
            let _ = task.await;
        }
        let calendar = self.calendars.lock().unwrap().remove(&account);
        for task in calendar.into_iter().flat_map(|c| c.tasks) {
            task.abort();
            let _ = task.await;
        }
        self.calendar_status.lock().unwrap().remove(&account);
        self.status.lock().unwrap().remove(&account);
        self.checked.lock().unwrap().remove(&account);
        self.noted.lock().unwrap().remove(&account);
        // These refer to its mail by number, and the numbers can be used again.
        self.undo.lock().unwrap().clear();
        self.images.lock().unwrap().clear();
    }
}

/// Starts every connected account. The Keychain may ask the user first, so this runs off the main thread.
pub fn start_all(handle: AppHandle) {
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        match app.store.accounts() {
            Ok(accounts) => {
                accounts.iter().for_each(|a| app.start(&handle, a));
                accounts.iter().for_each(|a| app.start_calendar(&handle, a));
            }
            Err(e) => eprintln!("could not read the accounts: {e}"),
        }
    });
}

fn returned(handle: &AppHandle, count: usize) {
    let _ = handle.emit("mail-changed", ());
    let _ = handle.emit("notice", if count == 1 { "A conversation is back in your inbox.".into() } else { format!("{count} conversations are back in your inbox.") });
}

/// Makes sample mode behave as if a mail server were there.
pub fn pretend(handle: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let store = &handle.state::<App>().store;
        for account in store.accounts().unwrap_or_default() {
            match store.run_timers(account.id, now()) {
                Ok(count) if count > 0 => returned(&handle, count),
                _ => {}
            }
            if store.pretend_calendar(account.id, now()).is_ok_and(|any| any) {
                let _ = handle.emit("calendar-changed", ());
            }
        }
        if store.pretend_to_deliver(now()).is_ok_and(|sent| sent > 0) {
            let _ = handle.emit("notice", "Sample mode: nothing was really sent.");
            let _ = handle.emit("drafts-changed", ());
        }
    });
}

#[derive(Serialize)]
pub struct AccountView {
    id: i64,
    email: String,
    tone: &'static str,
    /// On this computer.
    messages: i64,
    status: Option<Status>,
    /// ID and name.
    labels: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct Accounts {
    accounts: Vec<AccountView>,
    /// Signed in earlier, but not connected to the app.
    available: Vec<String>,
}

#[tauri::command(async)]
pub fn accounts(app: State<App>) -> Answer<Accounts> {
    let mut accounts = vec![];
    for (i, a) in app.store.accounts().map_err(text)?.into_iter().enumerate() {
        let messages = app.store.message_count(a.id).map_err(text)?;
        let labels = app.store.labels(a.id).map_err(text)?;
        let status = app.status.lock().unwrap().get(&a.id).cloned();
        accounts.push(AccountView { id: a.id, email: a.email, tone: people::account_tone(i), messages, status, labels });
    }
    let mut available = vec![];
    if !app.sample {
        available = logins::list().map_err(text)?.into_iter().map(|l| l.email).collect();
        available.retain(|email| !accounts.iter().any(|a| a.email == *email));
    }
    Ok(Accounts { accounts, available })
}

/// Uses a login that is already in the Keychain.
#[tauri::command(async)]
pub fn connect(handle: AppHandle, app: State<App>, email: String) -> Answer<()> {
    if app.sample {
        return Err("Sample mode never connects to Gmail.".into());
    }
    keychain::load(keychain::MAIL, &email).map_err(text)?;
    let id = app.store.add_account(&email).map_err(text)?;
    let _ = app.store.log(Some(id), "user", "Connected the account", None);
    app.start(&handle, &Account { id, email });
    Ok(())
}

/// Whether Kite has a Google app to sign in through.
#[tauri::command(async)]
pub fn google_app(app: State<App>) -> Answer<bool> {
    Ok(!app.sample && keychain::load_app().map_err(text)?.is_some())
}

/// Keeps the client file downloaded from Google Cloud, for signing in now and later.
#[tauri::command(async)]
pub fn use_google_app(app: State<App>, file: String) -> Answer<()> {
    let client = OAuthClient::from_google_json(&file).map_err(text)?;
    if app.sample { Ok(()) } else { keychain::save_app(&client).map_err(text) }
}

#[tauri::command]
pub fn cancel_sign_in(app: State<App>) {
    app.stop_signing_in.notify_waiters();
}

#[tauri::command(async)]
pub fn open_sign_in_again(app: State<App>) -> Answer<()> {
    let url = app.signing_in.lock().unwrap().clone().ok_or("That sign-in is over.")?;
    open::that_detached(url).map_err(text)
}

/// Signs in through the browser: with a downloaded client file, the app another account uses, or the one Kite has kept.
/// `calendar` asks for the calendar at the same time.
#[tauri::command]
pub async fn sign_in(handle: AppHandle, app: State<'_, App>, client_file: Option<String>, same_as: Option<String>, calendar: Option<bool>) -> Answer<()> {
    if app.sample {
        return Err("Sample mode never connects to Gmail.".into());
    }
    let client = match (client_file, same_as) {
        (Some(file), _) => OAuthClient::from_google_json(&file).map_err(text)?,
        (None, Some(email)) => keychain::load(keychain::MAIL, &email).map_err(text)?.client,
        (None, None) => keychain::load_app().map_err(text)?.ok_or("Choose the client file from Google Cloud first.")?,
    };
    // One at a time: trying again replaces a sign-in left open in the browser.
    app.stop_signing_in.notify_waiters();
    let calendar = calendar == Some(true);
    let scopes = if calendar { [oauth::MAIL, oauth::CALENDAR].concat() } else { oauth::MAIL.to_vec() };
    let browse = |url: &str| {
        *app.signing_in.lock().unwrap() = Some(url.into());
        open::that_detached(url)
    };
    let done = tokio::select! {
        done = oauth::login(&client, &scopes, None, browse) => done.map_err(text),
        () = app.stop_signing_in.notified() => return Err("Sign-in cancelled.".into()),
    };
    *app.signing_in.lock().unwrap() = None;
    let (credentials, token) = done?;
    crate::later::show(&handle);
    if !token.allows(oauth::MAIL) {
        return Err(text(kite_core::Error::NotAllowed));
    }
    let gmail = Gmail::new(API, &token.access_token).map_err(text)?;
    let email = gmail.profile().await.map_err(text)?.email_address;
    logins::save(&email, &credentials).map_err(text)?;
    connect(handle.clone(), handle.state(), email.clone())?;
    if calendar {
        // The mail is what matters. The calendar has a button of its own to try again.
        let account = app.store.accounts().map_err(text)?.into_iter().find(|a| a.email == email).ok_or("That account is gone.")?;
        if let Err(problem) = crate::agenda::keep_calendar(&handle, &app, &account, &credentials, &token).await {
            let _ = handle.emit("notice", format!("Your mail is connected, but your calendar isn't yet. {problem} Press G then C to connect it."));
        }
    }
    Ok(())
}

#[tauri::command(async)]
pub fn threads(app: State<App>, account: Option<i64>, label: String, filter: Option<Filter>, keep: Option<i64>, limit: usize, since: Option<i64>) -> Answer<Vec<ThreadRow>> {
    app.store.place_since(account, &label, filter, keep, limit, since).map_err(text)
}

/// From when on a list is complete on this Mac, in milliseconds. `None` if all of it is here.
#[tauri::command(async)]
pub fn complete_since(app: State<App>, account: Option<i64>, label: String, filter: Option<Filter>) -> Answer<Option<i64>> {
    app.store.complete_since(account, &label, filter).map_err(text)
}

/// Gets some older mail for a list from Gmail. Returns from when on the list is complete now.
#[tauri::command]
pub async fn older(app: State<'_, App>, account: Option<i64>, label: String, filter: Option<Filter>, before: i64) -> Answer<Option<i64>> {
    if app.sample {
        // As if Gmail had taken a moment to send five more days.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let since = before - 5 * 86_400_000;
        let all = app.store.place(account, &label, filter, None, usize::MAX >> 1).map_err(text)?;
        return Ok(all.last().is_some_and(|t| t.date < since).then_some(since));
    }
    let ids: Vec<i64> = app.store.accounts().map_err(text)?.iter().map(|a| a.id).filter(|id| account.is_none_or(|a| a == *id)).collect();
    let mut since = None;
    for id in ids {
        // Those that don't leave anything in Gmail have nothing to ask for.
        if app.store.complete_since(Some(id), &label, filter).map_err(text)?.is_none() {
            continue;
        }
        let syncer = app.syncer(id).ok_or("An account isn't connected.")?;
        since = since.max(syncer.older(&label, filter, before).await.map_err(text)?);
    }
    Ok(since)
}

/// Whether to download all mail, or only the inbox and the last year.
#[tauri::command(async)]
pub fn set_all_mail(handle: AppHandle, app: State<App>, on: bool) -> Answer<()> {
    app.store.set_all_mail(on).map_err(text)?;
    app.wake_syncs();
    let _ = handle.emit("mail-changed", ());
    Ok(())
}

/// One conversation as the list shows it. `None` if it is gone.
#[tauri::command(async)]
pub fn thread_row(app: State<App>, id: i64) -> Answer<Option<ThreadRow>> {
    let Some(thread) = app.store.thread(id).map_err(text)? else { return Ok(None) };
    Ok(app.store.thread_rows(thread.account_id, &[thread.gmail_id]).map_err(text)?.pop())
}

/// Unread conversations in each account's inbox, by account ID.
#[tauri::command(async)]
pub fn inbox_unread(app: State<App>) -> Answer<Vec<(i64, i64)>> {
    app.store.inbox_unread().map_err(text)
}

/// `None` means only Gmail can answer this query.
#[tauri::command(async)]
pub fn search(app: State<App>, account: Option<i64>, query: String) -> Answer<Option<Vec<ThreadRow>>> {
    app.store.search(account, &query, 200).map_err(text)
}

#[derive(Serialize)]
pub struct Found {
    pub rows: Vec<ThreadRow>,
    /// The page to ask for next, for each account that has more.
    pub next: HashMap<i64, String>,
}

/// Asks Gmail for some results, or with `pages` for those that come after.
#[tauri::command]
pub async fn search_gmail(app: State<'_, App>, account: Option<i64>, query: String, pages: Option<HashMap<i64, String>>) -> Answer<Found> {
    let ids: Vec<i64> = app.store.accounts().map_err(text)?.iter().map(|a| a.id)
        .filter(|id| account.is_none_or(|a| a == *id) && pages.as_ref().is_none_or(|p| p.contains_key(id))).collect();
    let (mut found, mut next, mut problem) = (vec![], HashMap::new(), None);
    for (id, syncer) in ids.into_iter().filter_map(|id| Some((id, app.syncer(id)?))) {
        match syncer.search(&query, pages.as_ref().and_then(|p| p.get(&id)).map(String::as_str)).await {
            Ok((rows, page)) => {
                found.extend(rows);
                next.extend(page.map(|page| (id, page)));
            }
            Err(e) => problem = Some(text(e)),
        }
    }
    match problem {
        Some(e) if found.is_empty() => Err(e),
        _ => {
            found.sort_by_key(|t| -t.date);
            Ok(Found { rows: found, next })
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    html: String,
    subject: String,
    account: String,
    /// The colour the account has in the sidebar.
    account_tone: &'static str,
    /// Such as "7 emails · 8 attachments · 5 people".
    counts: String,
    /// How many senders' pictures are held back.
    blocked: usize,
    /// In the order the page shows them.
    messages: Vec<MessageView>,
    /// Oldest first, as are the meetings.
    files: Vec<FileView>,
    meetings: Vec<FileView>,
    /// The code or link in it.
    code: Option<crate::codes::Card>,
    /// For finding the times it talks about.
    said: Vec<kite_core::event_emails::Said>,
}

/// One stop in the message strip.
#[derive(Serialize)]
pub struct MessageView {
    id: i64,
    sender: String,
    initials: String,
    tone: &'static str,
    day: String,
    full: String,
    unread: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    #[serde(flatten)]
    file: Listed,
    sender: String,
    tone: &'static str,
    day: String,
    weekday: String,
    full: String,
}

pub fn load(app: &App, id: i64) -> Answer<Thread> {
    app.store.thread(id).map_err(text)?.ok_or_else(|| "This conversation is no longer in Gmail.".into())
}

pub fn blocked_senders(app: &App, thread: &Thread) -> Answer<Vec<String>> {
    let mut blocked = vec![];
    for m in &thread.messages {
        // The "From" address can be forged, so only mail Gmail says you sent counts as yours.
        let mine = m.mail.labels.iter().any(|l| l == "SENT");
        let sender = &m.mail.from_addr;
        if !mine && !blocked.contains(sender) && m.mail.html.as_deref().is_some_and(has_remote_images)
            && !app.store.images_allowed(sender).map_err(text)?
        {
            blocked.push(sender.clone());
        }
    }
    Ok(blocked)
}

#[tauri::command(async)]
pub fn thread(app: State<App>, id: i64) -> Answer<ThreadView> {
    let thread = load(&app, id)?;
    let accounts = app.store.accounts().map_err(text)?;
    let at = accounts.iter().position(|a| a.id == thread.account_id).unwrap_or(0);
    let account = accounts.get(at).map(|a| a.email.clone()).unwrap_or_default();
    let mut me: Vec<String> = accounts.into_iter().map(|a| a.email).collect();
    me.extend(app.store.aliases(thread.account_id).map_err(text)?.into_iter().map(|a| a.email.to_lowercase()));
    let blocked = blocked_senders(&app, &thread)?.len();
    let subject = thread.messages.first().map(|m| m.mail.subject.clone()).unwrap_or_default();
    let (files, now) = (attachments::list(&thread.messages), now());
    let code = kite_core::codes::in_thread(&thread.messages);
    let view = View {
        me: &me, files: &files, show_images: blocked == 0, now, code: code.as_ref(),
        actions: &app.actions, clip: app.symbols.get("clip").map_or("", String::as_str),
    };
    let html = thread_page(&thread.messages, &view);
    let messages = thread.messages.iter().map(|m| MessageView {
        id: m.id,
        sender: m.mail.from_name.clone(),
        initials: people::initials(&m.mail.from_name),
        tone: people::sender_tone(&m.mail, &me),
        day: dates::day(m.mail.date, now),
        full: dates::full(m.mail.date),
        unread: m.unread,
    }).collect();
    let counts = counts(&thread.messages, &files);
    let code = code.map(|(i, found)| crate::codes::Card::new(id, thread.messages[i].id, thread.account_id, &thread.messages[i].mail, found));
    let sent = |file: Listed| {
        let mail = &thread.messages[file.message].mail;
        FileView {
            sender: mail.from_name.clone(),
            tone: people::sender_tone(mail, &me),
            day: dates::day(mail.date, now),
            weekday: dates::weekday(mail.date, now),
            full: dates::full(mail.date),
            file,
        }
    };
    let files = files.into_iter().map(sent).collect();
    let meetings = attachments::list_meetings(&thread.messages).into_iter().map(sent).collect();
    Ok(ThreadView { html, subject, account, account_tone: people::account_tone(at), counts, blocked, messages, files, meetings, code, said: kite_core::event_emails::said(&thread.messages) })
}

/// What a calendar file says. `None` if it has no event Kite can read.
#[tauri::command]
pub async fn event(app: State<'_, App>, id: i64) -> Answer<Option<calendar::Event>> {
    let known = app.store.file(id).map_err(text)?.is_some_and(|f| f.file.size <= calendar::MAX_SIZE);
    if !known {
        return Ok(None);
    }
    let (_, bytes) = download(&app, id).await?;
    Ok(calendar::read(&bytes, now()))
}

/// The quoted email folded away in one message, once you open it.
#[tauri::command(async)]
pub fn quote(app: State<App>, thread: i64, message: i64) -> Answer<Option<String>> {
    let messages = load(&app, thread)?.messages;
    Ok(messages.iter().position(|m| m.id == message).and_then(|i| email_html::quote(&messages, i)))
}

/// Everything about who each email is from and to. Gmail knows more than Kite stores.
#[tauri::command]
pub async fn details(app: State<'_, App>, thread: i64) -> Answer<Vec<(i64, String)>> {
    let thread = load(&app, thread)?;
    let headers = match app.syncer(thread.account_id) {
        _ if app.sample => thread.messages.iter().map(|m| demo::headers(&m.mail)).collect(),
        Some(syncer) => {
            let id = thread.messages.first().map(|m| m.mail.thread_id.clone()).unwrap_or_default();
            syncer.thread_details(&id).await.map_err(text)?
        }
        None => return Err("Connect this account to see everything.".into()),
    };
    let found = |m: &StoredMail| Some((m.id, email_html::details(&m.mail, Some(headers.iter().find(|h| h.id == m.mail.gmail_id)?))));
    Ok(thread.messages.iter().filter_map(found).collect())
}

/// How often these words are in each folded quote. `messages` are the ones on screen.
#[tauri::command(async)]
pub fn quote_hits(app: State<App>, thread: i64, messages: Vec<i64>, words: String) -> Answer<Vec<(i64, usize)>> {
    let words = email_html::plain(&words);
    if words.is_empty() {
        return Ok(vec![]);
    }
    // Reading the quotes of a long conversation takes a moment, and you ask again with every letter.
    let mut known = app.quotes.lock().unwrap();
    if known.0 != messages {
        let stored = load(&app, thread)?.messages;
        *known = (stored.iter().map(|m| m.id).collect(), email_html::quote_texts(&stored));
    }
    let hits = known.0.iter().zip(&known.1).map(|(id, text)| (*id, text.matches(&words).count()));
    Ok(hits.filter(|(_, hits)| *hits > 0).collect())
}

/// The folded quotes with these words in them, by message.
#[tauri::command(async)]
pub fn quotes_with(app: State<App>, thread: i64, words: String) -> Answer<Vec<(i64, String)>> {
    let messages = load(&app, thread)?.messages;
    Ok(email_html::quotes_with(&messages, &words).into_iter().map(|(i, quote)| (messages[i].id, quote)).collect())
}

/// How many conversations are in the list on screen.
#[tauri::command(async)]
pub fn place_size(app: State<App>, account: Option<i64>, label: String) -> Answer<i64> {
    app.store.place_size(account, &label).map_err(text)
}

/// The system's icons, by Kite's names for them.
#[tauri::command]
pub fn symbols(app: State<App>) -> HashMap<&'static str, String> {
    app.symbols.clone()
}

/// Fetches a conversation's messages that aren't here yet. Returns whether there were any.
#[tauri::command]
pub async fn complete_thread(app: State<'_, App>, id: i64) -> Answer<bool> {
    let thread = load(&app, id)?;
    let Some(syncer) = app.syncer(thread.account_id) else { return Ok(false) };
    let fetched = syncer.complete_thread(&thread.gmail_id).await.map_err(text)?;
    // Only refines the attachment list, so failing changes nothing you'd miss.
    let learned = syncer.complete_files(id).await.unwrap_or_else(|e| {
        eprintln!("could not compare attachments: {e}");
        false
    });
    Ok(fetched || learned)
}

/// Answers `kite-image://localhost/<file ID>`. The page asks for each image as it needs it.
pub async fn image(handle: AppHandle, path: String) -> Response<Vec<u8>> {
    let reply = |status: u16, mime: &str, body| {
        let builder = Response::builder().status(status).header("Content-Type", mime);
        builder.body(body).unwrap_or_default()
    };
    match load_image(&handle.state::<App>(), path.trim_start_matches('/')).await {
        Ok((mime, bytes)) => reply(200, &mime, bytes),
        Err(e) => {
            eprintln!("could not load an embedded image: {e}");
            reply(404, "text/plain", vec![])
        }
    }
}

async fn load_image(app: &App, id: &str) -> Answer<(String, Vec<u8>)> {
    // A picture in an email you are writing.
    if let Some(name) = id.strip_prefix("outgoing/") {
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("not a picture".into());
        }
        let bytes = std::fs::read(app.folder.join("outgoing").join(name)).map_err(text)?;
        let mime = match bytes[..] {
            [0x89, b'P', ..] => "image/png",
            [0xff, 0xd8, ..] => "image/jpeg",
            [b'G', b'I', b'F', ..] => "image/gif",
            _ => "image/webp",
        };
        return Ok((mime.into(), bytes));
    }
    let id: i64 = id.parse().map_err(text)?;
    let stored = app.store.file(id).map_err(text)?.filter(|f| is_image(&f.file)).ok_or("not an embedded image")?;
    if app.sample {
        #[cfg(debug_assertions)]
        crate::selftest::record_image();
        let logo = "<svg xmlns='http://www.w3.org/2000/svg' width='120' height='40'><rect width='120' height='40' rx='8' fill='#1f5fd0'/></svg>";
        return Ok(("image/svg+xml".into(), logo.into()));
    }
    if let Some(bytes) = app.images.lock().unwrap().get(&id) {
        return Ok((stored.file.mime, bytes.clone()));
    }
    let syncer = app.syncer(stored.account_id).ok_or("account not connected")?;
    let bytes = syncer.attachment(&stored.message_gmail_id, &stored.file.attachment_id).await.map_err(text)?;
    let mut cache = app.images.lock().unwrap();
    if cache.values().map(Vec::len).sum::<usize>() + bytes.len() > IMAGE_CACHE {
        cache.clear();
    }
    cache.insert(id, bytes.clone());
    Ok((stored.file.mime, bytes))
}

/// Always show remote images from everyone in this conversation.
#[tauri::command(async)]
pub fn allow_images(app: State<App>, id: i64) -> Answer<()> {
    for sender in blocked_senders(&app, &load(&app, id)?)? {
        app.store.allow_images(&sender).map_err(text)?;
    }
    Ok(())
}

/// Downloads an attachment to the Downloads folder and shows it in Finder. Never opens it.
#[tauri::command]
pub async fn save_attachment(handle: AppHandle, app: State<'_, App>, id: i64) -> Answer<()> {
    let (file, bytes) = download(&app, id).await?;
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut folder = handle.path().download_dir().map_err(text)?;
    #[cfg(debug_assertions)]
    if crate::selftest::enabled() {
        folder = app.folder.clone();
    }
    let path = save_new(&folder, &file.file.name, &bytes).map_err(text)?;
    // Makes macOS check the file before it can run, as it does for browser downloads.
    mark_downloaded(&path)?;
    #[cfg(debug_assertions)]
    if crate::selftest::enabled() {
        return Ok(());
    }
    std::process::Command::new("/usr/bin/open").arg("-R").arg(&path).spawn().map_err(text)?;
    Ok(())
}

async fn download(app: &App, id: i64) -> Answer<(StoredFile, Vec<u8>)> {
    let file = app.store.file(id).map_err(text)?.ok_or("This attachment is no longer in Gmail.")?;
    if app.sample {
        if file.file.name.ends_with(".ics") {
            return Ok((file, demo::invitation()));
        }
        let text = format!("This is a sample file: {}", file.file.name);
        return Ok((file, text.into_bytes()));
    }
    let syncer = app.syncer(file.account_id).ok_or("Connect this account to download attachments.")?;
    let bytes = syncer.attachment(&file.message_gmail_id, &file.file.attachment_id).await.map_err(text)?;
    Ok((file, bytes))
}

fn mark_downloaded(path: &Path) -> Answer<()> {
    let flag = format!("0081;{:x};Kite;", logins::now());
    let marked = std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", &flag]).arg(path).status();
    if !marked.is_ok_and(|s| s.success()) {
        let _ = std::fs::remove_file(path);
        return Err("Could not mark the file as downloaded, so it was not kept.".into());
    }
    Ok(())
}

fn preview_folder() -> PathBuf {
    std::env::temp_dir().join(format!("kite-preview-{}", std::process::id()))
}

/// Shows an attachment in Quick Look. The copy goes when the next one is shown or Kite quits.
#[tauri::command]
pub async fn quick_look(handle: AppHandle, app: State<'_, App>, id: i64) -> Answer<()> {
    let (mut file, bytes) = download(&app, id).await?;
    if app.sample {
        file.file.name += ".txt";
    }
    tidy_preview();
    std::fs::create_dir_all(preview_folder()).map_err(text)?;
    let path = save_new(&preview_folder(), &file.file.name, &bytes).map_err(text)?;
    mark_downloaded(&path)?;
    #[cfg(target_os = "macos")]
    handle.run_on_main_thread(move || {
        if let Some(main) = objc2::MainThreadMarker::new() {
            crate::quick_look::show(main, &path);
        }
    }).map_err(text)?;
    Ok(())
}

pub fn tidy_preview() {
    let _ = std::fs::remove_dir_all(preview_folder());
}

/// Never replaces a file that is already there.
fn save_new(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let name = safe_name(name);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem.to_string(), format!(".{extension}")),
        _ => (name, String::new()),
    };
    for n in 1.. {
        let path = folder.join(if n == 1 { format!("{stem}{extension}") } else { format!("{stem} {n}{extension}") });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, bytes)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// The sender chooses attachment names, so they can't be allowed to pick a folder or hide the file.
fn safe_name(name: &str) -> String {
    // Direction marks can disguise an extension: "gpj.exe" shown as "exe.jpg".
    let odd = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let name: String = name.chars().map(|c| if odd(c) { '_' } else { c }).take(80).collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.is_empty() { "attachment".into() } else { name }
}

pub fn open_store(folder: &Path) -> kite_core::Result<Store> {
    Store::open(&folder.join("kite.sqlite3"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_names_cannot_escape_the_folder() {
        assert_eq!(safe_name("../../.zshrc"), "_.._.zshrc");
        assert_eq!(safe_name("..."), "attachment");
        assert_eq!(safe_name("cv\u{202e}gpj.exe"), "cv_gpj.exe");
        assert_eq!(safe_name("report.pdf"), "report.pdf");
    }

    #[test]
    fn saving_never_replaces_a_file() {
        let folder = std::env::temp_dir().join(format!("kite-save-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = save_new(&folder, "a.txt", b"1").unwrap();
        let second = save_new(&folder, "a.txt", b"2").unwrap();
        assert_eq!(std::fs::read(first).unwrap(), b"1");
        assert!(second.ends_with("a 2.txt"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
