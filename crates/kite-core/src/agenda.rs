//! Your calendars on this computer, and what is on them between two days.
//!
//! Events are kept just as Google describes them. A repeating event is stored once, with its rule; dates that were
//! moved or cancelled are events of their own that say which date they replace:
//!
//!   the series  --rule-->  dates  --minus replaced and left out-->  shown
//!   changed dates  ------------------------------------------------>  shown
//!
//! Times leave here as the clock on the wall in your own time zone, so the screen never has to do sums with them.

use crate::event_emails::Email;
use crate::calendar::{About, self, Event, Guest, Moment};
use crate::event_changes::{self, is_moving, is_waiting, set_google};
use crate::links::{meeting_in, Link};
use crate::people::label_tone;
use crate::repeats::Rule;
use crate::store::Store;
use crate::{Error, Result};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) const SCHEMA: &str = "
CREATE TABLE calendars(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, google_id TEXT NOT NULL, name TEXT NOT NULL, tone TEXT NOT NULL,
  -- What you may do with it, in Google's words: owner, writer, reader or freeBusyReader.
  access TEXT NOT NULL, main INTEGER NOT NULL DEFAULT 0, shown INTEGER NOT NULL DEFAULT 1, zone TEXT, reminders TEXT,
  -- Where Google's list of changes was read up to.
  sync_token TEXT, UNIQUE(account_id, google_id));
CREATE TABLE events(id INTEGER PRIMARY KEY, calendar_id INTEGER NOT NULL, google_id TEXT NOT NULL,
  -- For one changed date of a repeating event: the event, and the date as `key` writes it.
  series TEXT, original TEXT,
  -- Everything Google says about it, as JSON.
  body TEXT NOT NULL,
  -- Roughly when, in milliseconds and with a day to spare. Repeating events run from the first date to the last.
  starts INTEGER NOT NULL, ends INTEGER NOT NULL, UNIQUE(calendar_id, google_id));
CREATE INDEX events_by_end ON events(calendar_id, ends, starts);
CREATE INDEX events_by_series ON events(calendar_id, series, original) WHERE series IS NOT NULL;
PRAGMA user_version = 8;
";

const DAY: i64 = 86_400_000;
/// Nothing ends after this.
const FOREVER: i64 = i64::MAX;

/// A calendar as Google lists it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub summary: String,
    /// The name you gave somebody else's calendar.
    pub summary_override: Option<String>,
    pub background_color: Option<String>,
    pub access_role: String,
    pub primary: bool,
    /// Whether you show it in Google Calendar.
    pub selected: bool,
    pub deleted: bool,
    pub time_zone: Option<String>,
    pub default_reminders: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: i64,
    pub account_id: i64,
    pub name: String,
    pub tone: String,
    /// You may change what is on it.
    pub yours: bool,
    pub shown: bool,
}

/// How far a calendar has been read.
#[derive(Clone, Debug)]
pub struct Place {
    pub id: i64,
    pub google_id: String,
    pub name: String,
    pub since: Option<String>,
}

/// One date of an event, as the views draw it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Showing {
    pub id: i64,
    /// Which date of a repeating event this is.
    pub key: String,
    /// The first is the one it is shown for.
    pub calendars: Vec<i64>,
    pub title: String,
    /// `2026-12-29T10:00`, or `2026-12-29` for whole days. The end is the first day after it.
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub place: String,
    /// Your answer: `yes`, `no`, `maybe`, `none` if you haven't, or empty if nobody asked.
    pub answer: &'static str,
    pub repeats: bool,
    /// Kite can't work out its other dates.
    pub unsure: bool,
    pub past: bool,
    /// You may change it.
    pub yours: bool,
    /// Something you did to it hasn't reached Google.
    pub waiting: bool,
}

/// An event that isn't over yet today.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Coming {
    #[serde(flatten)]
    pub event: Showing,
    pub tone: String,
    /// Where to join it, and what that is called.
    pub join: Option<String>,
    pub service: String,
}

/// Something that takes up your time today.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Planned {
    #[serde(flatten)]
    pub event: Showing,
    pub tone: String,
    /// You blocked this time in Kite, so it gives way to meetings.
    pub block: bool,
}

/// What opens when you click an event.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub event: Event,
    /// The calendars it is on.
    pub calendars: Vec<String>,
    /// Its page in Google Calendar.
    pub url: Option<String>,
    pub yours: bool,
    /// The one you made it from.
    pub email: Option<Email>,
    /// Your answer if somebody asked you, as in `Showing`.
    pub answer: &'static str,
    pub unsure: bool,
    /// Something you did to it hasn't reached Google.
    pub waiting: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct When {
    pub(crate) date: Option<String>,
    pub(crate) date_time: Option<String>,
    pub(crate) time_zone: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Person {
    pub(crate) email: String,
    pub(crate) display_name: String,
    #[serde(rename = "self")]
    pub(crate) me: bool,
    pub(crate) resource: bool,
    pub(crate) response_status: String,
}

/// The parts of Google's description that Kite uses.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Body {
    pub(crate) id: String,
    pub(crate) status: String,
    pub(crate) summary: String,
    pub(crate) description: String,
    pub(crate) location: String,
    pub(crate) start: When,
    pub(crate) end: When,
    pub(crate) recurrence: Vec<String>,
    pub(crate) recurring_event_id: Option<String>,
    pub(crate) original_start_time: Option<When>,
    #[serde(rename = "iCalUID")]
    pub(crate) uid: String,
    pub(crate) attendees: Vec<Person>,
    pub(crate) organizer: Person,
    pub(crate) hangout_link: Option<String>,
    pub(crate) html_link: Option<String>,
    pub(crate) event_type: String,
    #[serde(rename = "guestsCanModify")]
    pub(crate) guests_can_modify: bool,
    /// `transparent` if you are free then all the same.
    pub(crate) transparency: String,
    pub(crate) created: String,
    pub(crate) reminders: crate::reminders::Settings,
    /// Notes that programs leave on an event. People don't see them.
    pub(crate) extended_properties: Value,
}

impl When {
    /// In the time zone it was made in, which decides when it repeats.
    pub(crate) fn moment(&self, zone: &TimeZone) -> Option<Moment> {
        if let Some(day) = &self.date {
            return Some(Moment::Day(day.parse().ok()?));
        }
        let text = self.date_time.as_deref()?;
        let own = self.time_zone.as_deref().and_then(|z| TimeZone::get(z).ok());
        let zone = own.unwrap_or_else(|| zone.clone());
        Some(Moment::At(match text.parse::<Timestamp>() {
            Ok(at) => at.to_zoned_datetime(zone),
            Err(_) => text.parse::<DateTime>().ok()?.to_zoned_datetime(zone).ok()?,
        }, String::new()))
    }
}

/// Names one date of a repeating event, however its time is written.
pub(crate) fn key(at: &Moment) -> String {
    match at {
        Moment::Day(day) => day.to_string(),
        Moment::At(at, _) => at.timestamp().as_millisecond().to_string(),
    }
}

