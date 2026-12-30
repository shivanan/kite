//! A Google Calendar that behaves like the real one: changes since last time, pages, forgetting, writing, and failures.
#![allow(dead_code)]

use kite_core::calendar_sync::{CalendarSyncer, Round};
use kite_core::event_sender::{self, EventSender};
use kite_core::google_calendar::GoogleCalendar;
use kite_core::quota::Quota;
use kite_core::store::Store;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[derive(Default)]
pub struct Calendar {
    pub access: &'static str,
    pub name: String,
    /// By ID.
    pub events: BTreeMap<String, Value>,
    /// The ID of each event that changed, in order. A place in here is what Google calls a sync token.
    pub changes: Vec<String>,
    /// Places before this are forgotten.
    pub oldest: usize,
    /// Every question about it fails with this.
    pub fails: Option<(u16, &'static str)>,
}

#[derive(Default)]
pub struct Server {
    pub calendars: BTreeMap<String, Calendar>,
    pub page: usize,
    /// Answers left before everything fails with this.
    pub fail_after: Option<(usize, u16, &'static str)>,
    /// Runs just after the next page of events is handed out.
    pub surprise: Option<fn(&mut Server)>,
    /// What was asked, in order.
    pub asked: Vec<String>,
    /// How many events were handed out.
    pub sent: usize,
    /// Every change that was made, such as `insert`, with the event's title.
    pub writes: Vec<String>,
    /// Every time guests would have been emailed.
    pub emails: Vec<String>,
    /// Requests left before one fails like this. What it asks for may still happen.
    pub trouble: Option<(usize, Trouble)>,
    /// Counts versions, for etags.
    version: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// Google is down and does nothing.
    Before,
    /// Google does it, but the answer never arrives.
    After,
}

/// In Google's shape, such as `abc-defg-hij`, and always the same for one call.
fn meet_link(call: &str) -> String {
    let mut seed = call.bytes().fold(7u64, |n, b| n.wrapping_mul(1_000_003) ^ u64::from(b));
    let code: String = (0..10).map(|_| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        char::from(b'a' + ((seed >> 40) % 26) as u8)
    }).collect();
    format!("https://meet.google.com/{}-{}-{}", &code[..3], &code[3..7], &code[7..])
}

impl Calendar {
    pub fn put(&mut self, id: &str, event: Value) {
        let mut event = event;
        event["id"] = id.into();
        if event["status"].is_null() {
            event["status"] = "confirmed".into();
        }
        self.events.insert(id.into(), event);
        self.changes.push(id.into());
    }

    pub fn delete(&mut self, id: &str) {
        self.events.remove(id).unwrap();
        self.changes.push(id.into());
    }
}

impl Server {
    pub fn calendar(&mut self, id: &str) -> &mut Calendar {
        self.calendars.entry(id.into()).or_insert_with(|| Calendar { access: "owner", name: id.into(), ..Calendar::default() })
    }

