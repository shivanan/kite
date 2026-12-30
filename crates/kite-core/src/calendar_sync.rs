//! Keeps one account's calendars on this computer matching Google.
//!
//! ```text
//!  list the calendars --> for each:  first time:  read everything --> save where Google had got to
//!                                    after that:  read what changed since then --> save the new place
//!                                    Google forgot the place (410):  read everything, then drop what wasn't in it
//! ```
//! Only reads from Google. Safe to stop at any point: the place is saved last, so anything unfinished is read again.

use crate::agenda::Place;
use crate::google_calendar::GoogleCalendar;
use crate::store::Store;
use crate::sync::{Control, Status};
use crate::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub enum Event {
    Status(Status),
    Changed,
}

/// What one look at Google came to.
#[derive(Debug, Default, PartialEq)]
pub struct Round {
    pub changed: bool,
    /// What to tell you about, by calendar. The other calendars are fine.
    pub problems: Vec<(i64, String, String)>,
    /// How many calendars had to be read from the beginning, because Google forgot where Kite was.
    pub forgotten: usize,
}

pub struct CalendarSyncer {
    store: Arc<Store>,
    account: i64,
    google: GoogleCalendar,
}

fn poll_every(control: &Control) -> Duration {
    Duration::from_secs(if control.in_use.load(Ordering::Relaxed) { 60 } else { 300 })
}

/// Whether this is about one calendar, so that the others can still be read.
fn just_this_one(e: &Error) -> bool {
    matches!(e, Error::NotFound | Error::Api { .. } | Error::BadResponse(_))
}

impl CalendarSyncer {
    pub fn new(store: Arc<Store>, account: i64, google: GoogleCalendar) -> Self {
        Self { store, account, google: google.in_background() }
    }

    /// Runs until dropped, or until the login stops working.
    pub async fn run(self, control: Arc<Control>, report: impl Fn(Event)) {
        const FIRST_RETRY: Duration = Duration::from_secs(5);
        let mut retry = FIRST_RETRY;
        let mut noted: HashMap<(i64, String), String> = HashMap::new();
        report(Event::Status(Status::Syncing));
        loop {
            match self.round(|| report(Event::Changed)).await {
                Ok(round) => {
                    retry = FIRST_RETRY;
                    // Once each, not every minute.
                    noted.retain(|(calendar, what), _| round.problems.iter().any(|(c, w, _)| c == calendar && w == what));
                    let failed = round.problems.len() as i64;
                    for (calendar, what, why) in round.problems {
                        if noted.insert((calendar, what.clone()), why.clone()).as_ref() != Some(&why) {
                            let _ = self.store.log(Some(self.account), "kite", &what, Some(&why));
                        }
                    }
                    report(Event::Status(Status::UpToDate { failed }));
                    control.pause(poll_every(&control)).await;
                }
                Err(e @ (Error::LoginExpired(_) | Error::BlockedByAdmin | Error::Login(_) | Error::NotAllowed)) => {
                    report(Event::Status(Status::Stopped { reason: e.to_string() }));
                    return;
                }
                Err(e) => {
                    report(Event::Status(Status::Retrying { reason: e.to_string() }));
                    control.pause(retry).await;
                    retry = (retry * 2).min(Duration::from_secs(300));
                }
            }
        }
    }

    /// Reads whatever changed. `changed` is called as soon as there is something new to show.
    pub async fn round(&self, changed: impl Fn()) -> Result<Round> {
        let mut round = Round::default();
        if self.store.set_calendars(self.account, &self.google.calendars().await?)? {
            round.changed = true;
            changed();
        }
        self.read_known(&mut round, changed).await?;
        Ok(round)
    }

    /// Reads whatever changed on the calendars Kite already knows, without asking Google which there are.
    pub async fn read_known(&self, round: &mut Round, changed: impl Fn()) -> Result<()> {
        let places = self.store.calendar_places(self.account)?;
        let (all, mut failed, mut last) = (places.len(), 0, None);
        for place in places {
            let read = match self.read(&place, place.since.as_deref()).await {
                Err(Error::Forgotten) => {
                    round.forgotten += 1;
                    self.read(&place, None).await
                }
                read => read,
            };
            match read {
                Ok((new, unread)) => {
                    if new {
                        round.changed = true;
                        changed();
                    }
                    if unread > 0 {
                        let why = format!("Kite can't read {unread} of its events. They are still in Google Calendar.");
                        round.problems.push((place.id, format!("Read the calendar \"{}\"", place.name), why));
                    }
                }
                Err(e) if just_this_one(&e) => {
                    failed += 1;
                    round.problems.push((place.id, format!("Could not read the calendar \"{}\"", place.name), e.to_string()));
                    last = Some(e);
                }
                Err(e) => return Err(e),
            }
        }
        match last {
            // It isn't about one of them after all.
            Some(e) if failed == all => Err(e),
            _ => Ok(()),
        }
    }

    /// Returns whether anything was new, and how many events Kite couldn't read.
    async fn read(&self, place: &Place, since: Option<&str>) -> Result<(bool, usize)> {
        let (mut page, mut new, mut unread) = (None::<String>, false, 0);
        let mut seen = HashSet::new();
        loop {
            let found = self.google.events(&place.google_id, since, page.as_deref()).await?;
            if since.is_none() {
                seen.extend(found.items.iter().filter_map(|e| e["id"].as_str()).map(String::from));
            }
            new |= !found.items.is_empty();
            unread += self.store.save_events(place.id, &found.items)?;
            page = found.next_page_token;
            if page.is_none() {
                let next = found.next_sync_token.ok_or_else(|| Error::BadResponse("the list of events has no end".into()))?;
                // What the full list leaves out was deleted while Kite wasn't told.
                new |= self.store.finish_calendar(place.id, &next, since.is_none().then_some(&seen))?;
                return Ok((new, unread));
            }
        }
    }
}