pub(crate) fn day_of(at: &Moment) -> Date {
    match at {
        Moment::Day(day) => *day,
        Moment::At(at, _) => at.date(),
    }
}

/// Whole days count from midnight in London, which is why everything roughly timed has a day to spare.
fn rough(at: &Moment) -> i64 {
    match at {
        Moment::Day(day) => midnight(*day),
        Moment::At(at, _) => at.timestamp().as_millisecond(),
    }
}

fn midnight(day: Date) -> i64 {
    day.to_zoned_datetime(TimeZone::UTC).map_or(0, |z| z.timestamp().as_millisecond())
}

/// How the dates of an event follow from its first one.
struct Series {
    rules: Vec<Rule>,
    extra: Vec<Moment>,
    left_out: HashSet<String>,
    /// There is something in it Kite doesn't understand.
    unsure: bool,
}

pub(crate) struct Span {
    pub(crate) start: Moment,
    pub(crate) end: Moment,
}

impl Body {
    pub(crate) fn read(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    pub(crate) fn span(&self, zone: &TimeZone) -> Option<Span> {
        let start = self.start.moment(zone)?;
        let end = match (&start, self.end.moment(zone)) {
            (Moment::Day(first), Some(Moment::Day(last))) if last > *first => Moment::Day(last),
            (Moment::Day(first), _) => Moment::Day(first.tomorrow().ok()?),
            (Moment::At(from, _), Some(Moment::At(to, _))) if to >= *from => Moment::At(to, String::new()),
            (Moment::At(..), _) => start.clone(),
        };
        Some(Span { start, end })
    }

    fn series(&self, first: &Moment) -> Series {
        let mut series = Series { rules: vec![], extra: vec![], left_out: HashSet::new(), unsure: false };
        let zone = match first {
            Moment::At(at, _) => at.time_zone().clone(),
            Moment::Day(_) => TimeZone::UTC,
        };
        for text in &self.recurrence {
            let line = calendar::split(text);
            let dates = |line: &calendar::Line| -> Option<Vec<Moment>> {
                let own = TimeZone::get(line.param("TZID")).unwrap_or_else(|_| zone.clone());
                line.value.split(',').map(|value| {
                    let value = value.trim();
                    Some(match first {
                        Moment::Day(_) => Moment::Day(calendar::day(value)?),
                        Moment::At(..) => {
                            let zone = if value.ends_with('Z') { TimeZone::UTC } else { own.clone() };
                            Moment::At(calendar::civil(value.trim_end_matches('Z'))?.to_zoned_datetime(zone).ok()?, String::new())
                        }
                    })
                }).collect()
            };
            let known = match line {
                Some(line) if line.name == "RRULE" => Rule::parse(&line.value).map(|rule| series.rules.push(rule)),
                Some(line) if line.name == "RDATE" => dates(&line).map(|found| series.extra.extend(found)),
                Some(line) if line.name == "EXDATE" => dates(&line).map(|found| series.left_out.extend(found.iter().map(key))),
                _ => None,
            };
            series.unsure |= known.is_none();
        }
        series
    }

    /// The dates from one day to another, as the rule has them.
    pub(crate) fn dates(&self, first: &Span, from: Date, to: Date) -> Vec<Span> {
        self.series(&first.start).dates(first, from, to)
    }

    pub(crate) fn title(&self) -> String {
        let title = self.summary.trim();
        if title.is_empty() { "Busy".into() } else { title.chars().take(300).collect() }
    }

    /// Time you blocked in Kite, on any of your Macs. With guests it has become a meeting.
    pub(crate) fn is_block(&self) -> bool {
        self.extended_properties["private"][event_changes::BLOCK] == "1" && self.attendees.is_empty()
    }

    pub(crate) fn answer(&self) -> &'static str {
        match self.attendees.iter().find(|a| a.me).map(|a| a.response_status.as_str()) {
            Some("accepted") => "yes",
            Some("declined") => "no",
            Some("tentative") => "maybe",
            Some(_) => "none",
            None => "",
        }
    }
}

/// Whether a date still falls within a rule's UNTIL.
fn in_time(rule: &Rule, at: &Moment) -> bool {
    let Some(until) = &rule.until else { return true };
    match (at, calendar::civil(until.trim_end_matches('Z'))) {
        // Only the day counts, or it is a moment in UTC.
        (Moment::At(at, _), Some(last)) if until.ends_with('Z') => last.to_zoned_datetime(TimeZone::UTC).is_ok_and(|last| at.timestamp() <= last.timestamp()),
        (Moment::At(at, _), Some(last)) => at.datetime() <= last,
        (at, last) => last.map(|l| l.date()).or_else(|| calendar::day(until)).is_none_or(|last| day_of(at) <= last),
    }
}

impl Series {
    /// Every date that could touch the days from `from` to `to`, before looking at the changed ones.
    fn dates(&self, first: &Span, from: Date, to: Date) -> Vec<Span> {
        // An event from the day before can run into the first day, and time zones are up to a day apart.
        let long = day_of(&first.start).until(day_of(&first.end)).map_or(0, |s| s.get_days());
        let from = from.checked_sub((long + 2).days()).unwrap_or(from);
        let to = to.checked_add(2.days()).unwrap_or(to);
        let begins = day_of(&first.start);
        let mut starts: Vec<Moment> = vec![];
        for rule in &self.rules {
            let days = rule.dates(begins, from, to);
            starts.extend(days.into_iter().filter_map(|day| match &first.start {
                Moment::Day(_) => Some(Moment::Day(day)),
                // A time the clocks skip moves forward with them.
                Moment::At(at, _) => Some(Moment::At(day.to_datetime(at.time()).to_zoned_datetime(at.time_zone().clone()).ok()?, String::new())),
            }).filter(|at| in_time(rule, at)));
        }
        if self.rules.is_empty() && (from..=to).contains(&begins) {
            starts.push(first.start.clone());
        }
        starts.extend(self.extra.iter().filter(|at| (from..=to).contains(&day_of(at))).cloned());
        let mut seen = HashSet::new();
        starts.retain(|at| {
            let key = key(at);
            !self.left_out.contains(&key) && seen.insert(key)
        });
        starts.into_iter().filter_map(|start| Some(Span { end: after(&start, first)?, start })).collect()
    }

    /// Roughly when the last date ends.
    fn ends(&self, first: &Span) -> i64 {
        let long = rough(&first.end) - rough(&first.start);
        let mut last = rough(&first.end);
        for rule in &self.rules {
            let end = match &rule.until {
                Some(until) => calendar::civil(until.trim_end_matches('Z')).map(|at| at.date()).or_else(|| calendar::day(until)),
                None => rule.last(day_of(&first.start)),
            };
            let Some(end) = end else { return FOREVER };
            last = last.max(midnight(end) + DAY + long);
        }
        self.extra.iter().map(|at| rough(at) + long).fold(last, i64::max)
    }
}

