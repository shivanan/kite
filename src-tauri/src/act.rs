//! Commands that change mail: actions, undo, writing and sending.

use crate::app::{load, text, Answer, App};
use kite_core::actions::{Action, Edit, Target};
use kite_core::attachments::{self, Includable};
use kite_core::compose::{self, Attached, Content, Kind, LocalDraft, Source};
use kite_core::event_changes::{self, EventChange};
use kite_core::email_html::{clean_outgoing, preview_page, print_page, IMAGE_SCHEME};
use kite_core::store::{Sender, MUTED};
use kite_core::timers::TimerBefore;
use kite_core::{logins, mail};
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, State, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const UNDO_WINDOW: i64 = 10_000;

/// Something Z can take back.
pub enum Undo {
    Labels { edits: Vec<Edit>, what: String },
    /// An email in its undo window, and what "send and mark done" archived.
    Send { draft: i64, edits: Vec<Edit> },
    /// A snooze or reminder that was set or removed.
    Timers { edits: Vec<Edit>, timers: Vec<TimerBefore>, what: String },
    Discard { account: i64, content: Box<Content> },
    Event { changes: Vec<EventChange>, what: String },
}

#[derive(Serialize)]
pub struct Undone {
    what: String,
    /// A draft to open again.
    draft: Option<i64>,
}

pub fn now() -> i64 {
    logins::now() as i64 * 1000
}

pub fn changed(handle: &AppHandle) {
    let app = handle.state::<App>();
    app.wake_outboxes();
    let _ = handle.emit("drafts-changed", ());
}

/// Makes sure a label exists. The first time needs a connection; after that it works offline.
pub async fn ensure_label(app: &App, account: i64, name: &str) -> Answer<String> {
    if let Some(id) = app.store.label_named(account, name).map_err(text)? {
        return Ok(id);
    }
    if app.sample {
        let label = kite_core::gmail::Label { id: format!("Label_{name}"), name: name.into(), kind: "user".into() };
        app.store.add_label(account, &label).map_err(text)?;
        return Ok(label.id);
    }
    let syncer = app.syncer(account).ok_or("Connect this account first.")?;
    syncer.ensure_label(name).await.map_err(|e| format!("The label \"{name}\" could not be created: {e}"))
}

/// Returns whether anything changed.
#[tauri::command]
pub async fn act(handle: AppHandle, app: State<'_, App>, targets: Vec<Target>, action: Action, what: String) -> Answer<bool> {
    if action == Action::Mute {
        for account in app.store.accounts().map_err(text)? {
            if targets.iter().any(|t| matches!(app.store.labels_on(&[*t]), Ok(Some((a, _))) if a == account.id)) {
                ensure_label(&app, account.id, MUTED).await?;
            }
        }
    }
    let edits = app.store.act(&targets, &action, "user").map_err(text)?;
    if edits.is_empty() {
        return Ok(false);
    }
    app.undo.lock().unwrap().push(Undo::Labels { edits, what });
    changed(&handle);
    Ok(true)
}

/// Happens by itself when you look at an email, so it isn't something to undo.
#[tauri::command(async)]
pub fn mark_read(handle: AppHandle, app: State<App>, target: Target) -> Answer<bool> {
    let edits = app.store.act(&[target], &Action::Read, "opened").map_err(text)?;
    changed(&handle);
    Ok(!edits.is_empty())
}

#[tauri::command(async)]
pub fn undo(handle: AppHandle, app: State<App>) -> Answer<Option<Undone>> {
    let Some(last) = app.undo.lock().unwrap().pop() else { return Ok(None) };
    let done = match last {
        Undo::Labels { edits, what } => {
            app.store.undo(&edits).map_err(text)?;
            Undone { what: format!("Undone: {what}"), draft: None }
        }
        Undo::Send { draft, edits } => {
            if !app.store.unqueue_draft(draft).map_err(text)? {
                return Ok(Some(Undone { what: "Too late to undo: that email has been sent.".into(), draft: None }));
            }
            app.store.undo(&edits).map_err(text)?;
            Undone { what: "Not sent.".into(), draft: Some(draft) }
        }
        Undo::Timers { edits, timers, what } => {
            app.store.undo(&edits).map_err(text)?;
            app.store.undo_timers(&timers).map_err(text)?;
            Undone { what: format!("Undone: {what}"), draft: None }
        }
        Undo::Discard { account, content } => {
            let id = app.store.new_draft(account, &content, now()).map_err(text)?;
            Undone { what: "Draft restored.".into(), draft: Some(id) }
        }
        Undo::Event { changes, what } => {
            let what = match app.store.undo_events(&changes, now()).map_err(text)? {
                event_changes::Undone::Yes => format!("Undone: {what}"),
                event_changes::Undone::TooLate(why) => why.into(),
            };
            app.wake_event_senders();
            let _ = handle.emit("calendar-changed", ());
            return Ok(Some(Undone { what, draft: None }));
        }
    };
    changed(&handle);
    Ok(Some(done))
}

