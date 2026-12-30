//! The checks themselves, apart so that the tests can run them against the fake Google Calendar.

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use kite_core::agenda::{Listed, Showing};
use kite_core::calendar_sync::{CalendarSyncer, Round};
use kite_core::event_changes::{Fields, Which, UNDO};
use kite_core::event_sender::{Event, EventSender};
use kite_core::google_calendar::GoogleCalendar;
use kite_core::store::Store;
use kite_core::Error;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::Duration;

/// The only calendars that are ever touched. The second is optional.
pub const NAMES: [&str; 2] = ["Kite test", "Kite test 2"];
/// Every event made here starts with this, and only those are removed.
const OURS: &str = "Kite check";

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Refuses anything that could be a calendar you use.
pub fn choose(listed: &[Listed]) -> Result<Vec<Listed>, String> {
    let mut found = vec![];
    for name in NAMES {
        let mut same = listed.iter().filter(|c| c.summary == name && !c.deleted);
        let Some(one) = same.next() else { continue };
        if same.next().is_some() {
            return Err(format!("There are several calendars called \"{name}\". Nothing was changed."));
        }
        if one.primary || one.access_role != "owner" {
            return Err(format!("\"{name}\" isn't a calendar you made for this. Nothing was changed."));
        }
        found.push(one.clone());
    }
    if found.first().is_none_or(|c| c.summary != NAMES[0]) {
        return Err(format!("This account has no calendar called \"{}\". Make it in Google Calendar first. Nothing was changed.", NAMES[0]));
    }
    Ok(found)
}

/// A Kite of its own that only knows the test calendars.
struct Kite {
    store: Arc<Store>,
    account: i64,
    _dir: tempfile::TempDir,
}

impl Kite {
    fn new(calendars: &[Listed]) -> Outcome<Self> {
        let dir = tempfile::tempdir()?;
        let store = Arc::new(Store::open(&dir.path().join("kite.sqlite3"))?);
        let account = store.add_account("check@kite.invalid")?;
        // Kite insists on a main calendar, so here the first one plays that part.
        let mut known = calendars.to_vec();
        known[0].primary = true;
        known.iter_mut().for_each(|c| c.selected = true);
        store.set_calendars(account, &known)?;
        Ok(Self { store, account, _dir: dir })
    }

    /// Kite's own sync, but for the test calendars alone. Returns how often Google forgot where it was.
    async fn read(&self, google: &GoogleCalendar) -> Outcome<usize> {
        let mut round = Round::default();
        let syncer = CalendarSyncer::new(self.store.clone(), self.account, google.clone());
        syncer.read_known(&mut round, || {}).await.map_err(|e| format!("reading: {e}"))?;
        expect(round.problems.is_empty(), format!("reading: {:?}", round.problems))?;
        Ok(round.forgotten)
    }
}

struct Check {
    google: GoogleCalendar,
    calendars: Vec<Listed>,
    kite: Kite,
    /// A Monday, at least a week from now.
    first: Date,
    /// How often Google forgot where Kite had read up to.
    forgotten: Cell<usize>,
}