/// The end of an event that starts at `start` and is as long as another.
pub(crate) fn after(start: &Moment, like: &Span) -> Option<Moment> {
    Some(match (start, &like.start, &like.end) {
        (Moment::Day(day), Moment::Day(a), Moment::Day(b)) => Moment::Day(day.checked_add(a.until(*b).ok()?).ok()?),
        (Moment::At(at, _), Moment::At(a, _), Moment::At(b, _)) => Moment::At(at.checked_add(b.timestamp().duration_since(a.timestamp())).ok()?, String::new()),
        _ => return None,
    })
}

/// An event on the days asked for.
pub(crate) struct Found {
    pub(crate) row: usize,
    pub(crate) span: Span,
    pub(crate) key: String,
}

pub(crate) struct Row {
    pub(crate) id: i64,
    pub(crate) calendar: i64,
    pub(crate) google_id: String,
    pub(crate) body: Body,
    pub(crate) unsure: bool,
    pub(crate) yours: bool,
    pub(crate) waiting: bool,
}

pub(crate) fn zone_named(name: Option<String>) -> TimeZone {
    name.and_then(|z| TimeZone::get(&z).ok()).unwrap_or_else(TimeZone::system)
}

/// Stores one event with its times worked out. `google` is what Google has, if that is something else. Returns `false` if it has no time Kite can read.
pub(crate) fn write_event(tx: &Transaction, calendar: i64, event: &Value, google: Option<&str>) -> Result<bool> {
    let json = event.to_string();
    let zone = zone_named(tx.prepare_cached("SELECT zone FROM calendars WHERE id=?")?.query_row([calendar], |r| r.get(0))?);
    let Some(body) = Body::read(&json) else { return Ok(false) };
    let original = body.original_start_time.as_ref().and_then(|at| at.moment(&zone)).map(|at| key(&at));
    let (starts, ends) = match body.span(&zone) {
        // It only says which date doesn't happen.
        _ if body.status == "cancelled" => (0, 0),
        Some(span) => (rough(&span.start) - DAY, body.series(&span.start).ends(&span).saturating_add(DAY)),
        None => return Ok(false),
    };
    tx.prepare_cached("INSERT INTO events(calendar_id, google_id, series, original, body, starts, ends, google) VALUES(?,?,?,?,?,?,?,?)
        ON CONFLICT(calendar_id, google_id) DO UPDATE SET series=excluded.series, original=excluded.original, body=excluded.body, starts=excluded.starts, ends=excluded.ends, google=excluded.google")?
        .execute(params![calendar, body.id, body.recurring_event_id, original, json, starts, ends, google])?;
    Ok(true)
}

/// Whether Kite has a later version, because a change of yours went through while the list was on its way.
fn is_old_news(tx: &Transaction, calendar: i64, event: &Value) -> Result<bool> {
    let Some(updated) = event["updated"].as_str() else { return Ok(false) };
    let known: Option<Option<String>> = tx.prepare_cached("SELECT json_extract(coalesce(nullif(google, ''), body), '$.updated') FROM events WHERE calendar_id=? AND google_id=?")?
        .query_row(params![calendar, event["id"].as_str()], |r| r.get(0)).optional()?;
    // Google always writes these the same way, so they sort as text.
    Ok(known.flatten().is_some_and(|known| known.as_str() > updated))
}

/// Google's name for one date of a series.
pub(crate) fn instance(series: &str, at: &Moment) -> String {
    match at {
        Moment::Day(day) => format!("{series}_{}", day.strftime("%Y%m%d")),
        Moment::At(at, _) => format!("{series}_{}", at.with_time_zone(TimeZone::UTC).strftime("%Y%m%dT%H%M%SZ")),
    }
}

/// Time that is taken, as `Showing` writes it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Taken {
    pub title: String,
    pub start: String,
    pub end: String,
}

pub(crate) fn wall(at: &Moment) -> String {
    match at {
        Moment::Day(day) => day.to_string(),
        Moment::At(at, _) => at.strftime("%Y-%m-%dT%H:%M").to_string(),
    }
}

impl Row {
    fn takes_time(&self) -> bool {
        self.yours && self.body.transparency != "transparent" && self.body.answer() != "no"
    }

    /// One date of it, as the views draw it.
    fn showing(&self, Found { span, key, .. }: &Found, now: i64, today: Date) -> Showing {
        let place = self.body.location.trim();
        Showing {
            id: self.id,
            key: key.clone(),
            calendars: vec![self.calendar],
            title: self.body.title(),
            start: wall(&span.start),
            end: wall(&span.end),
            all_day: matches!(span.start, Moment::Day(_)),
            place: if place.starts_with("http") { String::new() } else { place.lines().next().unwrap_or_default().chars().take(200).collect() },
            answer: self.body.answer(),
            repeats: !self.body.recurrence.is_empty() || self.body.recurring_event_id.is_some(),
            unsure: self.unsure,
            past: match &span.end {
                Moment::Day(end) => *end <= today,
                Moment::At(end, _) => end.timestamp().as_millisecond() <= now,
            },
            yours: self.yours && event_changes::owner(&self.body).is_none(),
            waiting: self.waiting,
        }
    }
}

