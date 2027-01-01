//! Changes you make to events. Each shows here at once and waits in a queue for Google.
//!
//! What Google last said about an event is kept beside what you see, so what you see can always be worked out again:
//!
//!   Google's version  --your waiting changes, in order-->  what is shown
//!
//! Undoing a change, or Google refusing it, takes it out of the queue and works it out without it.
//! A change remembers the event as you saw it, to tell whether somebody else changed the same things meanwhile.

use crate::agenda::{after, day_of, instance, key, write_event, zone_named, Body, Span, When};
use crate::calendar::{self, Moment};
use crate::log::note;
use crate::repeats::Rule;
use crate::store::Store;
use crate::{Error, Result};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

pub(crate) const SCHEMA: &str = "
CREATE TABLE event_changes(id INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL, calendar_id INTEGER NOT NULL, event TEXT NOT NULL,
  -- Changes made together have the same number.
  op INTEGER NOT NULL,
  edit TEXT NOT NULL,
  -- The event as you saw it, and Google's name for that version of it.
  seen TEXT NOT NULL, etag TEXT,
  -- Whether Google emails the guests.
  notify INTEGER NOT NULL,
  -- Not sent before this time, in milliseconds, so that it can be undone.
  due INTEGER NOT NULL,
  -- Google may have it already.
  tried INTEGER NOT NULL DEFAULT 0,
  -- Somebody else changed the same thing: their version, until you choose.
  theirs TEXT);
CREATE INDEX event_changes_by_event ON event_changes(event);
-- Google's version, while yours is different. Empty if Google doesn't have the event.
ALTER TABLE events ADD COLUMN google TEXT;
PRAGMA user_version = 9;
";

/// The note on an event that says Kite blocked the time. Google keeps it, so your other Macs know too.
pub(crate) const BLOCK: &str = "kiteBlock";

/// How long a change can be taken back before it goes to Google.
pub const UNDO: i64 = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Edit {
    Add { body: Value },
    Change(Change),
    Delete,
    /// To another calendar of the same account.
    Move { to: i64 },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    /// The new values, or null for none.
    pub set: Map<String, Value>,
    /// Guests are never replaced as a whole, because others may have answered meanwhile.
    pub invite: Vec<Value>,
    pub uninvite: Vec<String>,
    /// Your own answer, in Google's words.
    pub answer: Option<String>,
    /// The series now ends before this date, and its changed dates from there on go too.
    pub cut: Option<i64>,
    /// The new series that goes on from there. It has to go if the cut can't be made.
    pub twin: Option<String>,
}

/// One request to Google.
#[derive(Clone, Debug)]
pub struct EventChange {
    pub id: i64,
    pub account: i64,
    pub calendar: i64,
    pub event: String,
    pub op: i64,
    pub edit: Edit,
    pub seen: Value,
    pub etag: Option<String>,
    pub notify: bool,
    pub tried: bool,
}

/// Which dates of a repeating event you mean.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Which {
    One,
    Following,
    All,
}

/// What to change. Whatever is missing stays as it is.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fields {
    pub calendar: Option<i64>,
    pub title: Option<String>,
    /// `2026-12-29T10:00` on your own clock, or `2026-12-29` for whole days. The end is the first moment, or day, after it.
    pub start: Option<String>,
    pub end: Option<String>,
    /// Such as `FREQ=WEEKLY;UNTIL=20270301`. Empty for once only.
    pub rule: Option<String>,
    pub place: Option<String>,
    pub notes: Option<String>,
    /// Everyone but you, such as `Ann Lee <ann@x.test>`.
    pub guests: Option<Vec<String>>,
    /// Whether it has a Google Meet link. Google makes the link once the event gets there.
    pub meet: Option<bool>,
}

/// An event as you can edit it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Form {
    pub calendar: i64,
    pub title: String,
    pub start: String,
    pub end: String,
    pub rule: String,
    /// The same in words.
    pub repeating: String,
    pub place: String,
    pub notes: String,
    pub guests: Vec<String>,
    /// Whether it has a Google Meet link. `None` if it has a video call of another service, which Kite leaves alone.
    pub meet: Option<bool>,
    /// It has other dates, so ask which ones a change is for.
    pub repeats: bool,
    /// This is its first date, so "this and following" would be all of them.
    pub first: bool,
    /// Who it belongs to, if only they can change it.
    pub owner: Option<String>,
}

/// An event that you and somebody else changed.
#[derive(Clone, Debug, Serialize)]
pub struct Conflict {
    pub id: i64,
    pub account: i64,
    pub title: String,
    /// You deleted it, rather than changed it.
    pub deleted: bool,
    /// What it is about, what you made it, and what they made it.
    pub fields: Vec<(&'static str, String, String)>,
}

#[derive(Debug, PartialEq)]
pub enum Undone {
    /// Google never heard of it, or is being told to put it back.
    Yes,
    TooLate(&'static str),
}

/// What changing or deleting an event is about. Everything else may differ without anyone minding.
const MATTERS: [(&str, &str); 6] = [("summary", "Title"), ("start", "Start"), ("end", "End"), ("recurrence", "Repeats"), ("location", "Place"), ("description", "Notes")];

fn same(field: &str, a: &Value, b: &Value, zone: &TimeZone) -> bool {
    let time = |v: &Value| serde_json::from_value::<When>(v.clone()).ok()?.moment(zone).map(|at| key(&at));
    let lines = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<BTreeSet<_>>();
    match field {
        "start" | "end" => time(a) == time(b),
        "recurrence" => lines(a) == lines(b),
        // Google fills in the rest of it, so only having one counts.
        "conferenceData" => a.is_null() == b.is_null(),
        _ => a.as_str().unwrap_or_default().trim() == b.as_str().unwrap_or_default().trim(),
    }
}

fn email(guest: &Value) -> String {
    guest["email"].as_str().unwrap_or_default().to_lowercase()
}

fn guests(event: &Value) -> Vec<Value> {
    event["attendees"].as_array().cloned().unwrap_or_default()
}

fn is_me(guest: &Value) -> bool {
    guest["self"] == true
}

impl Change {
    fn touches_guests(&self) -> bool {
        !self.invite.is_empty() || !self.uninvite.is_empty() || self.answer.is_some()
    }

    fn with_guests(&self, event: &Value) -> Vec<Value> {
        let mut all = guests(event);
        all.retain(|g| !self.uninvite.contains(&email(g)));
        for guest in &self.invite {
            if !all.iter().any(|g| email(g) == email(guest)) {
                all.push(guest.clone());
            }
        }
        if let Some(answer) = &self.answer {
            all.iter_mut().filter(|g| is_me(g)).for_each(|g| g["responseStatus"] = answer.as_str().into());
        }
        all
    }

    fn apply(&self, event: &Value) -> Value {
        let mut event = event.clone();
        for (field, value) in &self.set {
            event[field] = value.clone();
        }
        // The link goes with its call. Google keeps it in two places.
        if self.set.get("conferenceData").is_some_and(Value::is_null) {
            event["hangoutLink"] = Value::Null;
        }
        if self.touches_guests() {
            event["attendees"] = self.with_guests(&event).into();
        }
        event
    }

    /// What Google is asked, for an event that is now as in `event`.
    pub fn request(&self, event: &Value) -> Value {
        let mut ask = self.set.clone();
        for field in ["start", "end"] {
            // Google merges times, so the parts that no longer count have to be emptied.
            if let Some(Value::Object(time)) = ask.get_mut(field) {
                for part in ["date", "dateTime", "timeZone"] {
                    time.entry(part).or_insert(Value::Null);
                }
            }
        }
        if self.touches_guests() {
            let mut all = self.with_guests(event);
            // Google hides some guests, so only your own answer may be sent. Anything else would remove them.
            if event["attendeesOmitted"] == true {
                all.retain(is_me);
                ask.insert("attendeesOmitted".into(), true.into());
            }
            ask.insert("attendees".into(), all.into());
        }
        Value::Object(ask)
    }

    /// Whether the event already is what this would make it.
    fn is_in(&self, event: &Value, zone: &TimeZone) -> bool {
        let all = guests(event);
        self.set.iter().all(|(field, value)| same(field, value, &event[field], zone))
            && self.invite.iter().all(|g| all.iter().any(|a| email(a) == email(g)))
            && !all.iter().any(|a| self.uninvite.contains(&email(a)))
            && self.answer.as_ref().is_none_or(|answer| all.iter().filter(|g| is_me(g)).all(|g| g["responseStatus"] == answer.as_str()))
    }

    /// What puts an event back as it was in `seen`.
    fn reversed(&self, seen: &Value) -> Self {
        let before = guests(seen);
        Self {
            set: self.set.keys().map(|field| (field.clone(), seen[field].clone())).collect(),
            invite: before.iter().filter(|g| self.uninvite.contains(&email(g))).cloned().collect(),
            uninvite: self.invite.iter().map(email).filter(|e| !before.iter().any(|g| email(g) == *e)).collect(),
            answer: self.answer.as_ref().and_then(|_| before.iter().find(|g| is_me(g))?["responseStatus"].as_str().map(String::from)),
            ..Self::default()
        }
    }
}

/// What Google's version of an event means for a change that was based on another one.
#[derive(Debug, PartialEq)]
pub enum Standing {
    /// It is already so. A try whose answer got lost ends up here.
    Done,
    /// Nobody touched the same things.
    Fine,
    Conflict,
}

impl EventChange {
    /// The calendar the event is in once this is done.
    fn ends_in(&self) -> i64 {
        if let Edit::Move { to } = self.edit { to } else { self.calendar }
    }