#[derive(Serialize)]
pub struct Choices {
    account: i64,
    /// ID, name, and whether it is on all of the conversations, or `None` if on none.
    labels: Vec<(String, String, Option<bool>)>,
}

#[tauri::command(async)]
pub fn label_choices(app: State<App>, targets: Vec<Target>) -> Answer<Choices> {
    let (account, on) = app.store.labels_on(&targets).map_err(text)?.ok_or("Labels belong to one account. Select conversations from just one.")?;
    let labels = app.store.labels(account).map_err(text)?;
    Ok(Choices { account, labels: labels.into_iter().map(|(id, name)| (id.clone(), name, on.get(&id).copied())).collect() })
}

#[tauri::command]
pub async fn create_label(app: State<'_, App>, account: i64, name: String) -> Answer<String> {
    ensure_label(&app, account, name.trim()).await
}

// Writing

#[derive(Serialize)]
pub struct SenderView {
    account: i64,
    #[serde(flatten)]
    sender: Sender,
}

#[tauri::command(async)]
pub fn senders(app: State<App>) -> Answer<Vec<SenderView>> {
    let mut all = vec![];
    for account in app.store.accounts().map_err(text)? {
        let senders = app.store.aliases(account.id).map_err(text)?;
        all.extend(senders.into_iter().map(|sender| SenderView { account: account.id, sender }));
    }
    Ok(all)
}

#[tauri::command(async)]
pub fn people(app: State<App>, typed: String) -> Answer<Vec<String>> {
    app.store.people(typed.trim()).map_err(text)
}

#[tauri::command(async)]
pub fn drafts(app: State<App>, account: Option<i64>) -> Answer<Vec<LocalDraft>> {
    app.store.drafts(account).map_err(text)
}

fn find_draft(app: &App, id: i64) -> Answer<LocalDraft> {
    app.store.draft(id).map_err(text)?.ok_or_else(|| "That draft no longer exists.".into())
}

#[tauri::command(async)]
pub fn draft(app: State<App>, id: i64) -> Answer<LocalDraft> {
    find_draft(&app, id)
}

#[tauri::command(async)]
pub fn new_draft(app: State<App>, account: i64) -> Answer<LocalDraft> {
    let senders = app.store.aliases(account).map_err(text)?;
    let id = app.store.new_draft(account, &compose::blank(&senders[0]), now()).map_err(text)?;
    find_draft(&app, id)
}

/// `selected` is the part of the email you selected, which goes above your words.
#[tauri::command]
pub async fn answer_draft(app: State<'_, App>, thread: i64, message: i64, kind: Kind, selected: Option<String>) -> Answer<LocalDraft> {
    let (account, mut content) = start_answer(&app, thread, message, kind).await?;
    content.html = selected.map(|html| compose::quoted(&html)).unwrap_or_default();
    let id = app.store.new_draft(account, &content, now()).map_err(text)?;
    find_draft(&app, id)
}

/// An answer without your words yet, and the account it is from.
pub async fn start_answer(app: &App, thread: i64, message: i64, kind: Kind) -> Answer<(i64, Content)> {
    let thread = load(app, thread)?;
    let original = thread.messages.iter().find(|m| m.id == message).ok_or("That message is no longer here.")?;
    let mut headers = app.store.headers(message).map_err(text)?;
    if let (None, Some(syncer)) = (&headers, app.syncer(thread.account_id)) {
        // Only matters if the sender set a separate reply address, so don't hold you up for long.
        let asked = tokio::time::timeout(std::time::Duration::from_secs(3), syncer.headers(message)).await;
        headers = asked.ok().and_then(Result::ok).flatten();
    }
    let senders = app.store.aliases(thread.account_id).map_err(text)?;
    Ok((thread.account_id, compose::answer(kind, original, headers.as_ref(), &senders)))
}

/// The files of the conversation around an email you're writing, and the account that has them.
#[derive(Serialize)]
pub struct Around {
    account: i64,
    files: Vec<Includable>,
}

