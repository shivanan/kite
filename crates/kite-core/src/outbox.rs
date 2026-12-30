//! Carries your actions and emails to Gmail, one account at a time.

use crate::compose::{self, LocalDraft, Source, State};
use crate::dates::when;
use crate::gmail::Gmail;
use crate::mail::Headers;
use crate::send::{self, Recovery};
use crate::store::Store;
use crate::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

pub enum Event {
    /// Something changed in Gmail that sync should pick up now.
    Delivered,
    /// With a note if it went out later than you asked.
    Sent(Option<String>),
    /// Needs telling: a refused action, or an email that wasn't sent.
    Problem(String),
    /// Waiting to try again.
    Waiting(String),
}

pub struct Outbox {
    store: Arc<Store>,
    account: i64,
    gmail: Gmail,
    /// Between looks for an email that may have been sent.
    recheck: Duration,
}

/// A scheduled email this much behind its time gets a note, in milliseconds.
const LATE: i64 = 5 * 60_000;
/// Sleeping timers stop while the Mac sleeps, so the clock is checked this often.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Gmail understood the request and said no. Asking again won't help.
fn is_refusal(e: &Error) -> bool {
    matches!(e, Error::Api { status: 400..=499, .. } | Error::NotFound)
}

fn is_final(e: &Error) -> bool {
    is_refusal(e) || matches!(e, Error::Io(_) | Error::BadResponse(_))
}

fn name_of(draft: &LocalDraft) -> &str {
    if draft.content.subject.is_empty() { "(no subject)" } else { &draft.content.subject }
}

impl Outbox {
    pub fn new(store: Arc<Store>, account: i64, gmail: Gmail) -> Self {
        Self { store, account, gmail, recheck: Duration::from_secs(2) }
    }

    pub fn recheck_every(self, recheck: Duration) -> Self {
        Self { recheck, ..self }
    }

    /// Runs until dropped, or until the login stops working. Whatever is left stays queued.
    pub async fn run(self, wake: Arc<Notify>, now: impl Fn() -> i64, report: impl Fn(Event)) {
        const FIRST_RETRY: Duration = Duration::from_secs(2);
        let mut retry = FIRST_RETRY;
        loop {
            // Emails must not wait behind a stuck label change, or the other way round.
            let changes = self.send_changes(&report).await;
            let emails = self.send_due(now(), &report).await;
            let drafts = self.tend_scheduled(&report).await;
            let wait = match changes.and(emails).and(drafts) {
                Ok(()) => {
                    retry = FIRST_RETRY;
                    match self.store.next_send_at(self.account) {
                        Ok(Some(at)) => Duration::from_millis((at - now()).max(0) as u64).min(LOOK_AGAIN),
                        _ => Duration::from_secs(3600),
                    }
                }
                Err(Error::LoginExpired(_) | Error::BlockedByAdmin | Error::Login(_)) => return,
                Err(e) => {
                    report(Event::Waiting(e.to_string()));
                    let wait = retry;
                    retry = (retry * 2).min(Duration::from_secs(120));
                    wait
                }
            };
            let _ = tokio::time::timeout(wait, wake.notified()).await;
        }
    }

    pub async fn send_changes(&self, report: &impl Fn(Event)) -> Result<()> {
        while let Some(waiting) = self.store.next_change(self.account)? {
            let edit = &waiting.edit;
            let made = match self.make_labels(&edit.add).await {
                // The change now has the real ID.
                Ok(true) => continue,
                other => other,
            };
            let now = crate::logins::now() as i64 * 1000;
            let add = self.store.without_old_marks(self.account, &edit.add, now)?;
            let remove = self.store.without_old_marks(self.account, &edit.remove, now)?;
            let done = match made {
                Err(e) => Err(e),
                Ok(_) if add.is_empty() && remove.is_empty() => Ok(()),
                Ok(_) => self.gmail.modify(&edit.ids, &add, &remove).await,
            };
            match done {
                Ok(()) => self.store.change_done(&waiting)?,
                // The message is gone, so there is nothing left to label.
                Err(Error::NotFound) if edit.ids.len() == 1 => self.store.change_done(&waiting)?,
                Err(e) if is_refusal(&e) => {
                    self.store.change_refused(&waiting, &e.to_string())?;
                    report(Event::Problem(format!("Gmail refused a change, so it was undone here: {e}")));
                }
                Err(e) => return Err(e),
            }
            report(Event::Delivered);
        }
        Ok(())
    }

    /// Makes labels that were used before Gmail had them. Returns whether there were any.
    async fn make_labels(&self, labels: &[String]) -> Result<bool> {
        let mut any = false;
        for name in labels.iter().filter_map(|l| crate::marks::unmade(l)) {
            // Another Mac may have made it, perhaps just now.
            let find = || async { Ok::<_, Error>(self.gmail.labels().await?.into_iter().find(|l| l.name.eq_ignore_ascii_case(name))) };
            let label = match find().await? {
                Some(label) => label,
                None => match self.gmail.create_hidden_label(name).await {
                    Err(e) if is_refusal(&e) => find().await?.ok_or(e)?,
                    made => made?,
                },
            };
            self.store.add_label(self.account, &label)?;
            any = true;
        }
        Ok(any)
    }

    pub async fn send_due(&self, now: i64, report: &impl Fn(Event)) -> Result<()> {
        while let Some(draft) = self.store.claim_due(self.account, now)? {
            self.deliver(&draft, now, report).await?;
        }
        Ok(())
    }