pub async fn run(google: GoogleCalendar, calendars: &[Listed]) -> Outcome<Vec<(bool, String)>> {
    let today = ZonedDateTime::now().date();
    let ahead = 14 - i64::from(today.weekday().to_monday_zero_offset());
    let check = Check { google, calendars: calendars.to_vec(), kite: Kite::new(calendars)?, first: today.checked_add(ahead.days())?, forgotten: Cell::new(0) };
    // Whatever a run that was stopped halfway left behind.
    check.clean().await?;
    let mut results = vec![];
    let mut note = |what: &str, outcome: Outcome| results.push(match outcome {
        Ok(()) => (true, what.to_string()),
        Err(e) => (false, format!("{what}: {e}")),
    });
    note("add an event, and refuse the same one twice", check.add().await);
    note("change it, make it a whole day and back", check.change().await);
    note("add a Google Meet link, and take it away again", check.meet().await);
    note("keep what somebody else changed meanwhile", check.together().await);
    note("don't delete a version Kite hasn't seen", check.stale_delete().await);
    note("change and delete single dates of a repeating event", check.dates().await);
    note("change this and following, with a changed date after it and a video link", check.following().await);
    note("delete this and following", check.shorten().await);
    if check.calendars.len() > 1 {
        note("move an event to another calendar and back", check.moving().await);
    } else {
        println!("Skipped moving between calendars: there is no \"{}\".", NAMES[1]);
    }
    note("remove everything again", check.clean().await);
    println!("Google forgot where Kite had read up to {} times, so Kite read everything again.", check.forgotten.get());
    Ok(results)
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

fn expect(ok: bool, what: impl Into<String>) -> Outcome {
    if ok { Ok(()) } else { Err(what.into().into()) }
}

fn titled(title: &str) -> Fields {
    Fields { title: Some(format!("{OURS} {title}")), ..Fields::default() }
}

impl Check {
    fn day(&self, after: i64) -> Date {
        self.first.saturating_add(after.days())
    }

    fn at(&self, after: i64, from: u32, to: u32) -> Fields {
        let time = |hour| Some(format!("{}T{hour:02}:00", self.day(after)));
        Fields { start: time(from), end: time(to), ..Fields::default() }
    }

    fn calendar(&self, at: usize) -> Outcome<i64> {
        let id = &self.calendars[at].id;
        Ok(self.kite.store.calendar_places(self.kite.account)?.into_iter().find(|p| p.google_id == *id).ok_or("a calendar is missing")?.id)
    }

    /// Carries what is waiting to Google. Being refused is a failure here.
    async fn send(&self) -> Outcome {
        let said = RefCell::new(vec![]);
        let sender = EventSender::new(self.kite.store.clone(), self.kite.account, self.google.clone());
        sender.send(&|| now() + UNDO + 1000, &|event| match event {
            Event::Problem(text) | Event::Waiting(text) => said.borrow_mut().push(text),
            Event::Conflict => said.borrow_mut().push("Kite saw a conflict".to_string()),
            Event::Delivered => {}
        }).await.map_err(|e| format!("sending: {e}"))?;
        let said = said.into_inner();
        expect(said.is_empty(), said.join(" "))
    }

    fn showing(&self, kite: &Kite, title: &str) -> Outcome<Vec<Showing>> {
        let mut all = kite.store.agenda(self.day(-1), self.day(70), now())?;
        all.retain(|e| e.title.starts_with(&format!("{OURS} {title}")));
        Ok(all)
    }

    fn find(&self, title: &str, after: i64) -> Outcome<Showing> {
        let day = self.day(after).to_string();
        Ok(self.showing(&self.kite, title)?.into_iter().find(|e| e.start.starts_with(&day)).ok_or(format!("{title} isn't on {day}"))?)
    }

    /// Adds one through Kite and returns its ID at Google.
    async fn new_event(&self, title: &str, fields: Fields) -> Outcome<String> {
        let fields = Fields { calendar: Some(self.calendar(0)?), title: titled(title).title, ..fields };
        let made = self.kite.store.add_event(&fields, false, now())?;
        self.send().await?;
        Ok(made[0].event.clone())
    }

    fn edit(&self, title: &str, after: i64, which: Which, fields: Fields) -> Outcome {
        let e = self.find(title, after)?;
        expect(!self.kite.store.change_event(e.id, &e.key, which, &fields, false, now())?.is_empty(), "nothing was changed")
    }

    fn remove(&self, title: &str, after: i64, which: Which) -> Outcome {
        let e = self.find(title, after)?;
        self.kite.store.delete_event(e.id, &e.key, which, false, now())?;
        Ok(())
    }

    async fn look(&self, event: &str) -> Outcome<Value> {
        Ok(self.google.event(&self.calendars[0].id, event).await?)
    }

    /// Checks the days, as days after the first, and titles. Both in this Kite and in one that has only read from Google.
    async fn shows(&self, title: &str, wanted: &[(i64, &str)]) -> Outcome {
        let wanted: Vec<String> = wanted.iter().map(|(after, name)| format!("{} {OURS} {name}", self.day(*after))).collect();
        let list = |all: Vec<Showing>| all.iter().map(|e| format!("{} {}", &e.start[..10], e.title)).collect::<Vec<_>>();
        let mut left = 5;
        loop {
            self.forgotten.set(self.forgotten.get() + self.kite.read(&self.google).await?);
            let other = Kite::new(&self.calendars)?;
            other.read(&self.google).await?;
            let (here, there) = (list(self.showing(&self.kite, title)?), list(self.showing(&other, title)?));
            if here == wanted && there == wanted {
                return Ok(());
            }
            left -= 1;
            // Google can take a moment to list what it was just told.
            if left == 0 {
                return Err(format!("wanted {wanted:?}, Kite shows {here:?}, Google has {there:?}").into());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn add(&self) -> Outcome {
        let id = self.new_event("plain", self.at(0, 10, 11)).await?;
        let body = json!({"id": id, "summary": format!("{OURS} plain"), "start": {"date": self.day(1).to_string()}, "end": {"date": self.day(2).to_string()}});
        match self.google.add(&self.calendars[0].id, &body, false).await {
            Err(Error::Api { status: 409, .. }) => {}
            Err(e) => return Err(format!("the same ID again gave: {e}").into()),
            Ok(_) => return Err("Google took the same ID twice".into()),
        }
        self.shows("plain", &[(0, "plain")]).await
    }

    async fn change(&self) -> Outcome {
        let id = self.new_event("edit", self.at(0, 12, 13)).await?;
        self.edit("edit", 0, Which::One, Fields { place: Some("Room 1".into()), notes: Some("Notes".into()), ..titled("edited") })?;
        self.send().await?;
        let event = self.look(&id).await?;
        expect(event["location"] == "Room 1" && event["description"] == "Notes", "the place or the notes are missing")?;
        self.edit("edited", 0, Which::One, Fields { start: Some(self.day(1).to_string()), end: Some(self.day(3).to_string()), ..Fields::default() })?;
        self.send().await?;
        let event = self.look(&id).await?;
        expect(event["start"]["date"] == self.day(1).to_string() && event["start"]["dateTime"].is_null(), "it isn't a whole day")?;
        self.edit("edited", 1, Which::One, self.at(2, 15, 16))?;
        self.send().await?;
        let event = self.look(&id).await?;
        expect(event["start"]["date"].is_null() && event["start"]["dateTime"].is_string(), "it is still a whole day")?;
        self.shows("edit", &[(2, "edited")]).await
    }

    async fn together(&self) -> Outcome {
        let id = self.new_event("shared", self.at(1, 10, 11)).await?;
        self.google.change(&self.calendars[0].id, &id, &json!({"location": "Elsewhere"}), None, false).await?;
        self.edit("shared", 1, Which::One, titled("shared, renamed"))?;
        self.send().await?;
        expect(self.look(&id).await?["location"] == "Elsewhere", "the other change was lost")?;
        self.shows("shared", &[(1, "shared, renamed")]).await
    }

    async fn stale_delete(&self) -> Outcome {
        let id = self.new_event("old version", self.at(2, 10, 11)).await?;
        let calendar = &self.calendars[0].id;
        let old = self.look(&id).await?["etag"].as_str().map(String::from);
        expect(old.is_some(), "it has no version")?;
        self.google.change(calendar, &id, &json!({"location": "Elsewhere"}), None, false).await?;
        match self.google.delete(calendar, &id, old.as_deref(), false).await {
            Err(Error::Changed) => {}
            Err(e) => return Err(format!("Google said: {e}").into()),
            Ok(()) => return Err("Google deleted it anyway".into()),
        }
        self.shows("old version", &[(2, "old version")]).await?;
        self.remove("old version", 2, Which::One)?;
        self.send().await?;
        self.shows("old version", &[]).await
    }

    fn weekly(&self, from: u32) -> Fields {
        Fields { rule: Some("FREQ=WEEKLY;COUNT=6".into()), ..self.at(0, from, from + 1) }
    }

    async fn dates(&self) -> Outcome {
        self.new_event("weekly", self.weekly(14)).await?;
        self.edit("weekly", 7, Which::One, Fields { title: titled("weekly, moved").title, ..self.at(8, 14, 15) })?;
        self.remove("weekly", 14, Which::One)?;
        self.send().await?;
        self.shows("weekly", &[(0, "weekly"), (8, "weekly, moved"), (21, "weekly"), (28, "weekly"), (35, "weekly")]).await
    }

    async fn meet(&self) -> Outcome {
        let link = |wanted| Fields { meet: Some(wanted), ..Fields::default() };
        for id in [self.new_event("meet", Fields { meet: Some(true), ..self.at(5, 10, 11) }).await?, self.new_event("later meet", self.at(5, 12, 13)).await?] {
            if self.look(&id).await?["conferenceData"].is_null() {
                self.edit("later meet", 5, Which::One, link(true))?;
                self.send().await?;
            }
            // Google can take a moment to make it.
            for left in (0..10).rev() {
                if self.look(&id).await?["hangoutLink"].is_string() {
                    break;
                }
                expect(left > 0, "Google made no link")?;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        self.forgotten.set(self.forgotten.get() + self.kite.read(&self.google).await?);
        self.edit("meet", 5, Which::One, link(false))?;
        self.send().await?;
        let left = self.showing(&self.kite, "meet")?;
        let form = self.kite.store.event_form(left[0].id, &left[0].key)?;
        expect(form.meet == Some(false), "the link is still there")
    }

    async fn following(&self) -> Outcome {
        let calendar = &self.calendars[0].id;
        let id = format!("kitecheck{}", now());
        let zone = ZonedDateTime::now().time_zone().clone();
        let time = |hour| -> Outcome<Value> {
            let at = self.day(0).at(hour, 0, 0, 0).to_zoned_datetime(zone.clone())?;
            Ok(json!({"dateTime": at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string(), "timeZone": zone.iana_name().unwrap_or("UTC")}))
        };
        let body = json!({"id": id, "summary": format!("{OURS} series"), "start": time(16)?, "end": time(17)?, "recurrence": ["RRULE:FREQ=WEEKLY;COUNT=6"],
            "conferenceData": {"createRequest": {"requestId": id, "conferenceSolutionKey": {"type": "hangoutsMeet"}}}});
        self.google.add(calendar, &body, false).await?;
        let mut link = Value::Null;
        for _ in 0..10 {
            link = self.look(&id).await?["hangoutLink"].clone();
            if link.is_string() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        expect(link.is_string(), "Google made no video link, so this can't be checked")?;
        self.forgotten.set(self.forgotten.get() + self.kite.read(&self.google).await?);
        self.edit("series", 7, Which::One, titled("series, one date"))?;
        self.edit("series", 28, Which::One, titled("series, changed after"))?;
        self.send().await?;
        self.edit("series", 21, Which::Following, titled("series, later"))?;
        self.send().await?;
        self.shows("series", &[(0, "series"), (7, "series, one date"), (14, "series"), (21, "series, later"), (28, "series, later"), (35, "series, later")]).await?;
        let mut page = None::<String>;
        loop {
            let found = self.google.events(calendar, None, page.as_deref()).await?;
            if let Some(later) = found.items.iter().find(|e| e["summary"] == format!("{OURS} series, later")) {
                return expect(later["hangoutLink"] == link, "the video link was lost or changed");
            }
            page = found.next_page_token;
            expect(page.is_some(), "the new series is missing")?;
        }
    }

    async fn shorten(&self) -> Outcome {
        self.new_event("short", self.weekly(18)).await?;
        self.edit("short", 28, Which::One, titled("short, changed after"))?;
        self.send().await?;
        self.remove("short", 14, Which::Following)?;
        self.send().await?;
        self.shows("short", &[(0, "short"), (7, "short")]).await
    }

    async fn moving(&self) -> Outcome {
        let id = self.new_event("move", self.at(3, 10, 11)).await?;
        for (from, to) in [(0, 1), (1, 0)] {
            self.edit("move", 3, Which::One, Fields { calendar: Some(self.calendar(to)?), ..Fields::default() })?;
            self.send().await?;
            self.google.event(&self.calendars[to].id, &id).await?;
            match self.google.event(&self.calendars[from].id, &id).await {
                Err(Error::NotFound | Error::Forgotten) => {}
                Ok(left) if left["status"] == "cancelled" => {}
                Ok(_) => return Err("it is on both calendars".into()),
                Err(e) => return Err(e.into()),
            }
            self.shows("move", &[(3, "move")]).await?;
        }
        Ok(())
    }

    /// Removes the events made here, and nothing else.
    async fn clean(&self) -> Outcome {
        for calendar in &self.calendars {
            let (mut ours, mut page) = (vec![], None::<String>);
            loop {
                let found = self.google.events(&calendar.id, None, page.as_deref()).await?;
                ours.extend(found.items.iter().filter(|e| e["status"] != "cancelled" && e["recurringEventId"].is_null() && e["summary"].as_str().is_some_and(|s| s.starts_with(OURS))).filter_map(|e| e["id"].as_str()).map(String::from));
                page = found.next_page_token;
                if page.is_none() {
                    break;
                }
            }
            for id in ours {
                match self.google.delete(&calendar.id, &id, None, false).await {
                    Ok(()) | Err(Error::Forgotten | Error::NotFound) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
}
