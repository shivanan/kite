//! Keeps one account's local mail matching Gmail.
//!
//! ```text
//!  first time:  save history position --> queue inbox --> download --> queue the rest --> download
//!  after that:  ask what changed since the position --> apply --> download new messages
//!  position too old (404):  list everything again --> fix differences --> download what's missing
//! ```
//! Only reads from Gmail. Safe to stop at any point: progress lives in the database.

use crate::attachments;
use crate::gmail::{Gmail, Label, MessageRef};
use crate::mail::{calendar_text, missing_texts, Headers, Mail};
use crate::older;
use crate::people;
use crate::store::{Change, Filter, Queue, Snapshot, Store, ThreadRow, RANK_REST};
use crate::{Error, Result};
use base64::{engine::general_purpose::URL_SAFE, Engine};
use futures_util::{stream, StreamExt};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

const PARALLEL: usize = 6;
const CHUNK: usize = 10;
const PAGE: u32 = 500;
/// Gmail searches download at most this many messages that aren't here yet.
const SEARCH_RESULTS: u32 = 10;
/// Scrolling past the mail that is here looks at this many older ones, and downloads at most the second number.
const OLDER_LISTED: u32 = 100;
const OLDER_FETCHED: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Status {
    Syncing,
    Downloading { waiting: i64 },
    /// `failed` messages exist in Gmail but could not be downloaded.
    UpToDate { failed: i64 },
    /// Will try again by itself.
    Retrying { reason: String },
    /// Needs the user.
    Stopped { reason: String },
}

pub enum Event {
    Status(Status),
    /// Something may also wait to go to Gmail.
    MailChanged,
    /// This many conversations came back to the inbox.
    Returned(usize),
}

/// Lets the app hurry or slow the sync.
#[derive(Default)]
pub struct Control {
    pub in_use: AtomicBool,
    pub wake: Notify,
}

impl Control {
    fn poll_every(&self) -> Duration {
        Duration::from_secs(if self.in_use.load(Ordering::Relaxed) { 15 } else { 60 })
    }

    pub(crate) async fn pause(&self, time: Duration) {
        let _ = tokio::time::timeout(time, self.wake.notified()).await;
    }
}

#[derive(Clone)]
pub struct Syncer {
    store: Arc<Store>,
    account: i64,
    gmail: Gmail,
}

impl Syncer {
    pub fn new(store: Arc<Store>, account: i64, gmail: Gmail) -> Self {
        Self { store, account, gmail }
    }

    /// Runs until dropped, or until the login stops working.
    pub async fn run(self, control: Arc<Control>, report: impl Fn(Event)) {
        const FIRST_RETRY: Duration = Duration::from_secs(5);
        let mut retry = FIRST_RETRY;
        report(Event::Status(Status::Syncing));
        let mut know_aliases = false;
        let mut slowed = false;
        loop {
            let started = Instant::now();
            if !know_aliases {
                // Only composing needs these, so a failure here must not stop mail.
                if let Ok(aliases) = self.gmail.in_background().aliases().await {
                    know_aliases = self.store.set_aliases(self.account, &aliases).is_ok();
                }
            }
            match self.round(&control, &report).await {
                // The next request waits a minute by itself. Only worth mentioning if that didn't help.
                Err(Error::RateLimited) if !slowed => {
                    slowed = true;
                    control.pause(FIRST_RETRY).await;
                }
                Ok(queue) => {
                    (retry, slowed) = (FIRST_RETRY, false);
                    report(Event::Status(Status::UpToDate { failed: queue.failed }));
                    control.pause(self.until_next_look(&control)).await;
                }
                Err(e @ (Error::LoginExpired(_) | Error::BlockedByAdmin | Error::Login(_))) => {
                    report(Event::Status(Status::Stopped { reason: e.to_string() }));
                    return;
                }
                Err(e) => {
                    // A long run that worked until now is not a repeat of the last failure.
                    if started.elapsed() > Duration::from_secs(60) {
                        retry = FIRST_RETRY;
                    }
                    report(Event::Status(Status::Retrying { reason: e.to_string() }));
                    control.pause(retry).await;
                    retry = (retry * 2).min(Duration::from_secs(300));
                }
            }
        }
    }

    /// Sooner than usual if something is about to come back.
    fn until_next_look(&self, control: &Control) -> Duration {
        let due = self.store.next_timer(self.account).ok().flatten().map(|at| at - now()).filter(|ms| *ms > 0);
        control.poll_every().min(due.map_or(Duration::MAX, |ms| Duration::from_millis(ms as u64)))
    }