    pub fn standing(&self, google: &Value) -> Standing {
        let zone = TimeZone::system();
        let untouched = |field: &str| same(field, &self.seen[field], &google[field], &zone);
        let fine = match &self.edit {
            Edit::Change(change) if change.is_in(google, &zone) => return Standing::Done,
            Edit::Change(change) => change.set.keys().all(|field| untouched(field)),
            Edit::Delete => MATTERS.iter().all(|(field, _)| untouched(field)),
            _ => true,
        };
        if fine { Standing::Fine } else { Standing::Conflict }
    }
}

/// Google wants the letters a to v and digits.
fn new_id() -> String {
    rand::random::<[u8; 26]>().iter().map(|b| char::from(b"0123456789abcdefghijklmnopqrstuv"[usize::from(b & 31)])).collect()
}

/// What is left of an event that is gone.
fn cancelled(event: &Value) -> Value {
    let mut left = json!({"id": event["id"], "status": "cancelled"});
    for field in ["recurringEventId", "originalStartTime"] {
        if !event[field].is_null() {
            left[field] = event[field].clone();
        }
    }
    left
}

// The queue

const COLUMNS: &str = "id, account_id, calendar_id, event, op, edit, seen, etag, notify, tried";

fn read_change(r: &rusqlite::Row) -> rusqlite::Result<EventChange> {
    let json = |at: usize| r.get::<_, String>(at);
    let bad = |e: serde_json::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
    Ok(EventChange {
        id: r.get(0)?, account: r.get(1)?, calendar: r.get(2)?, event: r.get(3)?, op: r.get(4)?,
        edit: serde_json::from_str(&json(5)?).map_err(bad)?,
        seen: serde_json::from_str(&json(6)?).map_err(bad)?,
        etag: r.get(7)?, notify: r.get(8)?, tried: r.get(9)?,
    })
}

struct New<'a> {
    account: i64,
    calendar: i64,
    event: &'a str,
    edit: Edit,
    seen: &'a Value,
}

fn queue(tx: &Transaction, op: Option<i64>, new: New, notify: bool, due: i64) -> Result<EventChange> {
    let edit = serde_json::to_string(&new.edit).map_err(|e| Error::BadResponse(e.to_string()))?;
    let etag = new.seen["etag"].as_str();
    tx.execute("INSERT INTO event_changes(account_id, calendar_id, event, op, edit, seen, etag, notify, due) VALUES(?,?,?,?,?,?,?,?,?)",
        params![new.account, new.calendar, new.event, op.unwrap_or(0), edit, new.seen.to_string(), etag, notify, due])?;
    let id = tx.last_insert_rowid();
    // The first one gives its number to all.
    let op = op.unwrap_or(id);
    tx.execute("UPDATE event_changes SET op=? WHERE id=?", [op, id])?;
    if let Edit::Move { to } = new.edit {
        relocate(tx, new.event, new.calendar, to)?;
    }
    rebuild(tx, new.calendar, new.event)?;
    Ok(EventChange { id, account: new.account, calendar: new.calendar, event: new.event.into(), op, edit: new.edit, seen: new.seen.clone(), etag: etag.map(String::from), notify, tried: false })
}

/// Takes an event and its changed dates to another calendar.
fn relocate(tx: &Transaction, event: &str, from: i64, to: i64) -> Result<()> {
    tx.execute("DELETE FROM events WHERE calendar_id=?1 AND (google_id=?2 OR series=?2)", params![to, event])?;
    tx.execute("UPDATE events SET calendar_id=?1 WHERE calendar_id=?2 AND (google_id=?3 OR series=?3)", params![to, from, event])?;
    Ok(())
}

/// Whether something about this event, or the series it is from, hasn't reached Google.
pub(crate) fn is_waiting(tx: &Transaction, calendar: i64, event: &str, series: Option<&str>) -> Result<bool> {
    Ok(tx.prepare_cached("SELECT 1 FROM event_changes WHERE calendar_id=?1 AND event IN (?2, ?3)")?.exists(params![calendar, event, series.unwrap_or(event)])?)
}

/// Whether it is on its way to, or from, another calendar. What Google says about it there comes too early or too late.
pub(crate) fn is_moving(tx: &Transaction, calendar: i64, event: &str) -> Result<bool> {
    Ok(tx.prepare_cached("SELECT 1 FROM event_changes WHERE event=?2 AND json_extract(edit, '$.kind')='move' AND (calendar_id=?1 OR json_extract(edit, '$.to')=?1)")?.exists(params![calendar, event])?)
}

/// Notes what Google says about an event that you have changed. `None` if it is gone there.
pub(crate) fn set_google(tx: &Transaction, calendar: i64, event: &str, google: Option<&Value>) -> Result<()> {
    let text = google.map(Value::to_string).unwrap_or_default();
    let known = tx.prepare_cached("UPDATE events SET google=? WHERE calendar_id=? AND google_id=?")?.execute(params![text, calendar, event])?;
    if let (0, Some(google)) = (known, google) {
        write_event(tx, calendar, google, Some(&text))?;
    }
    rebuild(tx, calendar, event)
}

/// Works out what an event looks like with everything you did to it that Google hasn't confirmed.
fn rebuild(tx: &Transaction, calendar: i64, event: &str) -> Result<()> {
    rebuild_one(tx, calendar, event)?;
    let dates: Vec<String> = tx.prepare_cached("SELECT google_id FROM events WHERE calendar_id=? AND series=?")?
        .query_map(params![calendar, event], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    dates.iter().try_for_each(|date| rebuild_one(tx, calendar, date))
}

fn changes_to(tx: &Transaction, calendar: i64, event: &str) -> Result<Vec<EventChange>> {
    // Once you have to choose, theirs is shown until you do.
    let mut query = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM event_changes WHERE calendar_id=?1 AND event=?2
        AND id<(SELECT coalesce(min(id), 1<<62) FROM event_changes WHERE calendar_id=?1 AND event=?2 AND theirs IS NOT NULL) ORDER BY id"))?;
    let rows = query.query_map(params![calendar, event], read_change)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn rebuild_one(tx: &Transaction, calendar: i64, event: &str) -> Result<()> {
    type Known = (String, Option<String>, Option<String>, Option<String>);
    let known: Option<Known> = tx.prepare_cached("SELECT body, google, series, original FROM events WHERE calendar_id=? AND google_id=?")?
        .query_row(params![calendar, event], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
    let (body, google, series, original) = known.unwrap_or_default();
    let google: Option<Value> = serde_json::from_str(google.as_ref().unwrap_or(&body)).ok();
    let mut now = google.clone();
    let mut changed = false;
    for change in changes_to(tx, calendar, event)? {
        now = match &change.edit {
            Edit::Add { body } => Some(body.clone()),
            Edit::Change(edit) => Some(edit.apply(now.as_ref().unwrap_or(&change.seen))),
            Edit::Delete => Some(cancelled(&change.seen)),
            // It lives in the other calendar already.
            Edit::Move { .. } => return Ok(()),
        };
        changed = true;
    }
    if let (Some(series), Some(event)) = (series, &now) {
        let original = original_place(original).unwrap_or(i64::MIN);
        let gone = changes_to(tx, calendar, &series)?.iter().any(|c| match &c.edit {
            Edit::Delete => true,
            Edit::Change(c) => c.cut.is_some_and(|cut| original >= cut),
            _ => false,
        });
        if gone {
            now = Some(cancelled(event));
            changed = true;
        }
    }
    match now {
        Some(now) => {
            let google = google.map(|g| g.to_string()).unwrap_or_default();
            write_event(tx, calendar, &now, changed.then_some(&google))?;
        }
        None => {
            tx.prepare_cached("DELETE FROM events WHERE calendar_id=? AND google_id=?")?.execute(params![calendar, event])?;
        }
    }
    Ok(())
}

fn midnight(day: Date) -> i64 {
    day.to_zoned_datetime(TimeZone::UTC).map_or(0, |z| z.timestamp().as_millisecond())
}

fn original_place(stored: Option<String>) -> Option<i64> {
    let at = stored?;
    at.parse().ok().or_else(|| Some(midnight(at.parse().ok()?)))
}

/// A date of a series as a number that can be compared.
fn place(at: &Moment) -> i64 {
    match at {
        Moment::Day(day) => midnight(*day),
        Moment::At(at, _) => at.timestamp().as_millisecond(),
    }
}

fn forget(tx: &Transaction, change: &EventChange) -> Result<()> {
    tx.execute("DELETE FROM event_changes WHERE id=?", [change.id])?;
    if let Edit::Move { to } = change.edit {
        relocate(tx, &change.event, to, change.calendar)?;
    }
    rebuild(tx, change.calendar, &change.event)
}

/// Google drops the changed dates of a series that now ends before them, so they go here as well.
fn drop_dates_from(tx: &Transaction, calendar: i64, series: &str, cut: i64) -> Result<()> {
    let dates: Vec<(i64, Option<String>)> = tx.prepare_cached("SELECT id, original FROM events WHERE calendar_id=? AND series=?")?
        .query_map(params![calendar, series], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (row, original) in dates {
        if original_place(original).is_some_and(|at| at >= cut) {
            tx.execute("DELETE FROM events WHERE id=?", [row])?;
        }
    }
    Ok(())
}

/// Deletes the second half of a split whose first half couldn't be shortened. Otherwise those dates would be there twice.
fn drop_twin(tx: &Transaction, change: &EventChange) -> Result<()> {
    let Edit::Change(Change { twin: Some(twin), .. }) = &change.edit else { return Ok(()) };
    let body: Option<String> = tx.query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![change.calendar, twin], |r| r.get(0)).optional()?;
    let Some(seen) = body.and_then(|b| serde_json::from_str::<Value>(&b).ok()) else { return Ok(()) };
    // Whoever was told about it is told that it's off.
    queue(tx, None, New { account: change.account, calendar: change.calendar, event: twin, edit: Edit::Delete, seen: &seen }, change.notify, 0)?;
    Ok(())
}

impl Store {
    /// The next request that may go to Google. One event's changes go in order, and a date waits for its series.
    pub fn next_event_change(&self, account: i64, now: i64) -> Result<Option<EventChange>> {
        let db = self.read();
        let columns = COLUMNS.split(", ").map(|c| format!("c.{c}")).collect::<Vec<_>>().join(", ");
        let mut query = db.prepare_cached(&format!("SELECT {columns} FROM event_changes c WHERE c.account_id=? AND c.due<=? AND c.theirs IS NULL
            AND NOT EXISTS(SELECT 1 FROM event_changes e WHERE e.account_id=c.account_id AND e.id<c.id
                AND (e.event=c.event OR e.op=c.op OR substr(c.event, 1, length(e.event)+1)=e.event||'_'))
            ORDER BY c.id LIMIT 1"))?;
        Ok(query.query_row(params![account, now], read_change).optional()?)
    }

    /// When the next one may go.
    pub fn next_event_change_at(&self, account: i64) -> Result<Option<i64>> {
        Ok(self.read().query_row("SELECT min(due) FROM event_changes WHERE account_id=? AND theirs IS NULL", [account], |r| r.get(0))?)
    }

    /// How many haven't reached Google. `None` for every account.
    pub fn event_changes_waiting(&self, account: Option<i64>) -> Result<i64> {
        Ok(self.read().query_row("SELECT count(DISTINCT op) FROM event_changes WHERE account_id=coalesce(?, account_id) AND theirs IS NULL", [account], |r| r.get(0))?)
    }

    /// Ends every undo window, because Kite is about to quit.
    pub fn send_events_now(&self) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE event_changes SET due=0", []).map(|_| ())?))
    }

    /// From here on Google may have it. Returns `false` if it was undone just before.
    pub fn event_change_tried(&self, change: &EventChange) -> Result<bool> {
        self.write(|tx| Ok(tx.execute("UPDATE event_changes SET tried=1 WHERE id=?", [change.id])? > 0))
    }

    /// Google's version of an event, as far as Kite knows.
    pub fn google_version(&self, calendar: i64, event: &str) -> Result<Option<Value>> {
        let text: Option<String> = self.read().query_row("SELECT coalesce(google, body) FROM events WHERE calendar_id=? AND google_id=?", params![calendar, event], |r| r.get(0)).optional()?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn google_calendar(&self, calendar: i64) -> Result<Option<String>> {
        Ok(self.read().query_row("SELECT google_id FROM calendars WHERE id=?", [calendar], |r| r.get(0)).optional()?)
    }

    /// Google has the change. `event` is what it is there now, or `None` if it is gone.
    pub fn event_change_done(&self, change: &EventChange, event: Option<&Value>) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM event_changes WHERE id=?", [change.id])?;
            let calendar = change.ends_in();
            if let Edit::Change(Change { cut: Some(cut), .. }) = &change.edit {
                drop_dates_from(tx, calendar, &change.event, *cut)?;
            }
            // Later changes were made to this version.
            tx.execute("UPDATE event_changes SET etag=? WHERE account_id=? AND event=?", params![event.and_then(|e| e["etag"].as_str()), change.account, change.event])?;
            match event {
                Some(_) => set_google(tx, calendar, &change.event, event),
                // A date that doesn't happen has to be remembered. Anything else can go.
                None if !change.seen["recurringEventId"].is_null() => set_google(tx, calendar, &change.event, Some(&cancelled(&change.seen))),
                None => {
                    tx.execute("DELETE FROM events WHERE calendar_id=?1 AND (google_id=?2 OR series=?2)", params![calendar, change.event])?;
                    Ok(())
                }
            }
        })
    }

    /// Somebody else changed other things. The change now builds on their version.
    pub fn event_change_rebased(&self, change: &mut EventChange, google: &Value) -> Result<()> {
        change.etag = google["etag"].as_str().map(String::from);
        self.write(|tx| {
            tx.execute("UPDATE event_changes SET etag=? WHERE id=?", params![change.etag, change.id])?;
            set_google(tx, change.calendar, &change.event, Some(google))
        })
    }

    /// Google said no, so it is taken back here too, with whatever was made together with it or built on it.
    pub fn event_change_refused(&self, change: &EventChange, why: &str) -> Result<()> {
        self.write(|tx| {
            let mut query = tx.prepare(&format!("SELECT {COLUMNS} FROM event_changes WHERE op=?1 OR (?2 AND account_id=?3 AND (event=?4 OR substr(event, 1, length(?4)+1)=?4||'_')) ORDER BY id DESC"))?;
            let added = matches!(change.edit, Edit::Add { .. });
            let all: Vec<EventChange> = query.query_map(params![change.op, added, change.account, change.event], read_change)?.collect::<rusqlite::Result<_>>()?;
            all.iter().try_for_each(|c| forget(tx, c).and_then(|()| drop_twin(tx, c)))?;
            note(tx, Some(change.account), "kite", "Took back a change to an event", None, Some(&format!("Google refused it: {why}")))
        })
    }

    /// The event is gone from Google, so there is nothing left to change.
    pub fn event_gone(&self, change: &EventChange) -> Result<()> {
        self.write(|tx| {
            let calendar = change.ends_in();
            tx.execute("DELETE FROM event_changes WHERE account_id=? AND event=?", params![change.account, change.event])?;
            drop_twin(tx, change)?;
            note(tx, Some(change.account), "kite", "Dropped a change to an event", None, Some("Somebody deleted the event."))?;
            if change.seen["recurringEventId"].is_null() {
                tx.execute("DELETE FROM events WHERE calendar_id=?1 AND (google_id=?2 OR series=?2)", params![calendar, change.event])?;
                return Ok(());
            }
            set_google(tx, calendar, &change.event, Some(&cancelled(&change.seen)))
        })
    }

    /// Somebody else changed the same things, so you have to choose. Until then theirs is shown.
    pub fn event_conflict(&self, change: &EventChange, theirs: &Value) -> Result<()> {
        self.write(|tx| {
            tx.execute("UPDATE event_changes SET theirs=? WHERE id=?", params![theirs.to_string(), change.id])?;
            set_google(tx, change.calendar, &change.event, Some(theirs))
        })
    }

    pub fn event_conflicts(&self) -> Result<Vec<Conflict>> {
        let here = TimeZone::system();
        let db = self.read();
        let mut query = db.prepare_cached(&format!("SELECT {COLUMNS}, theirs FROM event_changes WHERE theirs IS NOT NULL ORDER BY id"))?;
        let rows = query.query_map([], |r| Ok((read_change(r)?, r.get::<_, String>(10)?)))?;
        let mut all = vec![];
        for row in rows {
            let (change, theirs) = row?;
            let theirs: Value = serde_json::from_str(&theirs).unwrap_or_default();
            let mine = match &change.edit {
                Edit::Change(edit) => edit.apply(&theirs),
                _ => change.seen.clone(),
            };
            let fields = MATTERS.iter().filter(|(field, _)| !same(field, &mine[*field], &theirs[*field], &here))
                .map(|(field, name)| (*name, in_words(field, &mine[*field], &here), in_words(field, &theirs[*field], &here))).collect();
            all.push(Conflict { id: change.id, account: change.account, title: title(&theirs), deleted: change.edit == Edit::Delete, fields });
        }
        Ok(all)
    }

    /// Keeps your version, or theirs.
    pub fn resolve_conflict(&self, id: i64, mine: bool) -> Result<()> {
        self.write(|tx| {
            let found = tx.query_row(&format!("SELECT {COLUMNS}, theirs FROM event_changes WHERE id=? AND theirs IS NOT NULL"), [id],
                |r| Ok((read_change(r)?, r.get::<_, String>(10)?))).optional()?;
            let Some((change, theirs)) = found else { return Ok(()) };
            if mine {
                let etag = serde_json::from_str::<Value>(&theirs).ok().and_then(|t| t["etag"].as_str().map(String::from));
                tx.execute("UPDATE event_changes SET seen=theirs, etag=?, theirs=NULL, due=0 WHERE id=?", params![etag, id])?;
            } else {
                // What you did after it was to your version.
                tx.execute("DELETE FROM event_changes WHERE account_id=? AND event=? AND id>=?", params![change.account, change.event, id])?;
                drop_twin(tx, &change)?;
            }
            note(tx, Some(change.account), "user", if mine { "Kept your version of an event" } else { "Kept somebody else's version of an event" }, None, None)?;
            rebuild(tx, change.calendar, &change.event)
        })
    }

    /// Takes back what was done together. After it went to Google, by doing the opposite there.
    pub fn undo_events(&self, changes: &[EventChange], now: i64) -> Result<Undone> {
        self.write(|tx| {
            let mut sent = vec![];
            for change in changes {
                let tried: Option<bool> = tx.query_row("SELECT tried FROM event_changes WHERE id=?", [change.id], |r| r.get(0)).optional()?;
                if tried != Some(false) {
                    sent.push(change.id);
                }
            }
            let is_sent = |c: &EventChange| sent.contains(&c.id);
            if changes.iter().any(|c| is_sent(c) && c.notify) {
                return Ok(Undone::TooLate("Too late to undo: the guests have been told."));
            }
            if changes.iter().any(|c| is_sent(c) && c.edit == Edit::Delete) {
                return Ok(Undone::TooLate("Too late to undo: it is deleted. Google Calendar keeps it in its bin for a while."));
            }
            for change in changes.iter().filter(|c| is_sent(c)) {
                let calendar = change.ends_in();
                let body: Option<String> = tx.query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![calendar, change.event], |r| r.get(0)).optional()?;
                let current: Option<Value> = body.and_then(|b| serde_json::from_str(&b).ok()).filter(|b: &Value| b["status"] != "cancelled");
                let as_left = match (&change.edit, &current) {
                    (_, None) => false,
                    (Edit::Change(edit), Some(now)) => edit.is_in(now, &TimeZone::system()),
                    _ => true,
                };
                if !as_left {
                    return Ok(Undone::TooLate("Not undone: the event has changed since."));
                }
            }
            let mut op = None;
            for change in changes.iter().rev() {
                if !is_sent(change) {
                    forget(tx, change)?;
                    continue;
                }
                let calendar = change.ends_in();
                let body: String = tx.query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![calendar, change.event], |r| r.get(0))?;
                let current: Value = serde_json::from_str(&body).unwrap_or_default();
                let edit = match &change.edit {
                    Edit::Add { .. } => Edit::Delete,
                    Edit::Change(edit) => Edit::Change(edit.reversed(&change.seen)),
                    Edit::Move { .. } => Edit::Move { to: change.calendar },
                    Edit::Delete => continue,
                };
                op = Some(queue(tx, op, New { account: change.account, calendar, event: &change.event, edit, seen: &current }, false, now)?.op);
            }
            Ok(Undone::Yes)
        })
    }

    /// For sample mode, where nobody receives anything. Returns whether there was something.
    pub fn pretend_calendar(&self, account: i64, now: i64) -> Result<bool> {
        let mut any = false;
        while let Some(change) = self.next_event_change(account, now)? {
            let calendar = change.ends_in();
            let body: Option<String> = self.read().query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![calendar, change.event], |r| r.get(0)).optional()?;
            let mut body: Option<Value> = body.and_then(|b| serde_json::from_str(&b).ok()).filter(|_| change.edit != Edit::Delete);
            if let Some(event) = body.as_mut().filter(|b| b["conferenceData"].is_object() && b["hangoutLink"].is_null()) {
                event["hangoutLink"] = "https://meet.google.com/abc-defg-hij".into();
            }
            self.event_change_done(&change, body.as_ref())?;
            any = true;
        }
        Ok(any)
    }
}