/// `None` if the conversation is no longer here.
#[tauri::command(async)]
pub fn files_around(app: State<App>, message: i64) -> Answer<Option<Around>> {
    let Some(thread) = app.store.thread_of(message).map_err(text)? else { return Ok(None) };
    let thread = load(&app, thread)?;
    Ok(Some(Around { account: thread.account_id, files: attachments::includable(&thread.messages, now()) }))
}

/// Returns `false` if the email is already on its way.
#[tauri::command(async)]
pub fn save_draft(app: State<App>, id: i64, account: i64, content: Content) -> Answer<bool> {
    app.store.save_draft(id, account, &Content { html: clean_outgoing(&content.html), ..content }, now()).map_err(text)
}

/// Swaps the signature when you choose another address.
#[tauri::command(async)]
pub fn change_sender(app: State<App>, below: String, old: String, new_account: i64, new: String) -> Answer<String> {
    let all = senders(app)?;
    let old = all.iter().find(|s| s.sender.email == old);
    let new = all.iter().find(|s| s.sender.email == new && s.account == new_account).ok_or("That address is not available.")?;
    let rest = old.and_then(|o| below.strip_prefix(compose::blank(&o.sender).below.as_str())).unwrap_or(&below);
    Ok(compose::blank(&new.sender).below + rest)
}

#[tauri::command(async)]
pub fn attach(app: State<App>, name: String, mime: String, data: String, inline: bool) -> Answer<Attached> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let bytes = STANDARD.decode(data).map_err(text)?;
    let folder = app.folder.join("outgoing");
    std::fs::create_dir_all(&folder).map_err(text)?;
    let id = kite_core::send::new_send_id();
    let path = folder.join(&id);
    std::fs::write(&path, &bytes).map_err(text)?;
    Ok(Attached { name, mime, size: bytes.len() as i64, content_id: inline.then(|| compose::picture_id(&id)), source: Source::Copy { path: path.to_string_lossy().into() } })
}

/// Queues a saved draft, or schedules it for `at`. An error means it can't be sent as it is.
#[tauri::command(async)]
pub fn send_draft(handle: AppHandle, app: State<App>, id: i64, instantly: bool, at: Option<i64>, done: Option<Target>) -> Answer<()> {
    let draft = find_draft(&app, id)?;
    if let Some(problem) = compose::problem(&draft.content) {
        return Err(problem);
    }
    let send_at = at.unwrap_or(now() + if instantly { 0 } else { UNDO_WINDOW });
    if at.is_some_and(|at| at <= now()) {
        return Err("Choose a time in the future.".into());
    }
    if draft.content.remind.is_some_and(|remind| remind <= send_at) {
        return Err("The reminder is due before this email goes out. Choose a later one with Cmd+Shift+H.".into());
    }
    let promised = match at {
        Some(at) => app.store.schedule_draft(id, at, "user"),
        None => app.store.queue_draft(id, send_at, "user"),
    };
    if !promised.map_err(text)? {
        return Err("This email is already being sent.".into());
    }
    let edits = match done {
        Some(target) => app.store.act(&[target], &Action::Archive, "user").map_err(text)?,
        None => vec![],
    };
    if !instantly {
        app.undo.lock().unwrap().push(Undo::Send { draft: id, edits });
    } else if !edits.is_empty() {
        app.undo.lock().unwrap().push(Undo::Labels { edits, what: "mark done".into() });
    }
    changed(&handle);
    Ok(())
}

/// Sends the last email without waiting out its undo window. `false` means none was waiting.
#[tauri::command(async)]
pub fn send_now(handle: AppHandle, app: State<App>) -> Answer<bool> {
    let Some(id) = app.store.send_now(now()).map_err(text)? else { return Ok(false) };
    // The email can't be undone any more, but what it marked done can.
    let mut undo = app.undo.lock().unwrap();
    if let Some(at) = undo.iter().rposition(|u| matches!(u, Undo::Send { draft, .. } if *draft == id)) {
        if let Undo::Send { edits, .. } = undo.remove(at) {
            if !edits.is_empty() {
                undo.insert(at, Undo::Labels { edits, what: "mark done".into() });
            }
        }
    }
    drop(undo);
    changed(&handle);
    Ok(true)
}

/// Turns a scheduled email back into a draft. `false` means it has already gone out.
#[tauri::command(async)]
pub fn unschedule(handle: AppHandle, app: State<App>, id: i64) -> Answer<bool> {
    let stopped = app.store.unqueue_draft(id).map_err(text)?;
    changed(&handle);
    Ok(stopped)
}

