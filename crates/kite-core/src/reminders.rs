//! When to remind you of an event, at the times you set in Google Calendar.
//!
//! A reminder is due once its time has come, until the event ends. So one that passed while the Mac slept is shown on waking,
//! once, and one for something that is over isn't shown at all.

use crate::agenda::{describe, key, Body, Found, Span};
use crate::calendar::Moment;
use crate::store::Store;
use crate::Result;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

pub(crate) const SCHEMA: &str = "
-- The latest reminder you have had for each date of an event, and when that date starts, in milliseconds.
CREATE TABLE reminded(event TEXT NOT NULL, starts INTEGER NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(event, starts));
PRAGMA user_version = 11;
";

const MINUTE: i64 = 60_000;
/// Google allows four weeks at most.
const LONGEST: i32 = 28;

/// Google's settings for one event, or for a calendar.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Settings {
    use_default: bool,
    overrides: Vec<Way>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Way {
    /// `popup`, or `email`, which Google sends itself.
    method: String,
    minutes: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reminder {
    pub title: String,
    /// `Today, 10:00 – 11:00 AM · Room 4`
    pub about: String,
    /// The day it is on, such as `2026-12-29`.
    pub day: String,
    /// The address of its video meeting.
    pub join: Option<String>,
}

fn at(moment: &Moment, here: &TimeZone) -> i64 {
    match moment {
        Moment::Day(day) => day.to_zoned_datetime(here.clone()).map_or(0, |z| z.timestamp().as_millisecond()),
        Moment::At(at, _) => at.timestamp().as_millisecond(),
    }
}

impl Store {
    pub fn reminders_on(&self) -> Result<bool> {
        Ok(self.setting("reminders")?.as_deref() != Some("off"))
    }

    /// Those from while they were off don't come later.
    pub fn set_reminders(&self, on: bool, now: i64) -> Result<()> {
        self.set_setting("reminders_since", &now.to_string())?;
        self.set_setting("reminders", if on { "on" } else { "off" })
    }

    /// The reminders to show now, and when to ask again at the latest. Each is returned only once, even if Kite stops right after.
    pub fn due_reminders(&self, now: i64) -> Result<(Vec<Reminder>, Option<i64>)> {
        self.due_reminders_in(now, &TimeZone::system())
    }

    fn due_reminders_in(&self, now: i64, here: &TimeZone) -> Result<(Vec<Reminder>, Option<i64>)> {
        if !self.reminders_on()? {
            return Ok((vec![], None));
        }
        let Some(since) = self.setting("reminders_since")?.and_then(|s| s.parse::<i64>().ok()) else {
            // The first time ever. Whatever was due before isn't news.
            self.set_setting("reminders_since", &now.to_string())?;
            return Ok((vec![], None));
        };
        let usual: HashMap<i64, Vec<Way>> = {
            let db = self.read();
            let mut query = db.prepare_cached("SELECT id, reminders FROM calendars")?;
            let rows = query.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter().map(|(id, json)| (id, json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())).collect()
        };
        let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(here.clone()).date();
        let (rows, found) = self.find(today, today.checked_add(LONGEST.days()).unwrap_or(today), here)?;

        let mut next: Option<i64> = None;
        // The same meeting on several calendars reminds you once.
        let mut due: BTreeMap<(i64, String), (i64, &Body, &Span)> = BTreeMap::new();
        for Found { row, span, .. } in &found {
            let row = &rows[*row];
            let body = &row.body;
            let (starts, ends) = (at(&span.start, here), at(&span.end, here));
            // One you are just adding isn't at Google yet. It would remind you of what you are doing.
            let made = body.created.parse::<Timestamp>().map_or(0, |t| t.as_millisecond());
            if body.answer() == "no" || (made == 0 && row.waiting) || ends.max(starts + MINUTE) <= now {
                continue;
            }
            let ways = if body.reminders.use_default { usual.get(&row.calendar).map_or(&[][..], |w| w) } else { &body.reminders.overrides };
            for way in ways.iter().filter(|w| w.method == "popup") {
                let time = starts - way.minutes * MINUTE;
                if time > now {
                    next = Some(next.map_or(time, |n| n.min(time)));
                } else if time > since && time >= made {
                    let name = if body.uid.is_empty() { body.id.clone() } else { body.uid.clone() };
                    let known = due.entry((starts, name)).or_insert((time, body, span));
                    known.0 = known.0.max(time);
                }
            }
        }
        let mut show = vec![];
        self.write(|tx| {
            // Nothing lasts long enough to come back after this.
            tx.execute("DELETE FROM reminded WHERE starts<?", [now - 400 * 24 * 60 * MINUTE])?;
            for ((starts, event), (time, body, span)) in &due {
                let had: Option<i64> = tx.prepare_cached("SELECT at FROM reminded WHERE event=? AND starts=?")?.query_row(params![event, starts], |r| r.get(0)).optional()?;
                if had.is_some_and(|had| had >= *time) {
                    continue;
                }
                tx.prepare_cached("INSERT OR REPLACE INTO reminded VALUES(?,?,?)")?.execute(params![event, starts, time])?;
                show.push(remind(body, span, now, here));
            }
            Ok(())
        })?;
        Ok((show, next))
    }
}

fn remind(body: &Body, span: &Span, now: i64, here: &TimeZone) -> Reminder {
    let event = describe(body, span, vec![], now, here);
    let about = format!("{}, {}", event.day, event.time);
    Reminder {
        about: if event.place.is_empty() { about } else { format!("{about} · {}", event.place) },
        day: match &span.start {
            day @ Moment::Day(_) => key(day),
            Moment::At(at, _) => at.with_time_zone(here.clone()).date().to_string(),
        },
        title: event.title,
        join: event.join,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::Listed;
    use serde_json::{json, Value};

    /// Dec 29, 2026, noon in Singapore.
    const NOW: i64 = 1_798_516_800_000;

    #[test]
    fn reminds_once_at_googles_times() {
        let here = TimeZone::get("Asia/Singapore").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("kite.sqlite3")).unwrap();
        let account = store.add_account("me@x.test").unwrap();
        let calendar = |id: &str| Listed { id: id.into(), summary: id.into(), access_role: "owner".into(), primary: id == "mine", selected: true, default_reminders: json!([{"method": "popup", "minutes": 10}, {"method": "email", "minutes": 60}]), ..Listed::default() };
        store.set_calendars(account, &[calendar("mine"), calendar("team")]).unwrap();
        let id = |name: &str| store.calendars().unwrap().iter().find(|c| c.name == name).unwrap().id;
        let event = |id: &str, start: &str, end: &str, more: Value| {
            let at = |time: &str| if time.len() == 10 { json!({"date": time}) } else { json!({"dateTime": format!("{time}:00+08:00"), "timeZone": "Asia/Singapore"}) };
            let mut event = json!({"id": id, "iCalUID": id, "status": "confirmed", "summary": id, "start": at(start), "end": at(end), "created": "2026-12-01T00:00:00Z", "reminders": {"useDefault": true}});
            event.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
            event
        };
        let both = event("both", "2026-12-29T13:00", "2026-12-29T14:00", json!({"location": "Room 4", "hangoutLink": "https://meet.google.com/abc-defg-hij"}));
        store.save_events(id("mine"), &[
            both.clone(),
            event("daily", "2026-12-20T13:30", "2026-12-20T13:45", json!({"recurrence": ["RRULE:FREQ=DAILY"]})),
            event("twice", "2026-12-29T16:00", "2026-12-29T17:00", json!({"reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 180}, {"method": "popup", "minutes": 0}]}})),
            event("whole day", "2026-12-30", "2026-12-31", json!({"reminders": {"overrides": [{"method": "popup", "minutes": 480}]}})),
            event("never", "2026-12-29T13:00", "2026-12-29T14:00", json!({"reminders": {"useDefault": false}})),
            event("by email", "2026-12-29T13:00", "2026-12-29T14:00", json!({"reminders": {"overrides": [{"method": "email", "minutes": 10}]}})),
            event("said no", "2026-12-29T13:00", "2026-12-29T14:00", json!({"attendees": [{"self": true, "responseStatus": "declined"}]})),
            event("made late", "2026-12-29T13:05", "2026-12-29T14:00", json!({"created": "2026-12-29T04:58:00Z"})),
            event("off", "2026-12-29T15:00", "2026-12-29T15:20", json!({})),
        ]).unwrap();
        store.save_events(id("team"), &[both]).unwrap();
        let minutes = |n: i64| NOW + n * MINUTE;
        let titles = |now: i64| store.due_reminders_in(now, &here).unwrap().0.into_iter().map(|r| r.title).collect::<Vec<_>>();

        assert!(titles(NOW - MINUTE).is_empty(), "the first time only notes the time");
        assert_eq!(store.due_reminders_in(NOW, &here).unwrap(), (vec![], Some(minutes(50))));
        assert_eq!(titles(minutes(49)), [""; 0]);
        let (due, next) = store.due_reminders_in(minutes(50), &here).unwrap();
        assert_eq!(due, [Reminder { title: "both".into(), about: "Today, 1:00 – 2:00 PM · Room 4".into(), day: "2026-12-29".into(), join: Some("https://meet.google.com/abc-defg-hij".into()) }]);
        assert_eq!(next, Some(minutes(55)));
        assert!(titles(minutes(50)).is_empty(), "never twice, even after a restart");

        // Asleep until 2 PM: the daily one is over by then, but not what is still to come.
        assert_eq!(titles(minutes(120)), ["twice"]);
        assert_eq!(titles(minutes(181)), ["off"], "started, but not over");
        assert_eq!(titles(minutes(240)), ["twice", "whole day"], "a second one for the same event, and one counted from midnight");

        // Moved to later, so it is news again.
        store.save_events(id("team"), &[event("both", "2026-12-29T18:00", "2026-12-29T19:00", json!({}))]).unwrap();
        assert_eq!(titles(minutes(355)), ["both"]);

        store.set_reminders(false, minutes(360)).unwrap();
        assert_eq!(store.due_reminders_in(minutes(1530), &here).unwrap(), (vec![], None));
        store.set_reminders(true, minutes(1531)).unwrap();
        assert!(titles(minutes(1532)).is_empty(), "nothing from while it was off");
        assert_eq!(titles(minutes(1530 + 1440)), ["daily"]);
    }
}