fn title(event: &Value) -> String {
    let title = event["summary"].as_str().unwrap_or_default().trim();
    if title.is_empty() { "Busy".into() } else { title.chars().take(300).collect() }
}

fn in_words(field: &str, value: &Value, here: &TimeZone) -> String {
    let nothing = || "nothing".to_string();
    match field {
        "start" | "end" => match serde_json::from_value::<When>(value.clone()).ok().and_then(|w| w.moment(here)) {
            Some(Moment::Day(day)) => day.strftime("%a, %b %-d").to_string(),
            Some(Moment::At(at, _)) => at.with_time_zone(here.clone()).strftime("%a, %b %-d, %-I:%M %p").to_string(),
            None => nothing(),
        },
        "recurrence" => value.as_array().into_iter().flatten().filter_map(Value::as_str).find_map(|l| l.strip_prefix("RRULE:")).map_or_else(|| "once only".into(), calendar::repeats),
        _ => value.as_str().map(|t| t.trim().chars().take(200).collect::<String>()).filter(|t| !t.is_empty()).unwrap_or_else(nothing),
    }
}

// Turning what you ask for into changes

/// An event and the date of it that you mean.
struct Target {
    account: i64,
    calendar: i64,
    /// The calendar's address, if it is your own.
    me: Option<String>,
    zone: TimeZone,
    /// The row itself: an event, a series, or one changed date.
    event: Value,
    body: Body,
    /// This date, in the zone it was made in.
    span: Span,
    /// The series it belongs to.
    series: Option<Value>,
    /// Which date of the series it is.
    original: Moment,
}

