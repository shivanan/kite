//! Commands the interface can call, and the syncs behind them.

use kite_core::email_html::{has_remote_images, thread_page, Inline};
use kite_core::gmail::{Gmail, API};
use kite_core::oauth::{self, OAuthClient};
use kite_core::store::{Account, Store, StoredMail, Thread, ThreadRow};
use kite_core::sync::{Control, Event, Status, Syncer};
use kite_core::{keychain, logins};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

type Answer<T> = Result<T, String>;

/// Embedded images above this size are left out of the page.
const MAX_INLINE: i64 = 10_000_000;

pub struct App {
    pub store: Arc<Store>,
    /// Made-up mail, no network.
    pub sample: bool,
    in_use: AtomicBool,
    running: Mutex<HashMap<i64, Running>>,
    status: Mutex<HashMap<i64, Status>>,
    /// Embedded images by file ID. In memory only, because attachments are never kept.
    inline: Mutex<HashMap<i64, String>>,
}

struct Running {
    syncer: Syncer,
    control: Arc<Control>,
    task: tauri::async_runtime::JoinHandle<()>,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl App {
    pub fn new(store: Store, sample: bool) -> Self {
        Self {
            store: Arc::new(store),
            sample,
            in_use: AtomicBool::new(true),
            running: Mutex::default(),
            status: Mutex::default(),
            inline: Mutex::default(),
        }
    }

    /// Checks for mail more often while the window is in front.
    pub fn set_in_use(&self, in_use: bool) {
        self.in_use.store(in_use, Ordering::Relaxed);
        for r in self.running.lock().unwrap().values() {
            r.control.in_use.store(in_use, Ordering::Relaxed);
            if in_use {
                r.control.wake.notify_one();
            }
        }
    }

    fn syncer(&self, account: i64) -> Option<Syncer> {
        self.running.lock().unwrap().get(&account).map(|r| r.syncer.clone())
    }

    fn set_status(&self, handle: &AppHandle, account: i64, status: Status) {
        self.status.lock().unwrap().insert(account, status);
        let _ = handle.emit("status", ());
    }

    /// Reads the login from the Keychain and starts syncing, replacing any earlier sync.
    pub fn start(&self, handle: &AppHandle, account: &Account) {
        let gmail = keychain::load(&account.email).and_then(|c| Gmail::signed_in(API, c));
        let gmail = match gmail {
            Ok(gmail) => gmail,
            Err(e) => return self.set_status(handle, account.id, Status::Stopped { reason: e.to_string() }),
        };
        let syncer = Syncer::new(self.store.clone(), account.id, gmail);
        let control = Arc::new(Control::default());
        control.in_use.store(self.in_use.load(Ordering::Relaxed), Ordering::Relaxed);
        let (id, reporter) = (account.id, handle.clone());
        let task = tauri::async_runtime::spawn(syncer.clone().run(control.clone(), move |event| match event {
            Event::Status(status) => reporter.state::<App>().set_status(&reporter, id, status),
            Event::MailChanged => {
                let _ = reporter.emit("mail-changed", ());
            }
        }));
        if let Some(old) = self.running.lock().unwrap().insert(id, Running { syncer, control, task }) {
            old.task.abort();
        }
    }
}

/// Starts every connected account. The Keychain may ask the user first, so this runs off the main thread.
pub fn start_all(handle: AppHandle) {
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        match app.store.accounts() {
            Ok(accounts) => accounts.iter().for_each(|a| app.start(&handle, a)),
            Err(e) => eprintln!("could not read the accounts: {e}"),
        }
    });
}

