//! Finds the event on your calendar that an email invites you to, so you can answer it there.
//!
//!   invite.ics --its ID--> event on that account's calendar --your answer--> `event_changes`
//!
//! Google puts invitations on your calendar by itself. Until it has, there is nothing to answer.

use crate::agenda::{day_of, describe, key, zone_named, Body, Span};
use crate::calendar::{self, About, Moment};
use crate::store::Store;
use crate::Result;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use rusqlite::params;
use serde::Serialize;

pub(crate) const SCHEMA: &str = "
CREATE INDEX events_by_uid ON events(json_extract(body, '$.iCalUID'));
PRAGMA user_version = 10;
";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: i64,
    pub key: String,
    /// The email is about all its dates, rather than one.
    pub all: bool,
    /// `yes`, `no`, `maybe`, or `none` if you haven't.
    pub answer: &'static str,
    pub owner: String,
    /// When it is now, if the email says something else.
    pub moved: Option<String>,
    /// What else you have then, such as `Dentist, 9 – 9:45 AM`. For one that repeats, at its next date.
    pub also: Vec<String>,
    /// When it is now, as in `Event`.
    pub start: String,
    pub end: String,
}

impl Store {
    /// `None` if it isn't on this account's calendars, is over, or nobody asked you.
    pub fn invitation(&self, account: i64, about: &About, now: i64) -> Result<Option<Invitation>> {
        self.invitation_in(account, about, now, &TimeZone::system())
    }

    fn invitation_in(&self, account: i64, about: &About, now: i64, here: &TimeZone) -> Result<Option<Invitation>> {
        if about.uid.is_empty() {
            return Ok(None);
        }
        struct Copy { id: i64, original: Option<String>, body: Body, zone: TimeZone }
        let mut copies = vec![];
        {
            let db = self.read();
            let mut query = db.prepare_cached("SELECT e.id, e.original, e.body, c.zone FROM events e JOIN calendars c ON c.id=e.calendar_id
                WHERE json_extract(e.body, '$.iCalUID')=? AND c.account_id=? AND c.access IN ('owner', 'writer') ORDER BY c.main DESC, c.id, e.series IS NOT NULL, e.id")?;
            let rows = query.query_map(params![about.uid, account], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?)))?;
            for row in rows {
                let (id, original, json, zone) = row?;
                if let Some(body) = Body::read(&json) {
                    copies.push(Copy { id, original, body, zone: zone_named(zone) });
                }
            }
        }
        // One date of a series that was changed is an event of its own. Cancelled ones are left as a mark, so they end the search.
        let exact = about.date.as_ref().and_then(|date| copies.iter().find(|c| c.original.as_ref() == Some(date)));
        let series = || copies.iter().find(|c| c.original.is_none());
        // You may have been invited to one date only.
        let only = || copies.first().filter(|_| about.date.is_none());
        let Some(copy) = exact.or_else(series).or_else(only) else { return Ok(None) };
        let body = &copy.body;
        if body.status == "cancelled" || body.answer().is_empty() {
            return Ok(None);
        }
        let Some(first) = body.span(&copy.zone) else { return Ok(None) };
        let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(here.clone());
        let over = |span: &Span| match &span.end {
            Moment::Day(end) => *end <= today.date(),
            Moment::At(end, _) => end.timestamp().as_millisecond() <= now,
        };
        let all = !body.recurrence.is_empty() && about.date.is_none();
        let (date, span) = if body.recurrence.is_empty() {
            (key(&first.start), first)
        } else {
            let from = today.date().max(day_of(&first.start));
            let far = from.checked_add(2.years()).unwrap_or(from);
            let mut dates = body.dates(&first, from, far);
            dates.sort_by_key(|s| key(&s.start).parse::<i64>().unwrap_or_default());
            let wanted = |s: &Span| about.date.as_ref().is_none_or(|date| key(&s.start) == *date);
            match dates.into_iter().find(|s| wanted(s) && !over(s)) {
                Some(span) => (key(&span.start), span),
                None => return Ok(None),
            }
        };
        if over(&span) {
            return Ok(None);
        }
        // A series is compared by its first date, which is the one the email gives.
        let as_sent = if all { body.span(&copy.zone).map(|s| key(&s.start)) } else { Some(key(&span.start)) };
        let in_words = |body: &Body, span: &Span| describe(body, span, vec![], now, here);
        let moved = about.start.is_some() && about.start != as_sent;
        let now_at = in_words(body, &span);
        Ok(Some(Invitation {
            id: copy.id, key: date, all,
            answer: body.answer(),
            owner: now_at.organizer.clone(),
            start: now_at.start.clone(),
            end: now_at.end.clone(),
            moved: moved.then(|| format!("{}, {}", now_at.day, now_at.time)),
            also: self.busy(&span, &about.uid, here)?.iter().map(|(body, span)| format!("{}, {}", body.title(), in_words(body, span).time)).collect(),
        }))
    }
}