fn read_body(event: &Value) -> Result<Body> {
    Body::read(&event.to_string()).ok_or(Error::NotFound)
}

/// Times as you type them, on your own clock.
fn typed(text: &str, zone: &TimeZone, here: &TimeZone) -> Result<Moment> {
    const BAD: Error = Error::Unusable("That isn't a time.");
    if text.len() == 10 {
        return Ok(Moment::Day(text.parse().map_err(|_| BAD)?));
    }
    let at: DateTime = text.parse().map_err(|_| BAD)?;
    Ok(Moment::At(at.to_zoned_datetime(here.clone()).map_err(|_| BAD)?.with_time_zone(zone.clone()), String::new()))
}

fn written(at: &Moment) -> Value {
    match at {
        Moment::Day(day) => json!({"date": day.to_string()}),
        Moment::At(at, _) => json!({"dateTime": rfc3339(at), "timeZone": at.time_zone().iana_name().unwrap_or("UTC")}),
    }
}

fn rfc3339(at: &ZonedDateTime) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

fn on_the_wall(at: &Moment, here: &TimeZone) -> String {
    match at {
        Moment::Day(day) => day.to_string(),
        Moment::At(at, _) => at.with_time_zone(here.clone()).strftime("%Y-%m-%dT%H:%M").to_string(),
    }
}

fn span_of(fields: &Fields, zone: &TimeZone, here: &TimeZone) -> Result<Option<Span>> {
    let (Some(start), Some(end)) = (&fields.start, &fields.end) else { return Ok(None) };
    let (start, end) = (typed(start, zone, here)?, typed(end, zone, here)?);
    match (&start, &end) {
        (Moment::Day(a), Moment::Day(b)) if b > a => {}
        (Moment::At(a, _), Moment::At(b, _)) if b.timestamp() >= a.timestamp() => {}
        _ => return Err(Error::Unusable("It has to end after it starts.")),
    }
    Ok(Some(Span { start, end }))
}

/// Between two times of day, with some time in it.
fn timed_span(start: &str, end: &str, zone: &TimeZone, here: &TimeZone) -> Result<Span> {
    let fields = Fields { start: Some(start.into()), end: Some(end.into()), ..Fields::default() };
    span_of(&fields, zone, here)?.filter(|s| matches!(s.start, Moment::At(..)) && key(&s.start) != key(&s.end)).ok_or(Error::Unusable("That isn't a time."))
}

fn part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
}

fn with_part(rule: &str, name: &str, value: Option<&str>) -> String {
    let mut parts: Vec<String> = rule.split(';').filter(|p| !p.is_empty() && p.split('=').next() != Some(name)).map(String::from).collect();
    parts.extend(value.map(|v| format!("{name}={v}")));
    parts.join(";")
}

/// The last day of a rule has to be written the way its start is: as a day, or as a moment that takes in the whole of that day.
fn until_day(rule: &str, start: &Moment, shift: i32) -> Result<String> {
    const BAD: Error = Error::Unusable("Kite can't change when this one ends.");
    let Some(until) = part(rule, "UNTIL") else { return Ok(rule.into()) };
    let zone = match start {
        Moment::At(at, _) => at.time_zone().clone(),
        Moment::Day(_) => TimeZone::UTC,
    };
    let day = match calendar::civil(until.trim_end_matches('Z')) {
        Some(at) if until.ends_with('Z') => at.to_zoned_datetime(TimeZone::UTC).map_err(|_| BAD)?.with_time_zone(zone.clone()).date(),
        Some(at) => at.date(),
        None => calendar::day(until).ok_or(BAD)?,
    };
    let day = day.checked_add(shift.days()).map_err(|_| BAD)?;
    let text = match start {
        Moment::Day(_) => day.strftime("%Y%m%d").to_string(),
        Moment::At(..) => utc(&day.at(23, 59, 59, 0).to_zoned_datetime(zone).map_err(|_| BAD)?),
    };
    Ok(with_part(rule, "UNTIL", Some(&text)))
}

fn utc(at: &ZonedDateTime) -> String {
    at.with_time_zone(TimeZone::UTC).strftime("%Y%m%dT%H%M%SZ").to_string()
}