    /// One event: looking at it, or changing it.
    fn one(&mut self, method: &str, path: &[&str], query: &HashMap<String, String>, body: Value, etag: Option<String>) -> (u16, Value) {
        let fail = |status: u16, reason: &str| (status, json!({"error": {"code": status, "errors": [{"reason": reason}]}}));
        let Some(calendar) = self.calendars.get_mut(path[1]) else { return fail(404, "notFound") };
        if let Some((status, reason)) = calendar.fails {
            return fail(status, reason);
        }
        if method != "GET" {
            assert!(["all", "none"].contains(&query["sendUpdates"].as_str()), "Kite must always say whether guests are told");
            if calendar.access == "reader" {
                return fail(403, "requiredAccessLevel");
            }
        }
        self.version += 1;
        let stamp = |event: &mut Value, version: usize| {
            event["etag"] = format!("\"{version}\"").into();
            event["updated"] = format!("2027-01-01T00:00:{version:06}Z").into();
        };
        let version = self.version;
        let id = path.get(3).copied().unwrap_or_default();
        // A date of a series exists as soon as somebody asks for it.
        let find = |calendar: &Calendar| calendar.events.get(id).cloned().or_else(|| {
            let (series, at) = id.rsplit_once('_')?;
            let mut one = calendar.events.get(series).filter(|s| !s["recurrence"].is_null())?.clone();
            let day = format!("{}-{}-{}", &at[..4], &at[4..6], &at[6..8]);
            one.as_object_mut()?.remove("recurrence");
            one["id"] = id.into();
            one["recurringEventId"] = series.into();
            if at.len() == 8 {
                let next: jiff::civil::Date = day.parse().ok()?;
                one["start"] = json!({"date": day});
                one["end"] = json!({"date": next.tomorrow().ok()?.to_string()});
            } else {
                let start: jiff::Timestamp = format!("{day}T{}:{}:{}Z", &at[9..11], &at[11..13], &at[13..15]).parse().ok()?;
                let time = |field: &str| one[field]["dateTime"].as_str()?.parse::<jiff::Timestamp>().ok();
                let length = time("end")?.as_second() - time("start")?.as_second();
                one["end"]["dateTime"] = jiff::Timestamp::from_second(start.as_second() + length).ok()?.to_string().into();
                one["start"]["dateTime"] = start.to_string().into();
            }
            one["originalStartTime"] = one["start"].clone();
            Some(one)
        });
        let tell = |event: &Value, what: &str| (query["sendUpdates"] == "all" && !event["attendees"].is_null()).then(|| format!("{what} {}", event["summary"].as_str().unwrap_or_default()));
        match (method, path.len()) {
            ("POST", 3) => {
                let id = body["id"].as_str().unwrap().to_string();
                assert!((5..=1024).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'v').contains(&b)), "Google refuses the ID {id}");
                if calendar.events.contains_key(&id) {
                    return fail(409, "duplicate");
                }
                let mut event = body;
                event["iCalUID"] = format!("{id}@google.com").into();
                if !event["conferenceData"]["createRequest"].is_null() && query.get("conferenceDataVersion").is_some_and(|v| v == "1") {
                    // A copy keeps the meeting it already has.
                    if event["conferenceData"]["conferenceId"].is_null() {
                        event["conferenceData"]["conferenceId"] = id.as_str().into();
                    }
                    let meeting = event["conferenceData"]["conferenceId"].as_str().unwrap_or_default().to_string();
                    event["hangoutLink"] = meet_link(&meeting).into();
                }
                stamp(&mut event, version);
                calendar.put(&id, event.clone());
                self.writes.push(format!("insert {}", event["summary"].as_str().unwrap_or_default()));
                self.emails.extend(tell(&event, "invited to"));
                (200, event)
            }
            ("GET", _) => match find(calendar) {
                Some(event) => (200, event),
                None => fail(404, "notFound"),
            },
            ("PATCH", _) => {
                let Some(mut event) = find(calendar) else { return fail(404, "notFound") };
                if etag.is_some() && etag.as_deref() != event["etag"].as_str() {
                    return fail(412, "conditionNotMet");
                }
                let calls = query.get("conferenceDataVersion").is_some_and(|v| v == "1");
                for (field, value) in body.as_object().unwrap().iter().filter(|(field, _)| calls || *field != "conferenceData") {
                    match value {
                        Value::Null => {
                            event.as_object_mut().unwrap().remove(field);
                        }
                        Value::Object(new) => {
                            for (part, value) in new {
                                event[field][part] = value.clone();
                            }
                            event[field].as_object_mut().unwrap().retain(|_, v| !v.is_null());
                        }
                        _ => event[field] = value.clone(),
                    }
                }
                if calls && event["conferenceData"].is_null() {
                    event.as_object_mut().unwrap().remove("hangoutLink");
                } else if calls && event["hangoutLink"].is_null() {
                    event["hangoutLink"] = meet_link(event["conferenceData"]["createRequest"]["requestId"].as_str().unwrap()).into();
                }
                stamp(&mut event, version);
                calendar.put(id, event.clone());
                // A series that now ends earlier loses its changed dates after that, as `calendar_check` showed on the real one.
                if let Some(until) = body["recurrence"][0].as_str().and_then(|r| r.split("UNTIL=").nth(1)).map(|u| u[..8].to_string()) {
                    let after = |k: &&String| k.strip_prefix(&format!("{id}_")).is_some_and(|at| at[..8] > *until);
                    let late: Vec<String> = calendar.events.keys().filter(after).cloned().collect();
                    late.iter().for_each(|d| calendar.delete(d));
                }
                self.writes.push(format!("patch {}", event["summary"].as_str().unwrap_or_default()));
                self.emails.extend(tell(&event, "change to"));
                (200, event)
            }
            ("DELETE", _) => {
                let Some(event) = find(calendar) else { return fail(410, "deleted") };
                if etag.is_some() && etag.as_deref() != event["etag"].as_str() {
                    return fail(412, "conditionNotMet");
                }
                if event["recurringEventId"].is_null() {
                    calendar.delete(id);
                    let dates: Vec<String> = calendar.events.keys().filter(|k| k.starts_with(&format!("{id}_"))).cloned().collect();
                    dates.iter().for_each(|d| calendar.delete(d));
                } else {
                    calendar.put(id, json!({"status": "cancelled", "recurringEventId": event["recurringEventId"], "originalStartTime": event["originalStartTime"]}));
                }
                self.writes.push(format!("delete {}", event["summary"].as_str().unwrap_or_default()));
                self.emails.extend(tell(&event, "cancelled"));
                (204, Value::Null)
            }
            ("POST", 5) => {
                let Some(mut event) = calendar.events.get(id).cloned() else { return fail(404, "notFound") };
                calendar.delete(id);
                stamp(&mut event, version);
                self.calendar(&query["destination"]).put(id, event.clone());
                self.writes.push(format!("move {}", event["summary"].as_str().unwrap_or_default()));
                self.emails.extend(tell(&event, "change to"));
                (200, event)
            }
            _ => fail(500, "what?"),
        }
    }

    fn answer(&mut self, request: &Request) -> (u16, Value) {
        let fail = |status: u16, reason: &str| (status, json!({"error": {"code": status, "errors": [{"reason": reason}]}}));
        let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
        if let Some((left, status, reason)) = &mut self.fail_after {
            if *left == 0 {
                return fail(*status, reason);
            }
            *left -= 1;
        }
        let path: Vec<String> = request.url.path_segments().unwrap().map(|p| {
            url::form_urlencoded::parse(format!("x={}", p.replace('+', "%2B")).as_bytes()).next().unwrap().1.into_owned()
        }).collect();
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        self.asked.push(path.join(" "));
        let trouble = match &mut self.trouble {
            Some((0, trouble)) => Some(*trouble),
            Some((left, _)) => {
                *left -= 1;
                None
            }
            None => None,
        };
        if trouble.is_some() {
            self.trouble = None;
        }
        if trouble == Some(Trouble::Before) {
            return fail(503, "backendError");
        }
        let method = request.method.as_str();
        if method != "GET" || path.len() == 4 {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let etag = request.headers.get("If-Match").map(|e| e.to_str().unwrap().to_string());
            let answer = self.one(method, &path, &query, body, etag);
            return if trouble == Some(Trouble::After) { fail(503, "backendError") } else { answer };
        }
        let start: usize = query.get("pageToken").map_or(0, |t| t.rsplit('-').next().unwrap().parse().unwrap());
        match path[..] {
            ["users", "me", "calendarList"] => {
                let all: Vec<Value> = self.calendars.iter().map(|(id, c)| {
                    json!({"id": id, "summary": c.name, "accessRole": c.access, "primary": id == "me@x.test", "selected": true, "timeZone": "Asia/Singapore", "backgroundColor": "#16a766"})
                }).collect();
                let next = (start + self.page < all.len()).then(|| format!("list-{}", start + self.page));
                (200, json!({"items": all.iter().skip(start).take(self.page).collect::<Vec<_>>(), "nextPageToken": next}))
            }
            ["calendars", id, "events"] => {
                // Google refuses to go on from an earlier answer if the rest of the question differs.
                assert!(query.keys().all(|k| ["maxResults", "syncToken", "pageToken"].contains(&k.as_str())), "{query:?}");
                let Some(calendar) = self.calendars.get(id) else { return fail(404, "notFound") };
                if let Some((status, reason)) = calendar.fails {
                    return fail(status, reason);
                }
                let since: Option<usize> = query.get("syncToken").map(|t| t.parse().unwrap());
                if since.is_some_and(|s| s < calendar.oldest) {
                    return fail(410, "fullSyncRequired");
                }
                // Changes made while pages are handed out come up next time.
                let until: usize = query.get("pageToken").map_or(calendar.changes.len(), |t| t.split('-').next().unwrap().parse().unwrap());
                let mut ids: Vec<&String> = match since {
                    Some(since) => calendar.changes[since..until].iter().collect(),
                    None => calendar.events.keys().collect(),
                };
                ids.sort();
                ids.dedup();
                // All that is certain about an event that is gone is its ID.
                let page: Vec<Value> = ids.iter().skip(start).take(self.page).map(|id| calendar.events.get(*id).cloned().unwrap_or_else(|| json!({"id": id, "status": "cancelled"}))).collect();
                self.sent += page.len();
                let more = start + self.page < ids.len();
                let reply = json!({
                    "items": page,
                    "nextPageToken": more.then(|| format!("{until}-{}", start + self.page)),
                    "nextSyncToken": (!more).then(|| until.to_string()),
                });
                if let Some(surprise) = self.surprise.take() {
                    surprise(self);
                }
                (200, reply)
            }
            _ => (500, json!({})),
        }
    }
}