impl About {
    /// From the lines of the event itself.
    pub(crate) fn new(uid: &str, date: Option<Moment>, start: &Moment) -> Self {
        let sure = !matches!(start, Moment::At(_, note) if note.starts_with(calendar::UNKNOWN_ZONE));
        Self { uid: uid.into(), date: date.as_ref().map(key), start: sure.then(|| key(start)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::Listed;
    use serde_json::{json, Value};

    /// Dec 29, 2026, noon in Singapore.
    const NOW: i64 = 1_798_516_800_000;

    fn event(id: &str, start: &str, end: &str, more: Value) -> Value {
        let at = |time: &str| if time.len() == 10 { json!({"date": time}) } else { json!({"dateTime": format!("{time}:00+08:00"), "timeZone": "Asia/Singapore"}) };
        let mut event = json!({"id": id, "iCalUID": id, "status": "confirmed", "summary": id, "start": at(start), "end": at(end), "organizer": {"email": "ann@x.test", "displayName": "Ann"},
            "attendees": [{"email": "me@x.test", "self": true, "responseStatus": "needsAction"}]});
        event.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        event
    }

    #[test]
    fn finds_the_event_an_email_is_about() {
        let here = TimeZone::get("Asia/Singapore").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("kite.sqlite3")).unwrap();
        let account = store.add_account("me@x.test").unwrap();
        let calendar = |id: &str, access: &str| Listed { id: id.into(), summary: id.into(), access_role: access.into(), primary: access == "owner", selected: true, time_zone: Some("Asia/Singapore".into()), ..Listed::default() };
        store.set_calendars(account, &[calendar("me@x.test", "owner"), calendar("boss", "reader")]).unwrap();
        let ids: Vec<i64> = ["me@x.test", "boss"].iter().map(|n| store.calendars().unwrap().iter().find(|c| c.name == *n).unwrap().id).collect();
        store.save_events(ids[0], &[
            event("visit", "2026-12-30T10:00", "2026-12-30T11:00", json!({})),
            event("dentist", "2026-12-30T10:30", "2026-12-30T11:30", json!({"attendees": []})),
            event("next", "2026-12-30T11:00", "2026-12-30T12:00", json!({"attendees": []})),
            event("free", "2026-12-30T10:00", "2026-12-30T11:00", json!({"attendees": [], "transparency": "transparent"})),
            event("said no", "2026-12-30T10:00", "2026-12-30T11:00", json!({"attendees": [{"self": true, "responseStatus": "declined"}]})),
            event("holiday", "2026-12-30", "2026-12-31", json!({"attendees": []})),
            event("weekly", "2026-12-23T10:00", "2026-12-23T11:00", json!({"recurrence": ["RRULE:FREQ=WEEKLY;COUNT=4"]})),
            event("weekly_x", "2027-01-07T15:00", "2027-01-07T16:00", json!({"iCalUID": "weekly", "recurringEventId": "weekly", "originalStartTime": {"dateTime": "2027-01-06T10:00:00+08:00"},
                "attendees": [{"self": true, "responseStatus": "accepted"}]})),
            event("weekly_y", "2027-01-13T10:00", "2027-01-13T11:00", json!({"iCalUID": "weekly", "recurringEventId": "weekly", "originalStartTime": {"dateTime": "2027-01-13T10:00:00+08:00"}, "status": "cancelled"})),
            event("over", "2026-12-28T10:00", "2026-12-28T11:00", json!({})),
            event("mine", "2026-12-30T20:00", "2026-12-30T21:00", json!({"attendees": []})),
        ]).unwrap();
        store.save_events(ids[1], &[event("boss is busy", "2026-12-30T10:00", "2026-12-30T11:00", json!({"attendees": []}))]).unwrap();
        // As the file in the email would have it.
        let ask = |uid: &str, date: &str, start: &str| {
            let file = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:{uid}\r\n{}DTSTART;TZID=Asia/Singapore:{start}\r\nEND:VEVENT\r\nEND:VCALENDAR", if date.is_empty() { String::new() } else { format!("RECURRENCE-ID;TZID=Asia/Singapore:{date}\r\n") });
            store.invitation_in(account, &calendar::read(file.as_bytes(), NOW).unwrap().about, NOW, &here).unwrap()
        };
        let visit = ask("visit", "", "20261230T100000").unwrap();
        assert_eq!((visit.answer, visit.owner.as_str(), visit.all, visit.moved.clone()), ("none", "Ann", false, None));
        assert_eq!((visit.start.as_str(), visit.end.as_str()), ("2026-12-30T10:00", "2026-12-30T11:00"));
        assert_eq!(visit.also, ["weekly, 10:00 – 11:00 AM", "dentist, 10:30 – 11:30 AM"], "only your own, timed, and really at the same time");
        assert_eq!(ask("visit", "", "20261230T090000").unwrap().moved.as_deref(), Some("Wed, Dec 30, 10:00 – 11:00 AM"));

        let all = ask("weekly", "", "20261223T100000").unwrap();
        assert!(all.all && all.moved.is_none() && all.also.contains(&"visit, 10:00 – 11:00 AM".to_string()), "about its next date: {all:?}");
        let one = ask("weekly", "20270106T100000", "20270107T150000").unwrap();
        assert_eq!((one.answer, one.all, one.moved), ("yes", false, None), "a date with an answer of its own");
        assert!(!ask("weekly", "20261230T100000", "20261230T100000").unwrap().all);
        for (uid, date, start) in [("weekly", "20270113T100000", "20270113T100000"), ("over", "", "20261228T100000"), ("mine", "", "20261230T200000"), ("unknown", "", "20261230T200000"), ("", "", "20261230T200000")] {
            assert_eq!(ask(uid, date, start), None, "{uid}");
        }
        assert_eq!(store.invitation_in(account + 1, &About { uid: "visit".into(), ..About::default() }, NOW, &here).unwrap(), None, "somebody else's account");
    }
}