#[derive(Serialize)]
pub struct AccountView {
    id: i64,
    email: String,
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
    for a in app.store.accounts().map_err(text)? {
        let labels = app.store.labels(a.id).map_err(text)?;
        let status = app.status.lock().unwrap().get(&a.id).cloned();
        accounts.push(AccountView { id: a.id, email: a.email, status, labels });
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
    keychain::load(&email).map_err(text)?;
    let id = app.store.add_account(&email).map_err(text)?;
    app.start(&handle, &Account { id, email });
    Ok(())
}

/// Signs in through the browser, with a downloaded client file or the registration another account uses.
#[tauri::command]
pub async fn sign_in(handle: AppHandle, app: State<'_, App>, client_file: Option<String>, same_as: Option<String>) -> Answer<()> {
    if app.sample {
        return Err("Sample mode never connects to Gmail.".into());
    }
    let client = match (client_file, same_as) {
        (Some(file), _) => OAuthClient::from_google_json(&file).map_err(text)?,
        (None, Some(email)) => keychain::load(&email).map_err(text)?.client,
        (None, None) => return Err("Choose the client file from Google Cloud first.".into()),
    };
    let (credentials, token) = oauth::login(&client, |url| open::that_detached(url)).await.map_err(text)?;
    let gmail = Gmail::new(API, &token.access_token).map_err(text)?;
    let email = gmail.profile().await.map_err(text)?.email_address;
    logins::save(&email, &credentials).map_err(text)?;
    connect(handle.clone(), handle.state(), email)
}

#[tauri::command(async)]
pub fn threads(app: State<App>, account: Option<i64>, label: String, limit: usize) -> Answer<Vec<ThreadRow>> {
    app.store.threads(account, &label, limit).map_err(text)
}

/// `None` means only Gmail can answer this query.
#[tauri::command(async)]
pub fn search(app: State<App>, account: Option<i64>, query: String) -> Answer<Option<Vec<ThreadRow>>> {
    app.store.search(account, &query, 200).map_err(text)
}

#[tauri::command]
pub async fn search_gmail(app: State<'_, App>, account: Option<i64>, query: String) -> Answer<Vec<ThreadRow>> {
    let ids: Vec<i64> = app.store.accounts().map_err(text)?.iter().map(|a| a.id).filter(|id| account.is_none_or(|a| a == *id)).collect();
    let (mut found, mut problem) = (vec![], None);
    for syncer in ids.into_iter().filter_map(|id| app.syncer(id)) {
        match syncer.search(&query).await {
            Ok(rows) => found.extend(rows),
            Err(e) => problem = Some(text(e)),
        }
    }
    match problem {
        Some(e) if found.is_empty() => Err(e),
        _ => {
            found.sort_by_key(|t| -t.date);
            Ok(found)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    html: String,
    subject: String,
    account: String,
    /// Senders whose remote images are held back.
    blocked: Vec<String>,
    files: Vec<FileView>,
}

#[derive(Serialize)]
pub struct FileView {
    id: i64,
    name: String,
    size: i64,
}

fn load(app: &App, id: i64) -> Answer<Thread> {
    app.store.thread(id).map_err(text)?.ok_or_else(|| "This conversation is no longer in Gmail.".into())
}

fn is_embedded(m: &StoredMail, i: usize) -> bool {
    let file = &m.mail.files[i];
    let shown = |id: &String| m.mail.html.as_ref().is_some_and(|html| html.contains(&format!("cid:{id}")));
    file.mime.starts_with("image/") && file.size <= MAX_INLINE && file.content_id.as_ref().is_some_and(shown)
}

fn blocked_senders(app: &App, thread: &Thread) -> Answer<Vec<String>> {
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
    let account = app.store.accounts().map_err(text)?.into_iter().find(|a| a.id == thread.account_id);
    let blocked = blocked_senders(&app, &thread)?;
    let (mut inline, mut files) = (Inline::new(), vec![]);
    let cache = app.inline.lock().unwrap();
    for m in &thread.messages {
        for (i, (file, id)) in m.mail.files.iter().zip(&m.file_ids).enumerate() {
            if !is_embedded(m, i) {
                files.push(FileView { id: *id, name: file.name.clone(), size: file.size });
            } else if let (Some(data), Some(content_id)) = (cache.get(id), &file.content_id) {
                inline.insert(content_id.clone(), data.clone());
            }
        }
    }
    Ok(ThreadView {
        html: thread_page(&thread.messages, blocked.is_empty(), &inline),
        subject: thread.messages.first().map(|m| m.mail.subject.clone()).unwrap_or_default(),
        account: account.map(|a| a.email).unwrap_or_default(),
        blocked,
        files,
    })
}

/// Fetches what a conversation still lacks: older messages and embedded images.
/// Returns whether anything arrived.
#[tauri::command]
pub async fn complete_thread(app: State<'_, App>, id: i64) -> Answer<bool> {
    let thread = load(&app, id)?;
    let Some(syncer) = app.syncer(thread.account_id) else { return Ok(false) };
    let mut changed = syncer.complete_thread(&thread.gmail_id).await.map_err(text)?;
    for m in &load(&app, id)?.messages {
        for (i, (file, id)) in m.mail.files.iter().zip(&m.file_ids).enumerate() {
            if !is_embedded(m, i) || app.inline.lock().unwrap().contains_key(id) {
                continue;
            }
            let bytes = syncer.attachment(&m.mail.gmail_id, &file.attachment_id).await.map_err(text)?;
            let mut cache = app.inline.lock().unwrap();
            if cache.values().map(String::len).sum::<usize>() > 64_000_000 {
                cache.clear();
            }
            cache.insert(*id, data_url(&file.mime, &bytes));
            changed = true;
        }
    }
    Ok(changed)
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    // The type comes from the email and lands inside an HTML attribute.
    let mime: String = mime.chars().filter(|c| c.is_ascii_alphanumeric() || "/+-.".contains(*c)).collect();
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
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
    let file = app.store.file(id).map_err(text)?.ok_or("This attachment is no longer in Gmail.")?;
    let syncer = app.syncer(file.account_id).ok_or("Connect this account to download attachments.")?;
    let bytes = syncer.attachment(&file.message_gmail_id, &file.file.attachment_id).await.map_err(text)?;
    let path = save_new(&handle.path().download_dir().map_err(text)?, &file.file.name, &bytes).map_err(text)?;
    // Makes macOS check the file before it can run, as it does for browser downloads.
    let flag = format!("0081;{:x};Kite;", logins::now());
    let marked = std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", &flag]).arg(&path).status();
    if !marked.is_ok_and(|s| s.success()) {
        let _ = std::fs::remove_file(&path);
        return Err("Could not mark the file as downloaded, so it was not kept.".into());
    }
    std::process::Command::new("/usr/bin/open").arg("-R").arg(&path).spawn().map_err(text)?;
    Ok(())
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

    #[test]
    fn image_types_cannot_break_out_of_the_page() {
        assert_eq!(data_url("image/png\"><b>", b"a"), "data:image/pngb;base64,YQ==");
    }
}