struct Shared(Arc<Mutex<Server>>);

impl Respond for Shared {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let (status, body) = self.0.lock().unwrap().answer(request);
        if status == 204 {
            return ResponseTemplate::new(204);
        }
        ResponseTemplate::new(status).set_body_json(body)
    }
}

pub struct World {
    pub server: Arc<Mutex<Server>>,
    pub store: Arc<Store>,
    pub account: i64,
    pub google: GoogleCalendar,
    pub _http: MockServer,
    pub _dir: tempfile::TempDir,
}

impl World {
    pub async fn new(fill: impl FnOnce(&mut Server)) -> Self {
        let mut server = Server { page: 2, ..Server::default() };
        server.calendar("me@x.test");
        fill(&mut server);
        let server = Arc::new(Mutex::new(server));
        let http = MockServer::start().await;
        Mock::given(any()).respond_with(Shared(server.clone())).mount(&http).await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("kite.sqlite3")).unwrap());
        let account = store.add_account("me@x.test").unwrap();
        let google = GoogleCalendar::new(&http.uri(), "token").unwrap().with_quota(Quota::new(1e9, 1e9));
        Self { server, store, account, google, _http: http, _dir: dir }
    }

    pub fn google(&self) -> std::sync::MutexGuard<'_, Server> {
        self.server.lock().unwrap()
    }

    pub fn syncer(&self) -> CalendarSyncer {
        CalendarSyncer::new(self.store.clone(), self.account, self.google.clone())
    }

    pub async fn sync(&self) -> kite_core::Result<Round> {
        self.syncer().round(|| {}).await
    }

    /// Sends what is due at `now`, as a Kite that has only just started. Returns what it said.
    pub async fn send(&self, now: i64) -> (kite_core::Result<()>, Vec<String>) {
        let said = RefCell::new(vec![]);
        let sender = EventSender::new(self.store.clone(), self.account, self.google.clone());
        let done = sender.send(&|| now, &|event| match event {
            event_sender::Event::Problem(text) | event_sender::Event::Waiting(text) => said.borrow_mut().push(text),
            event_sender::Event::Conflict => said.borrow_mut().push("conflict".into()),
            event_sender::Event::Delivered => {}
        }).await;
        (done, said.into_inner())
    }

    pub fn calendar_id(&self, name: &str) -> i64 {
        self.store.calendars().unwrap().iter().find(|c| c.name == name).unwrap().id
    }

    /// The first event with this title in January, and which date it is.
    pub fn find(&self, title: &str, day: u32) -> (i64, String) {
        let at = format!("2027-01-{day:02}");
        let all = self.store.agenda(at.parse().unwrap(), at.parse().unwrap(), 0).unwrap();
        let found = all.iter().find(|e| e.title == title).unwrap_or_else(|| panic!("no {title} on {day}: {all:?}"));
        (found.id, found.key.clone())
    }

    /// The titles from 1 to 31 January 2027, with the day of each.
    pub fn january(&self) -> Vec<String> {
        let day = |d: &str| d.parse().unwrap();
        self.store.agenda(day("2027-01-01"), day("2027-01-31"), 0).unwrap().iter().map(|e| format!("{} {}", &e.start[8..10], e.title)).collect()
    }
}

/// A whole day in January 2027.
pub fn on(day: u32, title: &str) -> Value {
    json!({"summary": title, "iCalUID": format!("{title}@x"), "start": {"date": format!("2027-01-{day:02}")}, "end": {"date": format!("2027-01-{:02}", day + 1)}})
}