impl Store {
    /// Replaces the list of an account's calendars. Which ones you show stays as it was. Returns whether it looks any different.
    pub fn set_calendars(&self, account: i64, listed: &[Listed]) -> Result<bool> {
        // Every account has a main one. Without it the list is broken, and following it would delete everything.
        if !listed.iter().any(|c| c.primary && !c.deleted && !c.id.is_empty()) {
            return Err(Error::BadResponse("the list of calendars is incomplete".into()));
        }
        let before = self.calendars()?;
        self.write(|tx| {
            let mut kept = vec![];
            for c in listed.iter().filter(|c| !c.deleted && !c.id.is_empty()) {
                let name = c.summary_override.as_ref().unwrap_or(&c.summary);
                kept.push(tx.query_row("INSERT INTO calendars(account_id, google_id, name, tone, access, main, shown, zone, reminders) VALUES(?,?,?,?,?,?,?,?,?)
                    ON CONFLICT(account_id, google_id) DO UPDATE SET name=excluded.name, tone=excluded.tone, access=excluded.access, main=excluded.main, zone=excluded.zone, reminders=excluded.reminders
                    RETURNING id",
                    params![account, c.id, name, label_tone(c.background_color.as_deref()), c.access_role, c.primary, c.selected || c.primary, c.time_zone, c.default_reminders.to_string()],
                    |r| r.get::<_, i64>(0))?);
            }
            let known: Vec<i64> = tx.prepare("SELECT id FROM calendars WHERE account_id=?")?.query_map([account], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for gone in known.iter().filter(|id| !kept.contains(id)) {
                tx.execute("DELETE FROM events WHERE calendar_id=?", [gone])?;
                tx.execute("DELETE FROM event_changes WHERE calendar_id=?", [gone])?;
                tx.execute("DELETE FROM calendars WHERE id=?", [gone])?;
            }
            Ok(())
        })?;
        Ok(self.calendars()? != before)
    }

    /// An account's calendars, and what to ask Google about each.
    pub fn calendar_places(&self, account: i64) -> Result<Vec<Place>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id, google_id, name, sync_token FROM calendars WHERE account_id=? ORDER BY main DESC, shown DESC, id")?;
        let rows = query.query_map([account], |r| Ok(Place { id: r.get(0)?, google_id: r.get(1)?, name: r.get(2)?, since: r.get(3)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remembers how far a calendar was read. After reading all of it, also forgets what wasn't there: returns whether that was anything.
    pub fn finish_calendar(&self, id: i64, since: &str, everything: Option<&HashSet<String>>) -> Result<bool> {
        self.write(|tx| {
            let mut gone = vec![];
            if let Some(everything) = everything {
                let known: Vec<(i64, String)> = tx.prepare("SELECT id, google_id FROM events WHERE calendar_id=?")?.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                for (row, event) in known.into_iter().filter(|(_, event)| !everything.contains(event)) {
                    let series: Option<String> = tx.query_row("SELECT series FROM events WHERE id=?", [row], |r| r.get(0)).optional()?.flatten();
                    if is_moving(tx, id, &event)? {
                        continue;
                    }
                    if is_waiting(tx, id, &event, series.as_deref())? {
                        set_google(tx, id, &event, None)?;
                    } else {
                        gone.push(row);
                    }
                }
            }
            for row in &gone {
                tx.prepare_cached("DELETE FROM events WHERE id=?")?.execute([row])?;
            }
            tx.execute("UPDATE calendars SET sync_token=? WHERE id=?", params![since, id])?;
            Ok(!gone.is_empty())
        })
    }

    /// By account, your own first.
    pub fn calendars(&self) -> Result<Vec<Calendar>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id, account_id, name, tone, access IN ('owner', 'writer'), shown FROM calendars
            ORDER BY account_id, main DESC, access IN ('owner', 'writer') DESC, name COLLATE NOCASE, id")?;
        let rows = query.query_map([], |r| Ok(Calendar { id: r.get(0)?, account_id: r.get(1)?, name: r.get(2)?, tone: r.get(3)?, yours: r.get(4)?, shown: r.get(5)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn show_calendar(&self, id: i64, shown: bool) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE calendars SET shown=? WHERE id=?", params![shown, id]).map(|_| ())?))
    }

    /// Stores events as Google describes them, and forgets the ones it says are gone. Returns how many Kite couldn't read.
    /// What you changed meanwhile stays on top.
    pub fn save_events(&self, calendar: i64, events: &[Value]) -> Result<usize> {
        self.write(|tx| {
            let mut unread = 0;
            for event in events {
                let Some(body) = Body::read(&event.to_string()).filter(|b| !b.id.is_empty()) else {
                    unread += 1;
                    continue;
                };
                // Where you work that day isn't something you go to.
                if body.event_type == "workingLocation" || is_moving(tx, calendar, &body.id)? || is_old_news(tx, calendar, event)? {
                    continue;
                }
                let gone = body.status == "cancelled" && body.recurring_event_id.is_none();
                if is_waiting(tx, calendar, &body.id, body.recurring_event_id.as_deref())? {
                    set_google(tx, calendar, &body.id, (!gone).then_some(event))?;
                } else if gone {
                    tx.prepare_cached("DELETE FROM events WHERE calendar_id=?1 AND (google_id=?2 OR series=?2)")?.execute(params![calendar, body.id])?;
                } else if !write_event(tx, calendar, event, None)? {
                    unread += 1;
                }
            }
            Ok(unread)
        })
    }

    /// Everything on the calendars you show, from one day up to and including another, in order.
    pub fn agenda(&self, from: Date, to: Date, now: i64) -> Result<Vec<Showing>> {
        self.agenda_in(from, to, now, &TimeZone::system())
    }

    fn agenda_in(&self, from: Date, to: Date, now: i64, here: &TimeZone) -> Result<Vec<Showing>> {
        let (rows, found) = self.find(from, to, here)?;
        let today = Timestamp::from_millisecond(now).map(|t| t.to_zoned_datetime(here.clone()).date()).unwrap_or(from);
        let mut shown: Vec<Showing> = vec![];
        let mut known: HashMap<(&str, String), usize> = HashMap::new();
        for f in &found {
            let row = &rows[f.row];
            let start = wall(&f.span.start);
            // The same meeting on several of your calendars.
            if !row.body.uid.is_empty() {
                if let Some(at) = known.get(&(row.body.uid.as_str(), start.clone())) {
                    if !shown[*at].calendars.contains(&row.calendar) {
                        shown[*at].calendars.push(row.calendar);
                    }
                    continue;
                }
                known.insert((&row.body.uid, start), shown.len());
            }
            shown.push(row.showing(f, now, today));
        }
        // Whole days first, then by time, then the longer one.
        shown.sort_by(|a, b| (&a.start[..10], !a.all_day, &a.start).cmp(&(&b.start[..10], !b.all_day, &b.start)).then_with(|| b.end.cmp(&a.end)).then_with(|| a.title.cmp(&b.title)));
        Ok(shown)
    }

    /// How many events each day has, leaving out the ones you declined.
    pub fn busy_days(&self, from: Date, to: Date) -> Result<BTreeMap<String, u32>> {
        self.busy_days_in(from, to, &TimeZone::system())
    }

    fn busy_days_in(&self, from: Date, to: Date, here: &TimeZone) -> Result<BTreeMap<String, u32>> {
        let (rows, found) = self.find(from, to, here)?;
        let mut days: BTreeMap<Date, u32> = BTreeMap::new();
        let mut known = HashSet::new();
        for f in &found {
            let body = &rows[f.row].body;
            if body.answer() == "no" || (!body.uid.is_empty() && !known.insert((body.uid.as_str(), rough(&f.span.start)))) {
                continue;
            }
            let (first, last) = f.span.days();
            for day in first.max(from).series(1.day()).take_while(|d| *d <= last.min(to)) {
                *days.entry(day).or_default() += 1;
            }
        }
        Ok(days.into_iter().map(|(day, n)| (day.to_string(), n)).collect())
    }

    /// The events that touch these days, with their times in the zone `here`.
    pub(crate) fn find(&self, from: Date, to: Date, here: &TimeZone) -> Result<(Vec<Row>, Vec<Found>)> {
        let db = self.read();
        let calendars: Vec<(i64, TimeZone, bool)> = db.prepare_cached("SELECT id, zone, access IN ('owner', 'writer') FROM calendars WHERE shown
            ORDER BY access IN ('owner', 'writer') DESC, main DESC, account_id, id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().map(|(id, zone, yours)| (id, zone_named(zone), yours)).collect();
        let mut events = db.prepare_cached("SELECT id, google_id, body, google IS NOT NULL FROM events WHERE calendar_id=? AND ends>=? AND starts<=?")?;
        let mut changed = db.prepare_cached("SELECT original FROM events WHERE calendar_id=? AND series=? AND original IS NOT NULL")?;
        let (mut rows, mut found) = (vec![], vec![]);
        for (calendar, zone, yours) in calendars {
            let these = events.query_map(params![calendar, midnight(from), midnight(to) + DAY], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?)))?;
            for event in these {
                let (id, google_id, json, waiting) = event?;
                let Some((body, first)) = Body::read(&json).and_then(|b| b.span(&zone).map(|span| (b, span))) else { continue };
                let mut row = Row { id, calendar, google_id, body, unsure: false, yours, waiting };
                let spans = if row.body.recurrence.is_empty() {
                    vec![first]
                } else {
                    let series = row.body.series(&first.start);
                    row.unsure = series.unsure;
                    let mut spans = series.dates(&first, from, to);
                    if !spans.is_empty() {
                        let replaced: HashSet<String> = changed.query_map(params![calendar, row.google_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                        spans.retain(|s| !replaced.contains(&key(&s.start)));
                    }
                    spans
                };
                for span in spans {
                    // Named by its date in the series, before turning to your own clock.
                    let key = key(&span.start);
                    let span = span.seen_from(here);
                    let (first, last) = span.days();
                    if first <= to && last >= from {
                        found.push(Found { row: rows.len(), span, key });
                    }
                }
                rows.push(row);
            }
        }
        Ok((rows, found))
    }

    /// When you can't be somewhere else, for offering your free times: on your own calendars that are shown,
    /// without what you declined and what Google counts as free, which whole days are unless you say otherwise.
    pub fn busy_times(&self, from: Date, to: Date) -> Result<Vec<Taken>> {
        self.busy_times_in(from, to, &TimeZone::system())
    }

    fn busy_times_in(&self, from: Date, to: Date, here: &TimeZone) -> Result<Vec<Taken>> {
        let (rows, found) = self.find(from, to, here)?;
        Ok(found.iter().filter(|f| rows[f.row].takes_time())
            .map(|f| Taken { title: rows[f.row].body.title(), start: wall(&f.span.start), end: wall(&f.span.end) }).collect())
    }

    /// The same, but only on these calendars.
    pub fn busy_on(&self, calendars: &HashSet<i64>, from: Date, to: Date) -> Result<Vec<Taken>> {
        let (rows, found) = self.find(from, to, &TimeZone::system())?;
        Ok(found.iter().filter(|f| rows[f.row].takes_time() && calendars.contains(&rows[f.row].calendar))
            .map(|f| Taken { title: rows[f.row].body.title(), start: wall(&f.span.start), end: wall(&f.span.end) }).collect())
    }

    /// Whose event it is. `None` if it is gone.
    pub fn event_account(&self, id: i64) -> Result<Option<i64>> {
        Ok(self.read().query_row("SELECT account_id FROM events JOIN calendars c ON c.id=calendar_id WHERE events.id=?", [id], |r| r.get(0)).optional()?)
    }

    /// What else takes up your time during `span`. Another whole day counts only against a whole day.
    pub(crate) fn busy(&self, span: &Span, except: &str, here: &TimeZone) -> Result<Vec<(Body, Span)>> {
        let whole = matches!(span.start, Moment::Day(_));
        let turned = Span { start: span.start.clone(), end: span.end.clone() }.seen_from(here);
        let (from, to) = turned.days();
        let (rows, found) = self.find(from, to, here)?;
        let mut known = HashSet::new();
        let overlaps = |other: &Span| match (&other.start, &other.end, &turned.start, &turned.end) {
            (Moment::At(a, _), Moment::At(b, _), Moment::At(c, _), Moment::At(d, _)) => a.timestamp() < d.timestamp() && b.timestamp() > c.timestamp(),
            _ => whole,
        };
        let mut busy: Vec<(Body, Span)> = found.into_iter().filter(|f| {
            let row = &rows[f.row];
            row.takes_time() && row.body.uid != except && overlaps(&f.span) && known.insert((row.body.uid.clone(), key(&f.span.start)))
        }).map(|f| (rows[f.row].body.clone(), f.span)).collect();
        busy.sort_by_key(|(_, span)| rough(&span.start));
        Ok(busy)
    }

    /// What is left of today, without what you declined. `None` if no calendar is connected.
    pub fn coming_up(&self, now: i64) -> Result<Option<Vec<Coming>>> {
        self.coming_up_in(now, &TimeZone::system())
    }

    fn coming_up_in(&self, now: i64, here: &TimeZone) -> Result<Option<Vec<Coming>>> {
        let calendars = self.calendars()?;
        if calendars.is_empty() {
            return Ok(None);
        }
        let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(here.clone()).date();
        let mut coming = vec![];
        for event in self.agenda_in(today, today, now, here)?.into_iter().filter(|e| !e.past && e.answer != "no") {
            let tone = calendars.iter().find(|c| c.id == event.calendars[0]).map(|c| c.tone.clone()).unwrap_or_default();
            let details = self.event_details(event.id, &event.key, now)?.map(|d| d.event);
            let (join, service) = details.filter(|d| d.state != "Cancelled").map(|d| (d.join, d.service)).unwrap_or_default();
            coming.push(Coming { event, tone, join, service });
        }
        Ok(Some(coming))
    }

    /// What takes up your time today, by the same rules as `busy_times`, in order. Whole days aren't in it, because they leave no time to plan around.
    pub fn day_plan(&self, now: i64) -> Result<Vec<Planned>> {
        self.day_plan_in(now, &TimeZone::system())
    }

    fn day_plan_in(&self, now: i64, here: &TimeZone) -> Result<Vec<Planned>> {
        let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(here.clone()).date();
        let calendars = self.calendars()?;
        let (rows, found) = self.find(today, today, here)?;
        let mut known = HashSet::new();
        let mut planned = vec![];
        for f in &found {
            let row = &rows[f.row];
            let whole = matches!(f.span.start, Moment::Day(_));
            if whole || !row.takes_time() || (!row.body.uid.is_empty() && !known.insert((row.body.uid.as_str(), rough(&f.span.start)))) {
                continue;
            }
            let tone = calendars.iter().find(|c| c.id == row.calendar).map(|c| c.tone.clone()).unwrap_or_default();
            planned.push(Planned { event: row.showing(f, now, today), tone, block: row.body.is_block() });
        }
        planned.sort_by(|a, b| (&a.event.start, &a.event.end).cmp(&(&b.event.start, &b.event.end)));
        Ok(planned)
    }

    /// Everything about one date of an event. `None` if it is gone.
    pub fn event_details(&self, id: i64, date: &str, now: i64) -> Result<Option<Details>> {
        let here = TimeZone::system();
        let db = self.read();
        type Known = (String, i64, Option<String>, bool, bool, i64);
        let known: Option<Known> = db.query_row("SELECT body, calendar_id, zone, access IN ('owner', 'writer'), google IS NOT NULL, account_id FROM events JOIN calendars c ON c.id=calendar_id WHERE events.id=?", [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional()?;
        let Some((json, calendar, zone, yours, waiting, account)) = known else { return Ok(None) };
        let zone = zone_named(zone);
        let Some((body, first)) = Body::read(&json).and_then(|b| b.span(&zone).map(|s| (b, s))) else { return Ok(None) };
        let series = body.series(&first.start);
        let start = match &first.start {
            Moment::Day(_) => date.parse().ok().map(Moment::Day),
            Moment::At(at, _) => date.parse().ok().and_then(|ms| Timestamp::from_millisecond(ms).ok()).map(|t| Moment::At(t.to_zoned_datetime(at.time_zone().clone()), String::new())),
        };
        let start = start.unwrap_or(first.start.clone());
        let end = after(&start, &first).unwrap_or(first.end.clone());
        // Changed dates don't carry the rule, so it comes from the series.
        let rule = match &body.recurring_event_id {
            Some(series) => db.query_row("SELECT body FROM events WHERE calendar_id=? AND google_id=?", params![calendar, series], |r| r.get::<_, String>(0)).optional()?.and_then(|json| Body::read(&json)).map(|b| b.recurrence),
            None => Some(body.recurrence.clone()),
        };
        let calendars = if body.uid.is_empty() {
            vec![db.query_row("SELECT name FROM calendars WHERE id=?", [calendar], |r| r.get(0))?]
        } else {
            let mut query = db.prepare_cached("SELECT DISTINCT c.name FROM events e JOIN calendars c ON c.id=e.calendar_id WHERE c.shown AND e.google_id=(SELECT google_id FROM events WHERE id=?1)
                AND json_extract(e.body, '$.iCalUID')=?2 ORDER BY c.id=?3 DESC, c.id")?;
            let names: Vec<String> = query.query_map(params![id, body.uid, calendar], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            names
        };
        drop(db);
        let email = self.event_email(account, body.recurring_event_id.as_deref().unwrap_or(&body.id))?;
        let answer = if body.organizer.me { "" } else { body.answer() };
        Ok(Some(Details {
            event: describe(&body, &Span { start, end }, rule.unwrap_or_default(), now, &here),
            calendars,
            url: body.html_link.filter(|u| u.starts_with("https://")),
            yours,
            answer,
            email,
            unsure: series.unsure,
            waiting,
        }))
    }
}

impl Span {
    fn seen_from(self, here: &TimeZone) -> Self {
        let turn = |at| match at {
            Moment::At(at, note) => Moment::At(at.with_time_zone(here.clone()), note),
            day => day,
        };
        Self { start: turn(self.start), end: turn(self.end) }
    }

    /// The first and last day it touches. Something that ends at midnight isn't on the day that begins then.
    fn days(&self) -> (Date, Date) {
        let first = day_of(&self.start);
        let last = match &self.end {
            Moment::Day(end) => end.yesterday().unwrap_or(*end),
            Moment::At(end, _) if end.time() == jiff::civil::Time::midnight() => end.date().yesterday().unwrap_or(end.date()),
            Moment::At(end, _) => end.date(),
        };
        (first, last.max(first))
    }
}

/// The same card as an invitation gets.
pub(crate) fn describe(body: &Body, span: &Span, rule: Vec<String>, now: i64, here: &TimeZone) -> Event {
    let note = |at: &ZonedDateTime| match at.time_zone().iana_name() {
        Some(name) if at.with_time_zone(here.clone()).datetime() != at.datetime() => {
            format!("{} in {}", at.strftime("%-I:%M %p"), name.rsplit('/').next().unwrap_or(name).replace('_', " "))
        }
        _ => String::new(),
    };
    let start = match &span.start {
        Moment::At(at, _) => Moment::At(at.with_time_zone(here.clone()), note(at)),
        day => day.clone(),
    };
    let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(here.clone());
    let (day, time, there, past) = calendar::when(&start, Some(&span.end), &today, here);
    let link: Option<Link> = [body.hangout_link.as_deref().unwrap_or_default(), &body.location, &body.description].iter().find_map(|text| meeting_in(text));
    let place = body.location.trim();
    let name = |p: &Person| if p.display_name.trim().is_empty() { p.email.clone() } else { p.display_name.trim().chars().take(100).collect() };
    let answer = |p: &Person| match p.response_status.as_str() {
        "accepted" => "yes",
        "declined" => "no",
        "tentative" => "maybe",
        _ => "",
    };
    let first = day_of(&start);
    Event {
        title: body.title(),
        month: first.strftime("%b").to_string(),
        date: first.day(),
        day, time, there, past,
        end: match &span.end {
            Moment::At(at, note) => wall(&Moment::At(at.with_time_zone(here.clone()), note.clone())),
            end => wall(end),
        },
        start: wall(&start),
        repeats: rule.iter().find_map(|r| r.strip_prefix("RRULE:")).map(calendar::repeats).unwrap_or_default(),
        place: if place.starts_with("http") { String::new() } else { place.replace('\n', ", ").chars().take(200).collect() },
        notes: calendar::notes(&body.description),
        organizer: if body.organizer.me || body.attendees.is_empty() { String::new() } else { name(&body.organizer) },
        guests: body.attendees.iter().filter(|p| !p.resource).take(200).map(|p| Guest { name: name(p), answer: answer(p) }).collect(),
        service: link.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        join: link.map(|l| l.url),
        state: "",
        more: 0,
        about: About::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Dec 29, 2026, noon in Singapore.
    const NOW: i64 = 1_798_516_800_000;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.sqlite3")).unwrap();
        for email in ["me@x.test", "me@y.test"] {
            store.add_account(email).unwrap();
        }
        let list = |name: &str, access: &str| Listed { id: name.into(), summary: name.into(), access_role: access.into(), primary: access == "owner", selected: true, time_zone: Some("Asia/Singapore".into()), ..Listed::default() };
        store.set_calendars(1, &[list("Mine", "owner"), list("Holidays", "reader")]).unwrap();
        store.set_calendars(2, &[list("Work", "owner")]).unwrap();
        (dir, store)
    }

    fn at(time: &str, zone: &str) -> Value {
        json!({"dateTime": time, "timeZone": zone})
    }

    fn timed(id: &str, start: &str, end: &str, zone: &str, more: Value) -> Value {
        let mut event = json!({"id": id, "iCalUID": format!("{id}@google.com"), "status": "confirmed", "summary": id, "start": at(start, zone), "end": at(end, zone)});
        event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        event
    }

    /// `12-29T10:00 to 11:00 name`
    fn agenda(store: &Store, from: &str, to: &str) -> Vec<String> {
        let here = TimeZone::get("Asia/Singapore").unwrap();
        store.agenda_in(from.parse().unwrap(), to.parse().unwrap(), NOW, &here).unwrap().iter().map(|e| format!("{} to {} {}", &e.start[5..], &e.end[5..], e.title)).collect()
    }

    #[test]
    fn repeats_keep_the_time_where_they_were_made() {
        let (_dir, store) = store();
        // 9 AM in New York is 9 PM in Singapore in summer, and 10 PM in winter. The clocks change on March 14, 2027.
        store.save_events(1, &[timed("call", "2026-12-28T09:00:00-05:00", "2026-12-28T10:30:00-05:00", "America/New_York", json!({"recurrence": ["RRULE:FREQ=WEEKLY"]}))]).unwrap();
        assert_eq!(agenda(&store, "2027-03-08", "2027-03-15"), ["03-08T22:00 to 03-08T23:30 call", "03-15T21:00 to 03-15T22:30 call"]);
        // Late enough there to be the next day here.
        store.save_events(1, &[timed("late", "2027-01-05T20:00:00-05:00", "2027-01-05T21:00:00-05:00", "America/New_York", json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]}))]).unwrap();
        assert_eq!(agenda(&store, "2027-01-13", "2027-01-13"), ["01-13T09:00 to 01-13T10:00 late"]);
        // 2:30 AM doesn't exist on the day the clocks change. The event still happens, once.
        store.save_events(1, &[timed("night", "2027-03-13T02:30:00-05:00", "2027-03-13T03:00:00-05:00", "America/New_York", json!({"recurrence": ["RRULE:FREQ=DAILY;COUNT=3"]}))]).unwrap();
        let nights: Vec<String> = agenda(&store, "2027-03-13", "2027-03-16").into_iter().filter(|e| e.ends_with("night")).collect();
        assert_eq!(nights, ["03-13T15:30 to 03-13T16:00 night", "03-14T15:30 to 03-14T16:00 night", "03-15T14:30 to 03-15T15:00 night"]);
    }

    #[test]
    fn what_is_left_of_today() {
        let here = TimeZone::get("Asia/Singapore").unwrap();
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(Store::open(&empty.path().join("t.sqlite3")).unwrap().coming_up_in(NOW, &here).unwrap(), None, "nothing is connected");
        let (_dir, store) = store();
        assert_eq!(store.coming_up_in(NOW, &here).unwrap(), Some(vec![]));
        let zone = "Asia/Singapore";
        let day = |id: &str, from: u32, to: u32, more| timed(id, &format!("2026-12-29T{from:02}:00:00+08:00"), &format!("2026-12-29T{to:02}:00:00+08:00"), zone, more);
        store.save_events(1, &[
            day("over", 9, 12, json!({})),
            day("running", 11, 13, json!({"location": "https://zoom.us/j/123456789"})),
            day("later", 15, 16, json!({"hangoutLink": "https://meet.google.com/abc-defg-hij"})),
            day("declined", 17, 18, json!({"attendees": [{"email": "me@x.test", "self": true, "responseStatus": "declined"}]})),
            timed("tomorrow", "2026-12-30T10:00:00+08:00", "2026-12-30T11:00:00+08:00", zone, json!({})),
            json!({"id": "trip", "summary": "trip", "start": {"date": "2026-12-28"}, "end": {"date": "2026-12-30"}}),
        ]).unwrap();
        store.save_events(3, &[day("hidden", 20, 21, json!({}))]).unwrap();
        store.show_calendar(3, false).unwrap();
        let left: Vec<_> = store.coming_up_in(NOW, &here).unwrap().unwrap().into_iter().map(|c| (c.event.title, c.join, c.service, c.tone.is_empty())).collect();
        let row = |title: &str, join: Option<&str>, service: &str| (title.to_string(), join.map(String::from), service.to_string(), false);
        assert_eq!(left, [row("trip", None, ""), row("running", Some("https://zoom.us/j/123456789"), "Zoom meeting"), row("later", Some("https://meet.google.com/abc-defg-hij"), "Google Meet")]);
    }

    #[test]
    fn a_plan_has_what_takes_time_today_and_knows_your_blocks() {
        let here = TimeZone::get("Asia/Singapore").unwrap();
        let (_dir, store) = store();
        let day = |id: &str, from: u32, to: u32, more| timed(id, &format!("2026-12-29T{from:02}:00:00+08:00"), &format!("2026-12-29T{to:02}:00:00+08:00"), "Asia/Singapore", more);
        let mark = json!({"private": {"kiteBlock": "1"}});
        store.save_events(1, &[
            day("later", 15, 16, json!({})),
            day("over", 9, 10, json!({})),
            day("block", 12, 13, json!({"extendedProperties": mark})),
            day("with guests", 13, 14, json!({"extendedProperties": mark, "attendees": [{"email": "ann@x.test"}]})),
            day("somebody's", 14, 15, json!({"extendedProperties": {"private": {"other": "1"}, "shared": {"kiteBlock": "1"}}})),
            day("declined", 17, 18, json!({"attendees": [{"email": "me@x.test", "self": true, "responseStatus": "declined"}]})),
            json!({"id": "leave", "summary": "leave", "start": {"date": "2026-12-29"}, "end": {"date": "2026-12-30"}}),
        ]).unwrap();
        store.save_events(2, &[day("holiday", 8, 20, json!({}))]).unwrap();
        // On two calendars of yours, and once in the plan.
        store.save_events(3, &[day("later", 15, 16, json!({}))]).unwrap();
        let plan: Vec<_> = store.day_plan_in(NOW, &here).unwrap().into_iter().map(|p| (p.event.title, p.event.past, p.block)).collect();
        let row = |title: &str, past, block| (title.to_string(), past, block);
        assert_eq!(plan, [row("over", true, false), row("block", false, true), row("with guests", false, false), row("somebody's", false, false), row("later", false, false)]);
    }

    #[test]
    fn moved_cancelled_and_left_out_dates() {
        let (_dir, store) = store();
        let zone = "Asia/Singapore";
        store.save_events(1, &[
            timed("daily", "2026-12-28T10:00:00+08:00", "2026-12-28T10:30:00+08:00", zone, json!({"recurrence": ["EXDATE;TZID=Asia/Singapore:20261229T100000", "RRULE:FREQ=DAILY;UNTIL=20270102T020000Z"]})),
            // Moved from the 30th to the afternoon of the 31st, and renamed.
            timed("daily_1", "2026-12-31T15:00:00+08:00", "2026-12-31T16:00:00+08:00", zone, json!({"summary": "moved", "recurringEventId": "daily", "originalStartTime": {"dateTime": "2026-12-30T02:00:00Z"}})),
            json!({"id": "daily_2", "status": "cancelled", "recurringEventId": "daily", "originalStartTime": at("2027-01-01T10:00:00+08:00", zone)}),
        ]).unwrap();
        // The last moment of the rule is the start of the event on January 2, so that one still happens.
        let all = ["12-28T10:00 to 12-28T10:30 daily", "12-31T10:00 to 12-31T10:30 daily", "12-31T15:00 to 12-31T16:00 moved", "01-02T10:00 to 01-02T10:30 daily"];
        assert_eq!(agenda(&store, "2026-12-01", "2027-02-01"), all);
        assert_eq!(agenda(&store, "2026-12-31", "2026-12-31"), all[1..3]);
        // The changed date knows how the others repeat, and can be opened by its own name.
        let here = TimeZone::get(zone).unwrap();
        let moved = store.agenda_in("2026-12-31".parse().unwrap(), "2026-12-31".parse().unwrap(), NOW, &here).unwrap().remove(1);
        let details = store.event_details(moved.id, &moved.key, NOW).unwrap().unwrap();
        assert_eq!((details.event.title.as_str(), details.event.repeats.as_str(), details.yours), ("moved", "Every day until Jan 2, 2027", true));
        // Deleting the series takes its changed dates along.
        store.save_events(1, &[json!({"id": "daily", "status": "cancelled"})]).unwrap();
        assert!(agenda(&store, "2026-12-01", "2027-02-01").is_empty());
    }

    #[test]
    fn whole_days_and_long_events() {
        let (_dir, store) = store();
        let days = |id: &str, from: &str, to: &str, rule: &[&str]| json!({"id": id, "summary": id, "status": "confirmed", "start": {"date": from}, "end": {"date": to}, "recurrence": rule});
        store.save_events(1, &[
            days("trip", "2026-12-30", "2027-01-03", &[]),
            days("birthday", "2024-02-29", "2024-03-01", &["RRULE:FREQ=YEARLY"]),
            days("rent", "2026-10-31", "2026-11-01", &["RRULE:FREQ=MONTHLY;BYMONTHDAY=-1", "RDATE;VALUE=DATE:20270110"]),
            timed("party", "2026-12-31T22:00:00+08:00", "2027-01-01T02:00:00+08:00", "Asia/Singapore", json!({})),
            timed("until midnight", "2027-01-02T22:00:00+08:00", "2027-01-03T00:00:00+08:00", "Asia/Singapore", json!({})),
        ]).unwrap();
        assert_eq!(agenda(&store, "2026-12-29", "2026-12-29"), [""; 0]);
        assert_eq!(agenda(&store, "2027-01-01", "2027-01-01"), ["12-30 to 01-03 trip", "12-31T22:00 to 01-01T02:00 party"]);
        assert_eq!(agenda(&store, "2027-01-03", "2027-01-03"), [""; 0], "ends don't count");
        assert_eq!(agenda(&store, "2027-01-04", "2027-02-28"), ["01-10 to 01-11 rent", "01-31 to 02-01 rent", "02-28 to 03-01 rent"]);
        assert_eq!(agenda(&store, "2028-02-29", "2028-02-29"), ["02-29 to 03-01 birthday", "02-29 to 03-01 rent"]);
        let busy = store.busy_days_in("2026-12-29".parse().unwrap(), "2027-01-02".parse().unwrap(), &TimeZone::get("Asia/Singapore").unwrap()).unwrap();
        assert_eq!(busy.into_iter().collect::<Vec<_>>(), [("2026-12-30".into(), 1), ("2026-12-31".into(), 3), ("2027-01-01".into(), 2), ("2027-01-02".into(), 2)]);
    }

    #[test]
    fn only_what_takes_your_time_is_busy() {
        let (_dir, store) = store();
        let on = |id: &str, more: Value| timed(id, "2026-12-29T10:00:00+08:00", "2026-12-29T11:00:00+08:00", "Asia/Singapore", more);
        let me = |answer: &str| json!({"attendees": [{"email": "me@x.test", "self": true, "responseStatus": answer}]});
        store.save_events(1, &[on("asked", me("needsAction")), on("declined", me("declined")), on("free", json!({"transparency": "transparent"})),
            timed("late", "2026-12-29T23:00:00+08:00", "2026-12-30T01:00:00+08:00", "Asia/Singapore", json!({})),
            json!({"id": "leave", "status": "confirmed", "summary": "leave", "start": {"date": "2026-12-30"}, "end": {"date": "2026-12-31"}})]).unwrap();
        let busy = |day: &str| store.busy_times_in(day.parse().unwrap(), day.parse().unwrap(), &TimeZone::get("Asia/Tokyo").unwrap()).unwrap().into_iter().map(|t| format!("{} {} {}", t.title, t.start, t.end)).collect::<Vec<_>>();
        assert_eq!(busy("2026-12-29"), ["asked 2026-12-29T11:00 2026-12-29T12:00"]);
        let mut next = busy("2026-12-30");
        next.sort();
        assert_eq!(next, ["late 2026-12-30T00:00 2026-12-30T02:00", "leave 2026-12-30 2026-12-31"]);
        store.show_calendar(1, false).unwrap();
        assert!(busy("2026-12-29").is_empty());
    }

    #[test]
    fn one_meeting_on_two_calendars_shows_once() {
        let (_dir, store) = store();
        let meeting = |more: Value| timed("review", "2026-12-29T10:00:00+08:00", "2026-12-29T11:00:00+08:00", "Asia/Singapore", more);
        store.save_events(1, &[meeting(json!({}))]).unwrap();
        store.save_events(3, &[meeting(json!({"attendees": [{"self": true, "responseStatus": "declined"}]}))]).unwrap();
        let on = |s: &Store| s.agenda_in("2026-12-29".parse().unwrap(), "2026-12-29".parse().unwrap(), NOW, &TimeZone::get("Asia/Singapore").unwrap()).unwrap().into_iter().map(|e| (e.calendars, e.answer)).collect::<Vec<_>>();
        assert_eq!(on(&store), [(vec![1, 3], "")]);
        store.show_calendar(1, false).unwrap();
        assert_eq!(on(&store), [(vec![3], "no")]);
        // Listing them again keeps what you hid, and forgets what is gone.
        let other = Listed { id: "Other".into(), summary: "Other".into(), access_role: "owner".into(), primary: true, selected: true, ..Listed::default() };
        assert!(store.set_calendars(2, std::slice::from_ref(&other)).unwrap());
        assert!(!store.set_calendars(2, &[other]).unwrap(), "the same again changes nothing");
        assert!(store.set_calendars(2, &[]).is_err(), "an empty list can't be right");
        assert!(on(&store).is_empty());
        assert_eq!(store.calendars().unwrap().iter().map(|c| (c.name.as_str(), c.yours, c.shown)).collect::<Vec<_>>(), [("Mine", true, false), ("Holidays", false, true), ("Other", true, true)]);
    }

    #[test]
    fn odd_events_are_shown_or_counted_but_never_guessed() {
        let (_dir, store) = store();
        let unread = store.save_events(1, &[
            timed("hourly", "2026-12-29T10:00:00+08:00", "2026-12-29T10:05:00+08:00", "Asia/Singapore", json!({"recurrence": ["RRULE:FREQ=HOURLY"]})),
            timed("backwards", "2026-12-29T12:00:00+08:00", "2026-12-29T11:00:00+08:00", "Nowhere/Land", json!({"summary": "  ", "location": "https://x.test/room"})),
            json!({"id": "no time", "status": "confirmed"}),
            json!({"status": "confirmed"}),
            json!({"id": "wrong", "start": 7}),
        ]).unwrap();
        assert_eq!(unread, 3);
        let day: Date = "2026-12-29".parse().unwrap();
        let shown = store.agenda_in(day, day, NOW, &TimeZone::get("Asia/Singapore").unwrap()).unwrap();
        assert_eq!(shown.iter().map(|e| (e.title.as_str(), e.end.as_str(), e.unsure)).collect::<Vec<_>>(), [("hourly", "2026-12-29T10:05", true), ("Busy", "2026-12-29T12:00", false)]);
        assert!(shown[1].place.is_empty());
        store.remove_account(1).unwrap();
        assert!(store.agenda(day, day, NOW).unwrap().is_empty());
        assert!(store.event_details(1, "", NOW).unwrap().is_none());
    }
}
