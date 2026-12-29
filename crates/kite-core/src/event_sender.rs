//! Carries your changes to events to Google Calendar, one account at a time.
//!
//! ```text
//!  waiting --(10 seconds to undo)--> tried --> Google has it --> done
//!                                      |--> no answer, busy, offline: ask what is there now, then go on from that
//!                                      |--> changed by someone else: the same thing? you choose. Something else? both are kept
//!                                      '--> refused: taken back here, and you are told why
//! ```
//! Safe to stop anywhere. A change is marked as tried before it is sent, so afterwards Kite looks before it repeats anything:
//! an event has its ID before Google sees it, and a change that is already there isn't made, or emailed, twice.

use crate::event_changes::{Edit, EventChange, Standing};
use crate::google_calendar::GoogleCalendar;
use crate::store::Store;
use crate::{Error, Result};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

pub enum Event {
    /// Google has something new, so sync should look now.
    Delivered,
    /// Needs telling, such as a change that Google refused.
    Problem(String),
    /// Somebody else changed the same thing, so you have to choose.
    Conflict,
    /// Said once, when changes have to wait.
    Waiting(String),
}

pub struct EventSender {
    store: Arc<Store>,
    account: i64,
    google: GoogleCalendar,
}

enum Outcome {
    /// With the event as it is there now, or `None` if it is gone.
    Done(Option<Value>),
    Gone,
    Conflict(Value),
}

/// Sleeping timers stop while the Mac sleeps, so the clock is checked this often.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Google understood and said no. Asking again won't help.
fn is_refusal(e: &Error) -> bool {
    matches!(e, Error::Api { status: 400..=499, .. } | Error::Unusable(_))
}

impl EventSender {
    pub fn new(store: Arc<Store>, account: i64, google: GoogleCalendar) -> Self {
        Self { store, account, google }
    }

    /// Runs until dropped, or until the login stops working. Whatever is left stays queued.
    pub async fn run(self, wake: Arc<Notify>, now: impl Fn() -> i64, report: impl Fn(Event)) {
        const FIRST_RETRY: Duration = Duration::from_secs(2);
        let mut retry = FIRST_RETRY;
        loop {
            let wait = match self.send(&now, &report).await {
                Ok(()) => {
                    retry = FIRST_RETRY;
                    match self.store.next_event_change_at(self.account) {
                        Ok(Some(at)) => Duration::from_millis((at - now()).max(0) as u64).min(LOOK_AGAIN),
                        _ => Duration::from_secs(3600),
                    }
                }
                Err(Error::LoginExpired(_) | Error::BlockedByAdmin | Error::Login(_) | Error::NotAllowed) => return,
                Err(e) => {
                    if retry == FIRST_RETRY {
                        report(Event::Waiting(e.to_string()));
                    }
                    let wait = retry;
                    retry = (retry * 2).min(Duration::from_secs(120));
                    wait
                }
            };
            let _ = tokio::time::timeout(wait, wake.notified()).await;
        }
    }

    /// Sends everything that is due. An error means "try again later", which is safe at any point.
    pub async fn send(&self, now: &impl Fn() -> i64, report: &impl Fn(Event)) -> Result<()> {
        while let Some(mut change) = self.store.next_event_change(self.account, now())? {
            // Undone just now.
            if !self.store.event_change_tried(&change)? {
                continue;
            }
            match self.deliver(&mut change).await {
                Ok(Outcome::Done(event)) => self.store.event_change_done(&change, event.as_ref())?,
                Ok(Outcome::Gone) => {
                    self.store.event_gone(&change)?;
                    report(Event::Problem("Somebody deleted an event you changed, so your change is gone too.".into()));
                }
                Ok(Outcome::Conflict(theirs)) => {
                    self.store.event_conflict(&change, &theirs)?;
                    report(Event::Conflict);
                }
                Err(e) if is_refusal(&e) => {
                    self.store.event_change_refused(&change, &e.to_string())?;
                    report(Event::Problem(format!("Google refused a change to an event, so it was undone here: {e}")));
                }
                Err(e) => return Err(e),
            }
            report(Event::Delivered);
        }
        Ok(())
    }