#[tauri::command(async)]
pub fn discard_draft(handle: AppHandle, app: State<App>, id: i64, undoable: bool) -> Answer<()> {
    let draft = find_draft(&app, id)?;
    if matches!(draft.state, compose::State::Queued | compose::State::Scheduled | compose::State::Sending) {
        return Err("This email is already being sent.".into());
    }
    // Copies of attachments stay until the next start, in case you undo.
    app.store.forget_draft(id).map_err(text)?;
    if undoable {
        app.undo.lock().unwrap().push(Undo::Discard { account: draft.account_id, content: Box::new(draft.content) });
    }
    changed(&handle);
    Ok(())
}

/// Removes attachment copies that no draft uses. Only ever looks in Kite's own folder.
pub fn tidy_outgoing(app: &App) {
    let Ok(drafts) = app.store.drafts(None) else { return };
    let used: Vec<String> = drafts.into_iter().flat_map(|d| d.content.files).filter_map(|f| match f.source {
        Source::Copy { path } => Some(path),
        Source::Gmail { .. } => None,
    }).collect();
    for file in std::fs::read_dir(app.folder.join("outgoing")).into_iter().flatten().flatten() {
        if !used.contains(&file.path().to_string_lossy().into_owned()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[tauri::command(async)]
pub fn clean_html(html: String) -> String {
    clean_outgoing(&html)
}

/// The part below what you typed, or a whole draft, as a page for a sandboxed frame.
#[tauri::command(async)]
pub fn preview(html: String) -> String {
    preview_page(&html)
}

// Unsubscribe and print

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Unsubscribe {
    /// Kite can do it with one request.
    Request { site: String },
    /// Opens a page in the browser.
    Page { url: String, site: String },
    Email { address: String, subject: String },
}

struct Way {
    how: Unsubscribe,
    url: Option<Url>,
}

fn unsubscribe_way(headers: &mail::Headers) -> Option<Way> {
    let links: Vec<Url> = headers.unsubscribe.split(',').filter_map(|l| Url::parse(l.trim().trim_matches(['<', '>'])).ok()).collect();
    let web = links.iter().find(|u| u.scheme() == "https" && u.domain().is_some_and(|d| d.contains('.')));
    if let Some(url) = web {
        let site = url.host_str().unwrap_or_default().to_string();
        let how = if headers.one_click { Unsubscribe::Request { site } } else { Unsubscribe::Page { url: url.to_string(), site } };
        return Some(Way { how, url: Some(url.clone()) });
    }
    let mailto = links.iter().find(|u| u.scheme() == "mailto")?;
    let subject = mailto.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("subject")).map_or("Unsubscribe".into(), |(_, v)| v.into_owned());
    Some(Way { how: Unsubscribe::Email { address: mailto.path().to_string(), subject }, url: None })
}

async fn find_way(app: &App, thread: i64) -> Answer<Way> {
    let thread = load(app, thread)?;
    for m in thread.messages.iter().rev() {
        let headers = match (app.store.headers(m.id).map_err(text)?, app.syncer(thread.account_id)) {
            (Some(headers), _) => Some(headers),
            (None, Some(syncer)) => syncer.headers(m.id).await.map_err(text)?,
            (None, None) => None,
        };
        if let Some(way) = headers.as_ref().and_then(unsubscribe_way) {
            return Ok(way);
        }
    }
    Err("This sender doesn't offer a way to unsubscribe. Try a link in the email.".into())
}

/// Says how unsubscribing would work, without contacting anyone.
#[tauri::command]
pub async fn unsubscribe_options(app: State<'_, App>, thread: i64) -> Answer<Unsubscribe> {
    Ok(find_way(&app, thread).await?.how)
}

/// Called only after you confirm.
#[tauri::command]
pub async fn unsubscribe(app: State<'_, App>, thread: i64) -> Answer<()> {
    let way = find_way(&app, thread).await?;
    if app.sample {
        return Err("Sample mode never contacts anyone.".into());
    }
    match (way.how, way.url) {
        (Unsubscribe::Request { site }, Some(url)) => kite_core::mail::one_click_unsubscribe(url.as_str())
            .await
            .map_err(|e| format!("{site} did not accept the request: {e}")),
        (Unsubscribe::Page { url, .. }, _) => open::that_detached(url).map_err(text),
        _ => Err("Unsubscribe by email instead.".into()),
    }
}

/// Opens the conversation in its own window and brings up the print dialog.
#[tauri::command]
pub async fn print(handle: AppHandle, thread: i64) -> Answer<()> {
    if let Some(old) = handle.get_webview_window("print") {
        old.destroy().map_err(text)?;
    }
    let url = Url::parse(&format!("{PRINT_SCHEME}://localhost/{thread}")).map_err(text)?;
    WebviewWindowBuilder::new(&handle, "print", WebviewUrl::CustomProtocol(url))
        .title("Print")
        .inner_size(760.0, 800.0)
        .on_navigation(|url| {
            // Only the page itself. Links do nothing here.
            url.scheme() == PRINT_SCHEME
        })
        .on_page_load(|window, load| {
            if load.event() == PageLoadEvent::Finished {
                let _ = window.print();
            }
        })
        .build()
        .map_err(text)?;
    Ok(())
}

pub const PRINT_SCHEME: &str = "kite-print";

pub fn printable(handle: &AppHandle, path: &str) -> Answer<String> {
    let app = handle.state::<App>();
    let thread = load(&app, path.trim_start_matches('/').parse().map_err(text)?)?;
    let show_images = crate::app::blocked_senders(&app, &thread)?.is_empty();
    debug_assert!(IMAGE_SCHEME != PRINT_SCHEME);
    Ok(print_page(&thread.messages, show_images))
}

// Window

#[tauri::command(async)]
pub fn set_zoom(app: State<App>, window: WebviewWindow, zoom: f64) -> Answer<()> {
    let zoom = zoom.clamp(0.5, 3.0);
    window.set_zoom(zoom).map_err(text)?;
    app.store.set_setting("zoom", &zoom.to_string()).map_err(text)
}

#[tauri::command(async)]
pub fn zoom(app: State<App>) -> Answer<f64> {
    Ok(app.store.setting("zoom").map_err(text)?.and_then(|z| z.parse().ok()).unwrap_or(1.0))
}

/// Light, dark, or like the Mac. For every window, and the emails in them.
pub fn wear(handle: &AppHandle, look: &str) {
    handle.set_theme(match look {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    });
}

/// `light`, `dark` or `auto`.
#[tauri::command(async)]
pub fn set_look(handle: AppHandle, app: State<App>, look: String) -> Answer<()> {
    wear(&handle, &look);
    app.store.set_setting("look", &look).map_err(text)
}

/// Whether lists show each conversation on one line.
#[tauri::command(async)]
pub fn compact(app: State<App>) -> Answer<bool> {
    Ok(app.store.setting("compact").map_err(text)?.as_deref() == Some("yes"))
}

#[tauri::command(async)]
pub fn set_compact(app: State<App>, compact: bool) -> Answer<()> {
    app.store.set_setting("compact", if compact { "yes" } else { "no" }).map_err(text)
}

/// Tells the key monitor whether an email has focus.
#[tauri::command]
pub fn set_reading(reading: bool) {
    #[cfg(target_os = "macos")]
    crate::reader_keys::READING.store(reading, Ordering::Relaxed);
}

/// Opens a link you chose with the keyboard, under the same rules as a click.
#[tauri::command(async)]
pub fn open_url(handle: AppHandle, url: String) -> Answer<()> {
    crate::allow_navigation(&handle, &Url::parse(&url).map_err(text)?);
    Ok(())
}

#[tauri::command(async)]
pub fn check_now(app: State<App>) {
    app.wake_syncs();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(list: &str, one_click: bool) -> Option<Unsubscribe> {
        unsubscribe_way(&mail::Headers { unsubscribe: list.into(), one_click, ..Default::default() }).map(|w| w.how)
    }

    #[test]
    fn unsubscribing_only_uses_safe_addresses() {
        assert!(matches!(way("<mailto:u@x.test?subject=bye>, <https://x.test/u?a=1>", true), Some(Unsubscribe::Request { site }) if site == "x.test"));
        assert!(matches!(way("<https://x.test/u>", false), Some(Unsubscribe::Page { .. })));
        assert!(matches!(way("<mailto:u@x.test?subject=bye>", true), Some(Unsubscribe::Email { address, subject }) if address == "u@x.test" && subject == "bye"));
        for bad in ["", "<http://x.test/u>", "<https://127.0.0.1/u>", "<https://localhost/u>", "<file:///etc/passwd>", "nonsense"] {
            assert!(way(bad, true).is_none(), "{bad}");
        }
    }
}