    /// Puts scheduled emails in Gmail's drafts, and removes the copies of those you took back.
    pub async fn tend_scheduled(&self, report: &impl Fn(Event)) -> Result<()> {
        while let Some(draft) = self.store.next_to_upload(self.account)? {
            match self.prepare(&draft).await {
                Ok(pending) => {
                    self.store.set_pending(&draft, &pending)?;
                }
                // Better to hear it now than when it should have gone out.
                Err(e) if is_final(&e) => self.stop(&draft, State::Failed, format!("Not scheduled. {e}"), report)?,
                Err(e) => return Err(e),
            }
        }
        for (draft_id, message_id) in self.store.leftovers(self.account)? {
            match self.gmail.draft(&draft_id).await {
                Ok(d) if d.message.id == message_id => match self.gmail.delete_draft(&draft_id).await {
                    Ok(()) | Err(Error::NotFound) => {}
                    Err(e) => return Err(e),
                },
                // Edited in Gmail since, so it is yours to keep, or already gone.
                Ok(_) | Err(Error::NotFound) => {}
                Err(e) => return Err(e),
            }
            self.store.forget_leftover(self.account, &draft_id)?;
        }
        Ok(())
    }

    fn stop(&self, draft: &LocalDraft, state: State, note: String, report: &impl Fn(Event)) -> Result<()> {
        self.store.stop_draft(draft.id, state, &note)?;
        report(Event::Problem(format!("\"{}\" needs attention in Drafts: {note}", name_of(draft))));
        Ok(())
    }

    /// Sends one email. An error means "try again later", which is safe at any point:
    /// the Gmail draft's ID is saved before sending, so a repeat checks what happened first.
    async fn deliver(&self, draft: &LocalDraft, now: i64, report: &impl Fn(Event)) -> Result<()> {
        let stop = |state, note| self.stop(draft, state, note, report);
        let pending = match &draft.pending {
            None => match self.prepare(draft).await {
                Ok(pending) => {
                    self.store.set_pending(draft, &pending)?;
                    pending
                }
                Err(e) if is_final(&e) => return stop(State::Failed, format!("Not sent. {e}")),
                Err(e) => return Err(e),
            },
            Some(pending) => match self.what_happened(pending).await? {
                Recovery::Retry => pending.clone(),
                Recovery::Sent { .. } => return self.finish(draft, pending, now, report),
                Recovery::EditedElsewhere => {
                    return stop(State::Unconfirmed, "Not sent. Its copy in Gmail's drafts was edited on another device, so check that one first.".into())
                }
                // Never tried yet, so only you can have deleted it.
                Recovery::Unconfirmed if draft.state == State::Scheduled => {
                    return stop(State::Failed, "Not sent. Its copy in Gmail's drafts was deleted.".into())
                }
                Recovery::Unconfirmed => {
                    return stop(State::Unconfirmed, "Kite can't tell whether this was sent. Check Sent before sending it again.".into())
                }
            },
        };
        match self.gmail.send_draft(&pending.draft_id).await {
            Ok(_) => self.finish(draft, &pending, now, report),
            // Gone since it was created. The next try looks for the sent copy.
            Err(e @ Error::NotFound) => Err(e),
            Err(e) if is_refusal(&e) => {
                // The words stay here; a leftover copy in Gmail would only confuse.
                let _ = self.gmail.delete_draft(&pending.draft_id).await;
                stop(State::Failed, format!("Not sent. {e}"))
            }
            Err(e) => Err(e),
        }
    }

    /// Gmail can take a moment to list a sent email, so "neither found" is checked a few times.
    async fn what_happened(&self, pending: &send::PendingSend) -> Result<Recovery> {
        for _ in 0..3 {
            let answer = send::recover(&self.gmail, pending).await?;
            if answer != Recovery::Unconfirmed {
                return Ok(answer);
            }
            tokio::time::sleep(self.recheck).await;
        }
        Ok(Recovery::Unconfirmed)
    }

    fn finish(&self, draft: &LocalDraft, pending: &send::PendingSend, now: i64, report: &impl Fn(Event)) -> Result<()> {
        self.store.draft_sent(draft, &pending.thread_id, now)?;
        let late = draft.state == State::Scheduled && draft.send_at.is_some_and(|at| now - at > LATE);
        let note = late.then(|| format!("\"{}\" was due {} and has only just been sent.", name_of(draft), when(draft.send_at.unwrap_or(now))));
        report(Event::Sent(note));
        report(Event::Delivered);
        Ok(())
    }

    async fn prepare(&self, draft: &LocalDraft) -> Result<send::PendingSend> {
        let content = &draft.content;
        let send_id = draft.send_id.clone().unwrap_or_else(send::new_send_id);
        let original = match content.answers {
            Some(id) => self.original_headers(id).await?,
            None => None,
        };
        let mut files = vec![];
        for file in &content.files {
            files.push(match &file.source {
                Source::Copy { path } => std::fs::read(path)?,
                Source::Gmail { message, attachment } => self.gmail.attachment(message, attachment).await?,
            });
        }
        let senders = self.store.aliases(self.account)?;
        let name = senders.iter().find(|s| s.email.eq_ignore_ascii_case(&content.from)).map(|s| s.name.as_str()).unwrap_or_default();
        let email = compose::build(content, name, &send_id, original.as_ref(), files)?;
        send::prepare(&self.gmail, &email, &send_id, content.thread.as_deref()).await
    }

    async fn original_headers(&self, id: i64) -> Result<Option<Headers>> {
        if let Some(headers) = self.store.headers(id)? {
            return Ok(Some(headers));
        }
        let Some(gmail_id) = self.store.gmail_id(id)? else { return Ok(None) };
        match self.gmail.message_headers(&gmail_id).await {
            Ok(message) => {
                let headers = Headers::from(&message);
                self.store.set_headers(id, &headers)?;
                Ok(Some(headers))
            }
            // Deleted meanwhile: Gmail still files the reply by its conversation.
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