    async fn deliver(&self, change: &mut EventChange) -> Result<Outcome> {
        const NO_CALENDAR: Error = Error::Unusable("The calendar is gone.");
        let calendar = self.store.google_calendar(change.calendar)?.ok_or(NO_CALENDAR)?;
        match change.edit.clone() {
            Edit::Add { body } => match self.google.add(&calendar, &body, change.notify).await {
                Ok(event) => Ok(Outcome::Done(Some(event))),
                // It has this ID already, so an earlier try arrived.
                Err(Error::Api { status: 409, .. }) => Ok(Outcome::Done(self.look(&calendar, &change.event).await?)),
                // Nothing by that name can be missing but the calendar.
                Err(Error::NotFound) => Err(NO_CALENDAR),
                Err(e) => Err(e),
            },
            Edit::Move { to } => {
                let to = self.store.google_calendar(to)?.ok_or(NO_CALENDAR)?;
                if change.tried {
                    if let Some(event) = self.look(&to, &change.event).await? {
                        return Ok(Outcome::Done(Some(event)));
                    }
                }
                match self.google.move_to(&calendar, &change.event, &to, change.notify).await {
                    Ok(event) => Ok(Outcome::Done(Some(event))),
                    Err(Error::NotFound | Error::Forgotten) => Ok(match self.look(&to, &change.event).await? {
                        Some(event) => Outcome::Done(Some(event)),
                        None => Outcome::Gone,
                    }),
                    Err(e) => Err(e),
                }
            }
            Edit::Change(_) | Edit::Delete => self.update(&calendar, change).await,
        }
    }

    /// Changes or deletes an event, but only the version Kite has seen.
    async fn update(&self, calendar: &str, change: &mut EventChange) -> Result<Outcome> {
        // An earlier try may have arrived, so look first.
        let mut known = if change.tried { None } else { self.store.google_version(change.calendar, &change.event)?.filter(|g| g["etag"].is_string()) };
        for _ in 0..5 {
            let google = match known.take() {
                Some(google) => Some(google),
                None => self.look(calendar, &change.event).await?,
            };
            let Some(google) = google else {
                return Ok(if change.edit == Edit::Delete { Outcome::Done(None) } else { Outcome::Gone });
            };
            match change.standing(&google) {
                Standing::Done => return Ok(Outcome::Done(Some(google))),
                Standing::Conflict => return Ok(Outcome::Conflict(google)),
                Standing::Fine => {}
            }
            if change.etag.as_deref() != google["etag"].as_str() {
                self.store.event_change_rebased(change, &google)?;
            }
            let etag = google["etag"].as_str();
            let answer = match &change.edit {
                Edit::Change(edit) => self.google.change(calendar, &change.event, &edit.request(&google), etag, change.notify).await.map(Some),
                _ => self.google.delete(calendar, &change.event, etag, change.notify).await.map(|()| None),
            };
            match answer {
                Ok(event) => return Ok(Outcome::Done(event)),
                // Somebody was faster, or it went. Look again.
                Err(Error::Changed | Error::NotFound | Error::Forgotten) => {}
                Err(e) => return Err(e),
            }
        }
        // It keeps changing under Kite's hands. Later, then.
        Err(Error::Changed)
    }

    /// What Google has now. `None` if it is gone.
    async fn look(&self, calendar: &str, event: &str) -> Result<Option<Value>> {
        match self.google.event(calendar, event).await {
            Ok(event) if event["status"] == "cancelled" => Ok(None),
            Ok(event) => Ok(Some(event)),
            Err(Error::NotFound | Error::Forgotten) => Ok(None),
            Err(e) => Err(e),
        }
    }
}