fn rule_lines(event: &Value) -> Vec<String> {
    event["recurrence"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn the_rule(lines: &[String]) -> Option<&str> {
    lines.iter().find_map(|l| l.strip_prefix("RRULE:"))
}

/// The same rule for an event that moves by some days.
fn shifted(rule: &str, days: i32) -> Result<String> {
    const SEVERAL: Error = Error::Unusable("It repeats on set days, so Kite can't move all of them to another day. Change how it repeats instead.");
    const NAMES: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    if days == 0 {
        return Ok(rule.into());
    }
    if ["BYMONTHDAY", "BYMONTH", "BYSETPOS"].iter().any(|p| part(rule, p).is_some()) {
        return Err(SEVERAL);
    }
    let Some(day) = part(rule, "BYDAY") else { return Ok(rule.into()) };
    let at = NAMES.iter().position(|n| *n == day).filter(|_| part(rule, "FREQ") == Some("WEEKLY")).ok_or(SEVERAL)?;
    Ok(with_part(rule, "BYDAY", Some(NAMES[(at as i32 + days).rem_euclid(7) as usize])))
}

fn new_guest(person: &str) -> Result<Value> {
    let (name, address) = match person.trim().strip_suffix('>').and_then(|p| p.rsplit_once('<')) {
        Some((name, address)) => (name.trim().trim_matches('"').trim(), address.trim()),
        None => ("", person.trim()),
    };
    if !address.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) || address.contains(char::is_whitespace) {
        return Err(Error::Unusable("One of the guests isn't an email address."));
    }
    let mut guest = json!({"email": address, "responseStatus": "needsAction"});
    if !name.is_empty() {
        guest["displayName"] = name.into();
    }
    Ok(guest)
}

/// `None` if its video call is from another service.
fn has_meet(event: &Value) -> Option<bool> {
    let call = &event["conferenceData"];
    if call.is_null() {
        return Some(event["hangoutLink"].is_string());
    }
    let kind = [&call["conferenceSolution"]["key"]["type"], &call["createRequest"]["conferenceSolutionKey"]["type"]].into_iter().find_map(Value::as_str);
    (kind == Some("hangoutsMeet") || event["hangoutLink"].is_string()).then_some(true)
}

/// What the plain fields come to, and only where something is different.
fn plain_changes(fields: &Fields, target: Option<&Target>, me: Option<&str>) -> Result<Change> {
    let mut change = Change::default();
    let nothing = Value::Null;
    let event = target.map_or(&nothing, |t| &t.event);
    for (field, value) in [("summary", &fields.title), ("location", &fields.place)] {
        if let Some(value) = value.as_ref().map(|v| v.trim()).filter(|v| *v != event[field].as_str().unwrap_or_default().trim()) {
            change.set.insert(field.into(), value.into());
        }
    }
    if let Some(notes) = fields.notes.as_ref().map(|n| n.trim()).filter(|n| *n != calendar::all_notes(event["description"].as_str().unwrap_or_default()).trim()) {
        change.set.insert("description".into(), notes.into());
    }
    if let Some(meet) = fields.meet.filter(|meet| has_meet(event).is_some_and(|has| has != *meet)) {
        // Google makes one call for each request ID, so trying again doesn't make another.
        let call = if meet { json!({"createRequest": {"requestId": new_id(), "conferenceSolutionKey": {"type": "hangoutsMeet"}}}) } else { Value::Null };
        change.set.insert("conferenceData".into(), call);
    }
    if let Some(people) = &fields.guests {
        if event["attendeesOmitted"] == true {
            return Err(Error::Unusable("Google hides some of its guests, so only Google Calendar can change them."));
        }
        let wanted: Vec<Value> = people.iter().map(|p| new_guest(p)).collect::<Result<_>>()?;
        let known = guests(event);
        change.invite = wanted.iter().filter(|w| !known.iter().any(|k| email(k) == email(w))).cloned().collect();
        change.uninvite = known.iter().filter(|k| !is_me(k) && k["resource"] != true && k["organizer"] != true).map(email).filter(|k| !wanted.iter().any(|w| email(w) == *k)).collect();
        // As Google's own calendar does, so that you are on the list as well.
        if let Some(me) = me.filter(|me| known.is_empty() && !change.invite.is_empty() && !change.invite.iter().any(|g| email(g) == me.to_lowercase())) {
            change.invite.insert(0, json!({"email": me, "self": true, "organizer": true, "responseStatus": "accepted"}));
        }
    }
    Ok(change)
}

fn is_empty(change: &Change) -> bool {
    change.set.is_empty() && !change.touches_guests()
}

struct Place {
    account: i64,
    zone: TimeZone,
    me: Option<String>,
}

/// A calendar you may change.
fn writable(tx: &Transaction, calendar: i64) -> Result<Place> {
    let (place, yours) = any_calendar(tx, calendar)?;
    if !yours {
        return Err(Error::Unusable("You can only look at this calendar, not change it."));
    }
    Ok(place)
}

/// Any calendar, and whether you may change it.
fn any_calendar(tx: &Transaction, calendar: i64) -> Result<(Place, bool)> {
    let found: Option<(i64, Option<String>, String, bool, bool)> = tx.query_row("SELECT account_id, zone, google_id, main, access IN ('owner', 'writer') FROM calendars WHERE id=?", [calendar],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?;
    let Some((account, zone, google_id, main, yours)) = found else { return Err(Error::Unusable("That calendar is gone.")) };
    Ok((Place { account, zone: zone_named(zone), me: main.then_some(google_id) }, yours))
}

/// Who an event belongs to, if you may not change it.
pub(crate) fn owner(body: &Body) -> Option<String> {
    let other = !body.organizer.email.is_empty() && !body.organizer.me && !body.guests_can_modify;
    other.then(|| if body.organizer.display_name.trim().is_empty() { body.organizer.email.clone() } else { body.organizer.display_name.trim().into() })
}

/// A guest as you would type them.
fn person(g: &Value) -> String {
    let email = g["email"].as_str().unwrap_or_default();
    match g["displayName"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => format!("\"{}\" <{email}>", name.replace('"', "")),
        None => email.into(),
    }
}

fn form(t: &Target, here: &TimeZone) -> Form {
    let lines = t.series.as_ref().map(rule_lines).unwrap_or_default();
    Form {
        calendar: t.calendar,
        title: t.body.summary.trim().into(),
        start: on_the_wall(&t.span.start, here),
        end: on_the_wall(&t.span.end, here),
        rule: the_rule(&lines).unwrap_or_default().into(),
        repeating: the_rule(&lines).map(calendar::repeats).unwrap_or_default(),
        place: t.body.location.trim().into(),
        notes: calendar::all_notes(&t.body.description).trim().into(),
        guests: guests(&t.event).iter().filter(|g| !is_me(g) && g["resource"] != true && g["organizer"] != true).map(person).collect(),
        meet: has_meet(&t.event),
        repeats: t.series.is_some(),
        first: t.is_first(),
        owner: owner(&t.body),
    }
}

fn target(tx: &Transaction, id: i64, date: &str) -> Result<Target> {
    let (target, _) = seen(tx, id, date)?;
    writable(tx, target.calendar)?;
    Ok(target)
}

/// The same for an event you may only look at, and whether that is so.
fn seen(tx: &Transaction, id: i64, date: &str) -> Result<(Target, bool)> {
    const GONE: Error = Error::Unusable("That event is gone.");
    let (json, calendar): (String, i64) = tx.query_row("SELECT body, calendar_id FROM events WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or(GONE)?;
    let (place, yours) = any_calendar(tx, calendar)?;
    let event: Value = serde_json::from_str(&json).map_err(|_| GONE)?;
    let body = read_body(&event)?;
    let first = body.span(&place.zone).ok_or(GONE)?;
    let (series, original, span) = match (&body.recurring_event_id, body.recurrence.is_empty()) {
        // One changed date.
        (Some(series), _) => {
            let json: Option<String> = tx.query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![calendar, series], |r| r.get(0)).optional()?;
            let original = body.original_start_time.as_ref().and_then(|at| at.moment(&place.zone)).unwrap_or(first.start.clone());
            (json.and_then(|j| serde_json::from_str(&j).ok()).filter(|s: &Value| s["status"] != "cancelled"), original, first)
        }
        (None, true) => (None, first.start.clone(), first),
        (None, false) => {
            let start = match &first.start {
                Moment::Day(_) => date.parse().ok().map(Moment::Day),
                Moment::At(at, _) => date.parse().ok().and_then(|ms| Timestamp::from_millisecond(ms).ok()).map(|t| Moment::At(t.to_zoned_datetime(at.time_zone().clone()), String::new())),
            }.ok_or(GONE)?;
            let end = after(&start, &first).ok_or(GONE)?;
            (Some(event.clone()), start.clone(), Span { start, end })
        }
    };
    Ok((Target { account: place.account, calendar, me: place.me, zone: place.zone, event, body, span, series, original }, yours))
}

impl Target {
    fn event_id(&self) -> &str {
        &self.body.id
    }

    /// This one date as an event of its own.
    fn alone(&self) -> Value {
        if self.body.recurring_event_id.is_some() || self.body.recurrence.is_empty() {
            return self.event.clone();
        }
        let mut one = self.event.clone();
        let fields = one.as_object_mut().expect("an event is always an object");
        fields.remove("recurrence");
        // Google has a version of its own for this date.
        fields.remove("etag");
        one["id"] = instance(self.event_id(), &self.original).into();
        one["recurringEventId"] = self.event["id"].clone();
        one["originalStartTime"] = written(&self.original);
        one["start"] = written(&self.span.start);
        one["end"] = written(&self.span.end);
        one
    }

    fn is_first(&self) -> bool {
        self.series.as_ref().and_then(|s| read_body(s).ok()?.span(&self.zone)).is_none_or(|first| key(&first.start) == key(&self.original))
    }

    /// Changes times and rule so that every date moves as this one does.
    fn move_all(&self, fields: &Fields, new: Option<Span>, series: &Value, change: &mut Change) -> Result<()> {
        let first = read_body(series)?.span(&self.zone).ok_or(Error::NotFound)?;
        let mut lines = rule_lines(series);
        let mut start = first.start.clone();
        let other_rule = fields.rule.as_ref().filter(|r| r.as_str() != the_rule(&lines).unwrap_or_default());
        if let Some(new) = new.filter(|new| key(&new.start) != key(&self.span.start) || key(&new.end) != key(&self.span.end)) {
            let shift = day_of(&self.span.start).until(day_of(&new.start)).map_or(0, |s| s.get_days());
            let day = day_of(&first.start).checked_add(shift.days()).map_err(|_| Error::Unusable("That isn't a time."))?;
            start = match &new.start {
                Moment::Day(_) => Moment::Day(day),
                Moment::At(at, _) => Moment::At(day.to_datetime(at.time()).to_zoned_datetime(at.time_zone().clone()).map_err(|_| Error::Unusable("That isn't a time."))?, String::new()),
            };
            let end = after(&start, &new).ok_or(Error::NotFound)?;
            change.set.insert("start".into(), written(&start));
            change.set.insert("end".into(), written(&end));
            if lines.iter().any(|l| !l.starts_with("RRULE:")) {
                return Err(Error::Unusable("This one has extra or left-out dates, so only Google Calendar can move all of them."));
            }
            for line in lines.iter_mut().filter(|_| other_rule.is_none()) {
                let rule = line.strip_prefix("RRULE:").unwrap_or(line);
                *line = format!("RRULE:{}", until_day(&shifted(rule, shift)?, &start, shift)?);
            }
        }
        if let Some(rule) = other_rule {
            lines.retain(|l| !l.starts_with("RRULE:") && !rule.is_empty());
            if !rule.is_empty() {
                lines.insert(0, format!("RRULE:{}", checked_rule(rule, &start)?));
            }
        }
        if lines.iter().collect::<BTreeSet<_>>() != rule_lines(series).iter().collect() {
            change.set.insert("recurrence".into(), if lines.is_empty() { Value::Null } else { lines.into() });
        }
        Ok(())
    }

    /// The rule of the old series, ending just before this date, and that of the new one from here on.
    fn split(&self, series: &Value) -> Result<(Vec<String>, Vec<String>)> {
        const ODD: Error = Error::Unusable("Kite can't split this one. Choose \"this one\" or \"all\", or use Google Calendar.");
        let lines = rule_lines(series);
        let text = the_rule(&lines).ok_or(ODD)?;
        let rule = Rule::parse(text).ok_or(ODD)?;
        if lines.iter().any(|l| l.starts_with("RDATE")) || lines.iter().filter(|l| l.starts_with("RRULE:")).count() > 1 {
            return Err(ODD);
        }
        let first = read_body(series)?.span(&self.zone).ok_or(Error::NotFound)?;
        let until = match &self.original {
            Moment::Day(day) => day.yesterday().map_err(|_| ODD)?.strftime("%Y%m%d").to_string(),
            Moment::At(at, _) => utc(&at.checked_sub(1.second()).map_err(|_| ODD)?),
        };
        let other = |from: &[String]| from.iter().filter(|l| !l.starts_with("RRULE:")).cloned().collect::<Vec<_>>();
        let mut before = vec![format!("RRULE:{}", with_part(&with_part(text, "COUNT", None), "UNTIL", Some(&until)))];
        before.extend(other(&lines));
        let mut rest = text.to_string();
        if let Some(count) = part(text, "COUNT").and_then(|n| n.parse::<usize>().ok()) {
            let begins = day_of(&first.start);
            let gone = rule.dates(begins, begins, day_of(&self.original).yesterday().map_err(|_| ODD)?).len();
            rest = with_part(text, "COUNT", Some(&count.saturating_sub(gone).max(1).to_string()));
        }
        let mut after = vec![format!("RRULE:{rest}")];
        after.extend(other(&lines));
        Ok((before, after))
    }
}

/// Written by Kite's own form, so anything it can't show would be a mistake.
fn checked_rule(rule: &str, start: &Moment) -> Result<String> {
    let rule = until_day(rule, start, 0)?;
    let parsed = Rule::parse(&rule).ok_or(Error::Unusable("Kite doesn't understand how this should repeat."))?;
    let ends = parsed.until.as_ref().and_then(|u| calendar::civil(u.trim_end_matches('Z')).map(|at| at.date()).or_else(|| calendar::day(u)));
    if ends.is_some_and(|end| end < day_of(start)) {
        return Err(Error::Unusable("It would stop repeating before it starts."));
    }
    Ok(rule)
}

/// A copy to add, without what belongs to the original alone.
fn fresh(event: &Value) -> Value {
    let mut copy = event.clone();
    let fields = copy.as_object_mut().expect("an event is always an object");
    for own in ["id", "etag", "iCalUID", "htmlLink", "created", "updated", "sequence", "creator", "recurringEventId", "originalStartTime", "kind"] {
        fields.remove(own);
    }
    if let Some(Value::Array(all)) = fields.get_mut("attendees") {
        all.iter_mut().filter(|g| !is_me(g)).for_each(|g| g["responseStatus"] = "needsAction".into());
    }
    copy["id"] = new_id().into();
    copy
}

impl Store {
    pub fn event_form(&self, id: i64, date: &str) -> Result<Form> {
        self.event_form_in(id, date, &TimeZone::system())
    }

    /// What a copy of an event starts out with. You may copy any event you can see.
    pub fn event_copy(&self, id: i64, date: &str) -> Result<Form> {
        self.write(|tx| {
            let (t, yours) = seen(tx, id, date)?;
            let mut form = form(&t, &TimeZone::system());
            // Whoever made someone else's meeting was in it as well. On a calendar that isn't yours, they may not even know you.
            let organizer = &t.body.organizer;
            if yours && !organizer.me && organizer.email.contains('@') && !organizer.email.ends_with("calendar.google.com") {
                let known = guests(&t.event);
                let guest = known.iter().find(|g| email(g) == organizer.email.to_lowercase());
                // Without the mark of an organizer, they are on the list already.
                if guest.is_none_or(|g| g["organizer"] == true) {
                    form.guests.insert(0, guest.map_or_else(|| organizer.email.clone(), person));
                }
            }
            // A copy gets a link of its own. Kite can only ask for Google's.
            form.meet = Some(form.meet == Some(true));
            (form.owner, form.repeats, form.first) = (None, false, true);
            Ok(form)
        })
    }

    fn event_form_in(&self, id: i64, date: &str, here: &TimeZone) -> Result<Form> {
        self.write(|tx| Ok(form(&target(tx, id, date)?, here)))
    }

    pub fn add_event(&self, fields: &Fields, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        self.add_event_by("user", fields, notify, now)
    }

    /// `who` is for the activity list.
    pub fn add_event_by(&self, who: &str, fields: &Fields, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        self.add_event_for(who, fields, notify, now, &TimeZone::system())
    }

    fn add_event_for(&self, who: &str, fields: &Fields, notify: bool, now: i64, here: &TimeZone) -> Result<Vec<EventChange>> {
        self.write(|tx| {
            let calendar = fields.calendar.ok_or(Error::Unusable("Choose a calendar first."))?;
            let place = writable(tx, calendar)?;
            let span = span_of(fields, here, here)?.ok_or(Error::Unusable("Choose a time first."))?;
            let change = plain_changes(fields, None, place.me.as_deref())?;
            let mut body = json!({"status": "confirmed", "start": written(&span.start), "end": written(&span.end), "reminders": {"useDefault": true}, "organizer": {"self": true}});
            if let Some(rule) = fields.rule.as_ref().filter(|r| !r.is_empty()) {
                body["recurrence"] = json!([format!("RRULE:{}", checked_rule(rule, &span.start)?)]);
            }
            // As in Google Calendar, a whole day doesn't mean you are busy all day.
            if matches!(span.start, Moment::Day(_)) {
                body["transparency"] = "transparent".into();
            }
            let mut body = change.apply(&body);
            let id = new_id();
            body["id"] = id.as_str().into();
            note(tx, Some(place.account), who, "Added an event", None, None)?;
            Ok(vec![queue(tx, None, New { account: place.account, calendar, event: &id, edit: Edit::Add { body }, seen: &Value::Null }, notify, now + UNDO)?])
        })
    }

    /// Keeps some time free of meetings, as an event that others see as busy.
    pub fn block_time(&self, calendar: i64, start: &str, end: &str, now: i64) -> Result<Vec<EventChange>> {
        self.block_time_in(calendar, start, end, now, &TimeZone::system())
    }

    fn block_time_in(&self, calendar: i64, start: &str, end: &str, now: i64, here: &TimeZone) -> Result<Vec<EventChange>> {
        self.write(|tx| {
            let place = writable(tx, calendar)?;
            let span = timed_span(start, end, here, here)?;
            let id = new_id();
            // There is nobody to be on time for, so no reminders.
            let body = json!({"id": id, "status": "confirmed", "summary": "Blocked time", "start": written(&span.start), "end": written(&span.end), "organizer": {"self": true},
                "reminders": {"useDefault": false}, "extendedProperties": {"private": {BLOCK: "1"}}});
            note(tx, Some(place.account), "user", "Blocked time", None, None)?;
            Ok(vec![queue(tx, None, New { account: place.account, calendar, event: &id, edit: Edit::Add { body }, seen: &Value::Null }, false, now + UNDO)?])
        })
    }

    /// Gives blocked time other times, because a meeting came in between. Several split it, and none remove it. All of it is undone together.
    pub fn fit_block(&self, id: i64, date: &str, times: &[(String, String)], now: i64) -> Result<Vec<EventChange>> {
        self.fit_block_in(id, date, times, now, &TimeZone::system())
    }

    fn fit_block_in(&self, id: i64, date: &str, times: &[(String, String)], now: i64, here: &TimeZone) -> Result<Vec<EventChange>> {
        self.write(|tx| {
            let t = target(tx, id, date)?;
            if !t.body.is_block() || owner(&t.body).is_some() {
                return Err(Error::Unusable("That isn't time you blocked."));
            }
            let zone = match &t.span.start {
                Moment::At(at, _) => at.time_zone().clone(),
                Moment::Day(_) => here.clone(),
            };
            let spans = times.iter().map(|(start, end)| timed_span(start, end, &zone, here)).collect::<Result<Vec<_>>>()?;
            let seen = t.alone();
            let event = seen["id"].as_str().unwrap_or_default();
            let add = |event: &str, edit, seen: &Value, op| queue(tx, op, New { account: t.account, calendar: t.calendar, event, edit, seen }, false, now + UNDO);
            note(tx, Some(t.account), "user", "Changed blocked time", None, None)?;
            let Some((first, rest)) = spans.split_first() else { return Ok(vec![add(event, Edit::Delete, &seen, None)?]) };
            let set = Map::from_iter([("start".to_string(), written(&first.start)), ("end".to_string(), written(&first.end))]);
            let mut done = vec![add(event, Edit::Change(Change { set, ..Change::default() }), &seen, None)?];
            for span in rest {
                let mut body = fresh(&seen);
                (body["start"], body["end"]) = (written(&span.start), written(&span.end));
                let id = body["id"].as_str().unwrap_or_default().to_string();
                done.push(add(&id, Edit::Add { body }, &Value::Null, Some(done[0].op))?);
            }
            Ok(done)
        })
    }

    /// Returns what goes to Google, for undo. Empty if nothing was different.
    pub fn change_event(&self, id: i64, date: &str, which: Which, fields: &Fields, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        self.change_event_by("user", id, date, which, fields, notify, now)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn change_event_by(&self, who: &str, id: i64, date: &str, which: Which, fields: &Fields, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        self.change_event_for(who, id, date, which, fields, notify, now, &TimeZone::system())
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn change_event_in(&self, id: i64, date: &str, which: Which, fields: &Fields, notify: bool, now: i64, here: &TimeZone) -> Result<Vec<EventChange>> {
        self.change_event_for("user", id, date, which, fields, notify, now, here)
    }

    #[allow(clippy::too_many_arguments)]
    fn change_event_for(&self, who: &str, id: i64, date: &str, which: Which, fields: &Fields, notify: bool, now: i64, here: &TimeZone) -> Result<Vec<EventChange>> {
        self.write(|tx| {
            let t = target(tx, id, date)?;
            if owner(&t.body).is_some() {
                return Err(Error::Unusable("Only the person who made this event can change it."));
            }
            let which = if which == Which::Following && t.is_first() { Which::All } else { which };
            let zone = match &t.span.start {
                Moment::At(at, _) => at.time_zone().clone(),
                Moment::Day(_) => here.clone(),
            };
            let new = span_of(fields, &zone, here)?;
            let mut change = plain_changes(fields, Some(&t), t.me.as_deref())?;
            let due = now + UNDO;
            let add = |edit, event: &str, seen: &Value, op| queue(tx, op, New { account: t.account, calendar: t.calendar, event, edit, seen }, notify, due);
            let mut done = vec![];
            let (event, seen) = match (&t.series, which) {
                (Some(series), Which::All) => {
                    t.move_all(fields, new, series, &mut change)?;
                    (series["id"].as_str().unwrap_or_default().to_string(), series.clone())
                }
                (Some(series), Which::Following) => {
                    let (before, rest) = t.split(series)?;
                    let mut from_here = fresh(series);
                    let as_it_is = Span { start: t.original.clone(), end: after(&t.original, &read_body(series)?.span(&t.zone).ok_or(Error::NotFound)?).ok_or(Error::NotFound)? };
                    from_here["start"] = written(&as_it_is.start);
                    from_here["end"] = written(&as_it_is.end);
                    from_here["recurrence"] = rest.into();
                    t.move_all(fields, new, &from_here, &mut change)?;
                    if is_empty(&change) {
                        return Ok(vec![]);
                    }
                    let body = change.apply(&from_here);
                    let new_id = body["id"].as_str().unwrap_or_default().to_string();
                    // First, so that stopping halfway leaves some dates twice rather than not at all.
                    done.push(add(Edit::Add { body }, &new_id, &Value::Null, None)?);
                    crate::event_emails::copy_email(tx, t.account, series["id"].as_str().unwrap_or_default(), &new_id)?;
                    let cut = Change { set: Map::from_iter([("recurrence".to_string(), before.into())]), cut: Some(place(&t.original)), twin: Some(new_id.clone()), ..Change::default() };
                    done.push(add(Edit::Change(cut), series["id"].as_str().unwrap_or_default(), series, Some(done[0].op))?);
                    note(tx, Some(t.account), who, "Changed an event", None, None)?;
                    return Ok(done);
                }
                _ => {
                    let alone = t.alone();
                    if let Some(new) = &new {
                        if key(&new.start) != key(&t.span.start) || key(&new.end) != key(&t.span.end) {
                            change.set.insert("start".into(), written(&new.start));
                            change.set.insert("end".into(), written(&new.end));
                        }
                    }
                    // An event that starts to repeat.
                    if let Some(rule) = fields.rule.as_ref().filter(|r| !r.is_empty() && t.series.is_none()) {
                        let start = new.as_ref().map_or(&t.span.start, |n| &n.start);
                        change.set.insert("recurrence".into(), json!([format!("RRULE:{}", checked_rule(rule, start)?)]));
                    }
                    (alone["id"].as_str().unwrap_or_default().to_string(), alone)
                }
            };
            let to = fields.calendar.filter(|to| *to != t.calendar);
            let mut calendar = t.calendar;
            if let Some(to) = to {
                if writable(tx, to)?.account != t.account {
                    return Err(Error::Unusable("Kite can't move an event to another account."));
                }
                if t.series.is_some() && which != Which::All {
                    return Err(Error::Unusable("Only all of a repeating event can go to another calendar."));
                }
                done.push(add(Edit::Move { to }, &event, &seen, None)?);
                calendar = to;
            }
            if !is_empty(&change) {
                let op = done.first().map(|c| c.op);
                done.push(queue(tx, op, New { account: t.account, calendar, event: &event, edit: Edit::Change(change), seen: &seen }, notify, due)?);
            }
            if !done.is_empty() {
                note(tx, Some(t.account), who, "Changed an event", None, None)?;
            }
            Ok(done)
        })
    }

    /// Answers an invitation with `yes`, `no` or `maybe`. `notify` is whether Google emails whoever invited you.
    pub fn answer_event(&self, id: i64, date: &str, which: Which, answer: &str, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        let words = match answer {
            "yes" => "accepted",
            "no" => "declined",
            "maybe" => "tentative",
            _ => return Err(Error::Unusable("That isn't an answer.")),
        };
        self.write(|tx| {
            let t = target(tx, id, date)?;
            let seen = match (&t.series, which) {
                (Some(series), Which::All) => series.clone(),
                (_, Which::Following) => return Err(Error::Unusable("Answer for one date, or for all of them.")),
                _ => t.alone(),
            };
            match guests(&seen).iter().find(|g| is_me(g)) {
                None => return Err(Error::Unusable("You aren't on its guest list.")),
                Some(me) if me["responseStatus"] == words => return Ok(vec![]),
                Some(_) => {}
            }
            let event = seen["id"].as_str().unwrap_or_default().to_string();
            let edit = Edit::Change(Change { answer: Some(words.into()), ..Change::default() });
            note(tx, Some(t.account), "user", "Answered an invitation", None, None)?;
            Ok(vec![queue(tx, None, New { account: t.account, calendar: t.calendar, event: &event, edit, seen: &seen }, notify, now + UNDO)?])
        })
    }

    pub fn delete_event(&self, id: i64, date: &str, which: Which, notify: bool, now: i64) -> Result<Vec<EventChange>> {
        self.write(|tx| {
            let t = target(tx, id, date)?;
            let which = if which == Which::Following && t.is_first() { Which::All } else { which };
            let (seen, edit) = match (&t.series, which) {
                (Some(series), Which::All) => (series.clone(), Edit::Delete),
                (Some(series), Which::Following) => {
                    if owner(&t.body).is_some() {
                        return Err(Error::Unusable("Only the person who made this event can shorten it. You can delete this one, or all."));
                    }
                    let (before, _) = t.split(series)?;
                    (series.clone(), Edit::Change(Change { set: Map::from_iter([("recurrence".to_string(), before.into())]), cut: Some(place(&t.original)), ..Change::default() }))
                }
                _ => (t.alone(), Edit::Delete),
            };
            let event = seen["id"].as_str().unwrap_or_default().to_string();
            note(tx, Some(t.account), "user", "Deleted an event", None, None)?;
            Ok(vec![queue(tx, None, New { account: t.account, calendar: t.calendar, event: &event, edit, seen: &seen }, notify, now + UNDO)?])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::Listed;

    const HOME: &str = "Asia/Singapore";

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    /// A calendar with one event in it.
    fn with(event: Value) -> (tempfile::TempDir, Store, i64) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("kite.sqlite3")).unwrap();
        let account = store.add_account("me@x.test").unwrap();
        store.set_calendars(account, &[Listed { id: "me@x.test".into(), summary: "me".into(), access_role: "owner".into(), primary: true, selected: true, ..Listed::default() }]).unwrap();
        let calendar = store.calendars().unwrap()[0].id;
        store.save_events(calendar, &[event]).unwrap();
        (dir, store, calendar)
    }

    fn at(zone: &str, start: &str, end: &str, rule: &str) -> Value {
        let mut event = json!({"id": "event", "etag": "1", "status": "confirmed", "summary": "call", "start": {"dateTime": start, "timeZone": zone}, "end": {"dateTime": end, "timeZone": zone}});
        if !rule.is_empty() {
            event["recurrence"] = json!([format!("RRULE:{rule}")]);
        }
        event
    }

    fn times(start: &str, end: &str) -> Fields {
        Fields { start: Some(start.into()), end: Some(end.into()), ..Fields::default() }
    }

    fn ms(at: &str) -> String {
        at.parse::<Timestamp>().unwrap().as_millisecond().to_string()
    }

    /// What Google would be asked to set.
    fn asked(changes: &[EventChange]) -> Vec<Value> {
        changes.iter().map(|c| match &c.edit {
            Edit::Add { body } => body.clone(),
            Edit::Change(change) => Value::Object(change.set.clone()),
            other => panic!("{other:?}"),
        }).collect()
    }

    #[test]
    fn blocked_time_gives_way_and_comes_back_in_one_go() {
        let (_dir, store, calendar) = with(at(HOME, "2026-12-30T10:30:00+08:00", "2026-12-30T11:00:00+08:00", ""));
        let here = zone(HOME);
        let blocks = || {
            let db = store.read();
            let mut query = db.prepare("SELECT body FROM events ORDER BY starts").unwrap();
            let all: Vec<String> = query.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
            all.iter().filter_map(|json| Body::read(json)).filter(Body::is_block).map(|b| {
                let span = b.span(&here).unwrap();
                format!("{} {} {}", b.title(), &on_the_wall(&span.start, &here)[11..], &on_the_wall(&span.end, &here)[11..])
            }).collect::<Vec<_>>()
        };
        let times = |all: &[(&str, &str)]| all.iter().map(|(a, b)| (format!("2026-12-30T{a}"), format!("2026-12-30T{b}"))).collect::<Vec<_>>();
        let added = store.block_time_in(calendar, "2026-12-30T10:00", "2026-12-30T12:00", 0, &here).unwrap();
        assert_eq!(asked(&added)[0]["reminders"], json!({"useDefault": false}));
        assert_eq!(blocks(), ["Blocked time 10:00 12:00"]);
        let id: i64 = store.read().query_row("SELECT id FROM events WHERE google_id=?", [&added[0].event], |r| r.get(0)).unwrap();

        let split = store.fit_block_in(id, "", &times(&[("10:00", "10:30"), ("11:00", "12:00")]), 0, &here).unwrap();
        assert_eq!(blocks(), ["Blocked time 10:00 10:30", "Blocked time 11:00 12:00"]);
        assert!(split.iter().all(|c| c.op == split[0].op && !c.notify));
        assert_eq!(store.undo_events(&split, 0).unwrap(), Undone::Yes);
        assert_eq!(blocks(), ["Blocked time 10:00 12:00"]);

        let gone = store.fit_block_in(id, "", &[], 0, &here).unwrap();
        assert!(blocks().is_empty());
        store.undo_events(&gone, 0).unwrap();
        assert_eq!(blocks(), ["Blocked time 10:00 12:00"]);

        // A meeting is never moved this way, and a time has to be one.
        assert!(store.fit_block_in(1, "", &[], 0, &here).is_err());
        assert!(store.fit_block_in(id, "", &times(&[("11:00", "11:00")]), 0, &here).is_err());
        assert!(store.block_time_in(calendar, "2026-12-30", "2026-12-31", 0, &here).is_err());
        assert_eq!(blocks(), ["Blocked time 10:00 12:00"]);
    }

    fn edit(event: Value, date: &str, which: Which, fields: &Fields) -> Result<Vec<Value>> {
        let (_dir, store, _) = with(event);
        store.change_event_in(1, date, which, fields, false, 0, &zone(HOME)).map(|c| asked(&c))
    }

    #[test]
    fn an_event_keeps_the_zone_it_was_made_in() {
        // Ten in the morning in Singapore is three in the morning in Madrid.
        let madrid = at("Europe/Madrid", "2027-01-05T03:00:00+01:00", "2027-01-05T04:00:00+01:00", "");
        let (_dir, store, _) = with(madrid.clone());
        let form = store.event_form_in(1, &ms("2027-01-05T02:00:00Z"), &zone(HOME)).unwrap();
        assert_eq!((form.start.as_str(), form.end.as_str()), ("2027-01-05T10:00", "2027-01-05T11:00"));
        let set = edit(madrid, &ms("2027-01-05T02:00:00Z"), Which::One, &times("2027-01-05T12:00", "2027-01-05T13:30")).unwrap();
        assert_eq!(set[0]["start"], json!({"dateTime": "2027-01-05T05:00:00+01:00", "timeZone": "Europe/Madrid"}));
        assert_eq!(set[0]["end"]["dateTime"], "2027-01-05T06:30:00+01:00");
    }

    #[test]
    fn a_copy_invites_everyone_once() {
        let me = json!({"email": "me@x.test", "self": true});
        for (organizer, expected) in [
            (json!({"email": "Ann@x.test", "displayName": "Ann", "organizer": true}), vec!["\"Ann\" <Ann@x.test>", "bo@x.test"]),
            (json!({"email": "Ann@x.test", "displayName": "Ann"}), vec!["\"Ann\" <Ann@x.test>", "bo@x.test"]),
        ] {
            let mut event = at(HOME, "2027-01-05T10:00:00+08:00", "2027-01-05T11:00:00+08:00", "");
            event["organizer"] = json!({"email": "ann@x.test"});
            event["attendees"] = json!([organizer, me, {"email": "bo@x.test"}, {"email": "room@x.test", "resource": true}]);
            let (_dir, store, _) = with(event);
            assert_eq!(store.event_copy(1, &ms("2027-01-05T02:00:00Z")).unwrap().guests, expected);
        }
    }

    #[test]
    fn saving_the_form_as_it_is_changes_nothing() {
        for event in [
            at("Europe/Madrid", "2027-03-22T09:00:00+01:00", "2027-03-22T10:00:00+01:00", "FREQ=WEEKLY;UNTIL=20270501T215959Z"),
            at(HOME, "2027-01-05T10:00:00+08:00", "2027-01-05T10:00:00+08:00", ""),
            json!({"id": "event", "status": "confirmed", "summary": " x ", "description": "<b>Bring</b> <br>cake", "location": "A\nB", "start": {"date": "2027-01-05"}, "end": {"date": "2027-01-08"},
                "attendees": [{"email": "me@x.test", "self": true}, {"email": "Ann@x.test", "displayName": "Lee, \"Ann\""}, {"email": "room@x.test", "resource": true}]}),
        ] {
            let (_dir, store, calendar) = with(event.clone());
            let date = match event["start"]["date"].as_str() {
                Some(day) => day.to_string(),
                None => ms(event["start"]["dateTime"].as_str().unwrap()),
            };
            let form = store.event_form_in(1, &date, &zone(HOME)).unwrap();
            let same = Fields { calendar: Some(calendar), title: Some(form.title), meet: form.meet, start: Some(form.start), end: Some(form.end), rule: Some(form.rule), place: Some(form.place), notes: Some(form.notes), guests: Some(form.guests) };
            for which in [Which::One, Which::Following, Which::All] {
                assert!(store.change_event_in(1, &date, which, &same, false, 0, &zone(HOME)).unwrap().is_empty(), "{which:?} {event}");
            }
        }
    }

    #[test]
    fn moving_a_series_keeps_its_hour_when_clocks_change() {
        // Madrid turns its clocks on 28 March, so 9:00 there is 16:00 in Singapore before and 15:00 after.
        let weekly = at("Europe/Madrid", "2027-03-22T09:00:00+01:00", "2027-03-22T10:00:00+01:00", "FREQ=WEEKLY;BYDAY=MO;UNTIL=20270501T215959Z");
        let set = edit(weekly, &ms("2027-04-05T07:00:00Z"), Which::All, &times("2027-04-06T17:00", "2027-04-06T18:00")).unwrap();
        assert_eq!(set[0]["start"]["dateTime"], "2027-03-23T11:00:00+01:00", "two hours later and a day on, by the clock in Madrid");
        assert_eq!(set[0]["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=TU;UNTIL=20270502T215959Z"]));
    }

    #[test]
    fn splitting_a_series_shares_out_its_dates() {
        let counted = at(HOME, "2027-01-04T10:00:00+08:00", "2027-01-04T11:00:00+08:00", "FREQ=WEEKLY;COUNT=5");
        let set = edit(counted, &ms("2027-01-18T02:00:00Z"), Which::Following, &Fields { title: Some("new".into()), ..Fields::default() }).unwrap();
        assert_eq!(set[0]["recurrence"], json!(["RRULE:FREQ=WEEKLY;COUNT=3"]));
        assert_eq!(set[0]["start"]["dateTime"], "2027-01-18T10:00:00+08:00");
        assert_eq!(set[1]["recurrence"], json!(["RRULE:FREQ=WEEKLY;UNTIL=20270118T015959Z"]));
        assert_ne!(set[0]["id"], "event");
        assert!(set[0]["etag"].is_null() && set[0]["iCalUID"].is_null());
    }

    #[test]
    fn a_series_can_become_days_or_end_or_begin() {
        let weekly = || at(HOME, "2027-01-04T10:00:00+08:00", "2027-01-04T11:00:00+08:00", "FREQ=WEEKLY;UNTIL=20270201T155959Z");
        let date = ms("2027-01-11T02:00:00Z");
        let set = edit(weekly(), &date, Which::All, &times("2027-01-11", "2027-01-12")).unwrap();
        assert_eq!((&set[0]["start"], &set[0]["recurrence"]), (&json!({"date": "2027-01-04"}), &json!(["RRULE:FREQ=WEEKLY;UNTIL=20270201"])));
        let set = edit(weekly(), &date, Which::All, &Fields { rule: Some(String::new()), ..Fields::default() }).unwrap();
        assert_eq!(set[0], json!({"recurrence": null}));
        let once = at(HOME, "2027-01-04T10:00:00+08:00", "2027-01-04T11:00:00+08:00", "");
        let set = edit(once, &ms("2027-01-04T02:00:00Z"), Which::One, &Fields { rule: Some("FREQ=DAILY;UNTIL=20270110".into()), ..Fields::default() }).unwrap();
        assert_eq!(set[0], json!({"recurrence": ["RRULE:FREQ=DAILY;UNTIL=20270110T155959Z"]}));
    }

    #[test]
    fn what_kite_would_get_wrong_is_refused() {
        let date = ms("2027-01-11T02:00:00Z");
        let series = |rule: &str| at(HOME, "2027-01-04T10:00:00+08:00", "2027-01-04T11:00:00+08:00", rule);
        let move_a_day = times("2027-01-12T10:00", "2027-01-12T11:00");
        for (rule, which, fields) in [
            ("FREQ=WEEKLY;BYDAY=MO,WE", Which::All, &move_a_day),
            ("FREQ=MONTHLY;BYDAY=2MO", Which::All, &move_a_day),
            ("FREQ=HOURLY", Which::Following, &move_a_day),
            ("FREQ=WEEKLY", Which::All, &Fields { rule: Some("FREQ=DAILY;UNTIL=20200101".into()), ..Fields::default() }),
            ("FREQ=WEEKLY", Which::All, &Fields { rule: Some("FREQ=NEVER".into()), ..Fields::default() }),
            ("FREQ=WEEKLY", Which::One, &times("2027-01-12T10:00", "2027-01-12T09:00")),
            ("FREQ=WEEKLY", Which::One, &times("whenever", "2027-01-12T09:00")),
        ] {
            assert!(matches!(edit(series(rule), &date, which, fields), Err(Error::Unusable(_))), "{rule} {fields:?}");
        }
        // Unless you say how it repeats from now on.
        let set = edit(series("FREQ=MONTHLY;BYDAY=2MO"), &date, Which::All, &Fields { rule: Some("FREQ=MONTHLY;BYDAY=2TU".into()), ..move_a_day.clone() }).unwrap();
        assert_eq!((&set[0]["start"]["dateTime"], &set[0]["recurrence"]), (&json!("2027-01-05T10:00:00+08:00"), &json!(["RRULE:FREQ=MONTHLY;BYDAY=2TU"])));
        // The hour alone can always move.
        assert!(edit(series("FREQ=WEEKLY;BYDAY=MO,WE"), &date, Which::All, &times("2027-01-11T12:00", "2027-01-11T13:00")).is_ok());
    }

    #[test]
    fn times_that_turn_into_days_leave_nothing_behind() {
        let change = Change { set: Map::from_iter([("start".to_string(), json!({"date": "2027-01-04"}))]), ..Change::default() };
        assert_eq!(change.request(&json!({})), json!({"start": {"date": "2027-01-04", "dateTime": null, "timeZone": null}}));
    }

    #[test]
    fn new_names_are_ones_google_takes() {
        let id = new_id();
        assert!(id.len() == 26 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'v').contains(&b)));
        assert_ne!(id, new_id());
    }
}