    async fn run_timers(&self, report: &impl Fn(Event)) -> Result<()> {
        if self.store.any_lost(self.account)? {
            self.read_labels(&self.gmail.in_background()).await?;
            self.store.look_at_lost_again(self.account)?;
        }
        if self.store.share_timers(self.account, now())? {
            report(Event::MailChanged);
        }
        let count = self.store.run_timers(self.account, now())?;
        if count > 0 {
            report(Event::Returned(count));
        }
        Ok(())
    }

    /// Deletes Kite's labels for times long past. One that Gmail won't delete can stay.
    pub async fn tidy_marks(&self) -> Result<()> {
        for label in self.store.old_marks(self.account, now())? {
            match self.gmail.in_background().delete_label(&label).await {
                Ok(()) | Err(Error::NotFound) => self.store.forget_mark(self.account, &label)?,
                Err(Error::Api { status: 400..=499, .. }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Catches up, then downloads everything queued, checking for new mail along the way.
    async fn round(&self, control: &Control, report: &impl Fn(Event)) -> Result<Queue> {
        loop {
            if self.catch_up().await? {
                report(Event::MailChanged);
            }
            self.run_timers(report).await?;
            let next_poll = Instant::now() + control.poll_every();
            loop {
                let more = self.download().await?;
                let queue = self.store.queue(self.account)?;
                if !more {
                    self.tidy_marks().await?;
                    return Ok(queue);
                }
                report(Event::MailChanged);
                self.run_timers(report).await?;
                report(Event::Status(Status::Downloading { waiting: queue.waiting }));
                if Instant::now() >= next_poll {
                    break;
                }
            }
        }
    }

    /// Applies everything that changed in Gmail. Returns whether anything did.
    pub async fn catch_up(&self) -> Result<bool> {
        let gmail = self.gmail.in_background();
        let Some(cursor) = self.store.cursor(self.account)? else {
            // The position comes first: changes made while listing are then replayed, not lost.
            let cursor = gmail.profile().await?.history_id;
            self.read_labels(&gmail).await?;
            let inbox = self.list(&gmail, Some(("labelIds", "INBOX"))).await?;
            self.store.begin(self.account, &cursor, &inbox)?;
            return Ok(true);
        };
        match self.changes_since(&gmail, &cursor).await {
            Ok((changes, latest)) => {
                if !changes.is_empty() {
                    self.read_labels(&gmail).await?;
                }
                if !changes.is_empty() || latest != cursor {
                    self.store.apply(self.account, &changes, &latest)?;
                }
                Ok(!changes.is_empty())
            }
            Err(Error::NotFound) => self.rebuild(&gmail).await.map(|()| true),
            Err(e) => Err(e),
        }
    }

    async fn changes_since(&self, gmail: &Gmail, cursor: &str) -> Result<(Vec<Change>, String)> {
        let (mut changes, mut page) = (vec![], None);
        loop {
            let batch = gmail.history(cursor, page.as_deref()).await?;
            for record in batch.history {
                changes.extend(record.messages_added.into_iter().map(|i| Change::Added(i.message)));
                changes.extend(record.labels_added.into_iter().map(|i| Change::Labels { message: i.message, add: i.label_ids, remove: vec![] }));
                changes.extend(record.labels_removed.into_iter().map(|i| Change::Labels { message: i.message, add: vec![], remove: i.label_ids }));
                changes.extend(record.messages_deleted.into_iter().map(|i| Change::Deleted(i.message)));
            }
            page = batch.next_page_token;
            if page.is_none() {
                return Ok((changes, batch.history_id));
            }
        }
    }

    async fn read_labels(&self, gmail: &Gmail) -> Result<Vec<Label>> {
        let labels = gmail.labels().await?;
        self.store.set_labels(self.account, &labels)?;
        for id in self.store.labels_without_tone(self.account)? {
            // Only a colour: mail matters more, and Kite asks again next time.
            let Ok(colour) = gmail.label_colour(&id).await else { break };
            self.store.set_label_tone(self.account, &id, people::label_tone(colour.as_deref()))?;
        }
        Ok(labels)
    }

    async fn rebuild(&self, gmail: &Gmail) -> Result<()> {
        let cursor = gmail.profile().await?.history_id;
        let labels = self.read_labels(gmail).await?;
        let messages = self.list(gmail, None).await?;
        let mut members = HashMap::new();
        for label in labels {
            let ids = self.list(gmail, Some(("labelIds", &label.id))).await?.into_iter().map(|m| m.id).collect();
            members.insert(label.id, ids);
        }
        self.store.rebuild(self.account, &Snapshot { messages, labels: members }, &cursor)
    }

    async fn list(&self, gmail: &Gmail, filter: Option<(&str, &str)>) -> Result<Vec<MessageRef>> {
        let (mut all, mut token) = (vec![], None);
        loop {
            let page = gmail.messages(filter, token.as_deref(), PAGE).await?;
            all.extend(page.messages);
            token = page.next_page_token;
            if token.is_none() {
                return Ok(all);
            }
        }
    }

    /// Downloads the next few queued messages. Returns `false` when there is nothing left to do.
    pub async fn download(&self) -> Result<bool> {
        self.store.room()?;
        let ids = self.store.next_queued(self.account, CHUNK)?;
        if ids.is_empty() {
            if self.store.listed(self.account)? {
                if self.store.all_mail()? || self.store.mail_since(self.account)?.is_some() {
                    return Ok(false);
                }
                self.want_recent().await?;
                return Ok(true);
            }
            // The inbox is here. Now queue the rest of the mailbox, newest first.
            let all = self.list(&self.gmail.in_background(), None).await?;
            self.store.enqueue(self.account, &all, RANK_REST)?;
            self.store.set_listed(self.account)?;
            return Ok(true);
        }
        self.fetch(&self.gmail.in_background(), ids).await?;
        Ok(true)
    }

    /// Chooses what to download without being asked, see `older.rs`.
    async fn want_recent(&self) -> Result<()> {
        let gmail = self.gmail.in_background();
        let since = now() - older::KEEP;
        let query = format!("after:{}", since / 1000);
        let (mut all, mut token) = (vec![], None);
        loop {
            let page = gmail.matching(None, &query, true, token.as_deref(), PAGE).await?;
            all.extend(page.messages);
            token = page.next_page_token;
            if token.is_none() {
                break;
            }
        }
        for label in ["STARRED", "DRAFT"].map(String::from).into_iter().chain(self.store.kite_labels(self.account)?) {
            match self.list(&gmail, Some(("labelIds", &label))).await {
                Ok(found) => all.extend(found),
                // The label has just been deleted.
                Err(Error::NotFound | Error::Api { status: 400, .. }) => {}
                Err(e) => return Err(e),
            }
        }
        self.store.want(self.account, &all, since)
    }

    /// Gets some mail of a place in the app from before a moment. Returns from when on the place is complete now,
    /// or `None` once nothing older is left in Gmail.
    pub async fn older(&self, place: &str, filter: Option<Filter>, before: i64) -> Result<Option<i64>> {
        let Some((label, words)) = older::question(place, filter) else { return Ok(None) };
        let hidden = matches!(label, Some("TRASH" | "SPAM"));
        // Gmail counts in seconds, so those of the same second come again. They are here already.
        let query = format!("{words} before:{}", before / 1000 + 1);
        let page = self.gmail.matching(label, query.trim(), hidden, None, OLDER_LISTED).await?;
        let (mut looked, mut missing) = (vec![], vec![]);
        let mut all = page.next_page_token.is_none();
        for m in page.messages {
            if !self.store.has(self.account, &m.id)? {
                if missing.len() == OLDER_FETCHED {
                    all = false;
                    break;
                }
                missing.push(m.id.clone());
            }
            looked.push(m.id);
        }
        self.fetch(&self.gmail, missing).await?;
        if all {
            return Ok(None);
        }
        let mut reached = before - 1000;
        for id in looked {
            if let Some(date) = self.store.date_of(self.account, &id)? {
                reached = reached.min(date);
            }
        }
        Ok(Some(reached))
    }

    /// Downloads and saves messages. One that Gmail refuses doesn't hold up the others.
    async fn fetch(&self, gmail: &Gmail, ids: Vec<String>) -> Result<()> {
        let mut results = stream::iter(ids)
            .map(|id| async move {
                let mail = fetch_one(gmail, &id).await;
                (id, mail)
            })
            .buffer_unordered(PARALLEL);
        let (mut mails, mut problem) = (vec![], None);
        while let Some((id, result)) = results.next().await {
            match result {
                Ok(mail) => mails.push(mail),
                // Deleted since it was queued.
                Err(Error::NotFound) => self.store.unqueue(self.account, &id)?,
                Err(e @ (Error::BadResponse(_) | Error::Api { status: 400..=499, .. })) => {
                    eprintln!("could not download a message: {e}");
                    self.store.delay(self.account, &id, true)?;
                }
                Err(e) => {
                    if matches!(e, Error::Network(_) | Error::Api { .. }) {
                        self.store.delay(self.account, &id, false)?;
                    }
                    problem = Some(e);
                }
            }
        }
        self.store.save(self.account, &mails)?;
        problem.map_or(Ok(()), Err)
    }

    /// Fetches this thread's missing messages ahead of the queue. Returns whether any were missing.
    pub async fn complete_thread(&self, thread: &str) -> Result<bool> {
        let missing = self.store.queued_in_thread(self.account, thread)?;
        if missing.is_empty() {
            return Ok(false);
        }
        self.fetch(&self.gmail, missing).await?;
        Ok(true)
    }

    /// Finds out what telling attachments from signature images, and new versions from copies, still needs.
    /// Returns whether it learned anything.
    pub async fn complete_files(&self, id: i64) -> Result<bool> {
        let Some(thread) = self.store.thread(id)? else { return Ok(false) };
        let mut learned = false;
        for m in thread.messages.iter().filter(|m| attachments::unsure(&m.mail)) {
            let fresh: Mail = self.gmail.message(&m.mail.gmail_id).await?.into();
            let same = fresh.files.len() == m.mail.files.len() && fresh.files.iter().zip(&m.mail.files).all(|(a, b)| a.name == b.name && a.size == b.size);
            for (i, file) in m.file_ids.iter().enumerate() {
                self.store.set_file_inline(*file, same && fresh.files[i].inline == Some(true))?;
            }
            learned = true;
        }
        for id in attachments::to_compare(&thread.messages) {
            let Some(file) = self.store.file(id)? else { continue };
            let bytes = self.attachment(&file.message_gmail_id, &file.file.attachment_id).await?;
            self.store.set_file_hash(id, &URL_SAFE.encode(Sha256::digest(&bytes)))?;
            learned = true;
        }
        Ok(learned)
    }

    /// The headers for answering a message, asking Gmail if they aren't stored yet.
    pub async fn headers(&self, message: i64) -> Result<Option<Headers>> {
        if let Some(headers) = self.store.headers(message)? {
            return Ok(Some(headers));
        }
        let Some(gmail_id) = self.store.gmail_id(message)? else { return Ok(None) };
        let headers = Headers::from(&self.gmail.message_headers(&gmail_id).await?);
        self.store.set_headers(message, &headers)?;
        Ok(Some(headers))
    }

    /// Finds a label by name, creating it in Gmail if needed.
    pub async fn ensure_label(&self, name: &str) -> Result<String> {
        if let Some(id) = self.store.label_named(self.account, name)? {
            return Ok(id);
        }
        // Another device may have made it already.
        let existing = self.gmail.labels().await?.into_iter().find(|l| l.name.eq_ignore_ascii_case(name));
        let label = match existing {
            Some(label) => label,
            None => self.gmail.create_label(name).await?,
        };
        self.store.add_label(self.account, &label)?;
        Ok(label.id)
    }

    /// Asks Gmail, which can also find mail that isn't here yet. Returns some results, and the page to ask for next.
    pub async fn search(&self, query: &str, page: Option<&str>) -> Result<(Vec<ThreadRow>, Option<String>)> {
        let answer = self.gmail.messages(Some(("q", query)), page, SEARCH_RESULTS).await?;
        let found = answer.messages;
        let mut missing = vec![];
        for m in &found {
            if !self.store.has(self.account, &m.id)? {
                missing.push(m.id.clone());
            }
        }
        self.fetch(&self.gmail, missing).await?;
        let mut threads: Vec<String> = vec![];
        for m in found {
            if !threads.contains(&m.thread_id) {
                threads.push(m.thread_id);
            }
        }
        Ok((self.store.thread_rows(self.account, &threads)?, answer.next_page_token))
    }

    pub async fn thread_details(&self, thread: &str) -> Result<Vec<crate::gmail::Message>> {
        self.gmail.thread_details(thread).await
    }

    pub async fn source(&self, message: &str) -> Result<Vec<u8>> {
        self.gmail.source(message).await
    }

    pub async fn attachment(&self, message: &str, attachment: &str) -> Result<Vec<u8>> {
        if attachment.is_empty() {
            let message = self.gmail.message(message).await?;
            return message.payload.as_ref().and_then(calendar_text).ok_or(Error::NotFound);
        }
        self.gmail.attachment(message, attachment).await
    }
}

fn now() -> i64 {
    crate::logins::now() as i64 * 1000
}

async fn fetch_one(gmail: &Gmail, id: &str) -> Result<Mail> {
    let mut message = gmail.message(id).await?;
    if let Some(payload) = &mut message.payload {
        for part in missing_texts(payload) {
            if let Some(attachment) = part.body.attachment_id.take() {
                part.body.data = Some(URL_SAFE.encode(gmail.attachment(id, &attachment).await?));
            }
        }
    }
    Ok(message.into())
}
