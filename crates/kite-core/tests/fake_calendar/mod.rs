//! A Google Calendar that behaves like the real one: changes since last time, pages, forgetting, and failures.
#![allow(dead_code)]

use kite_core::calendar_sync::{CalendarSyncer, Round};
use kite_core::google_calendar::GoogleCalendar;
use kite_core::quota::Quota;
use kite_core::store::Store;
use serde_json::{json, Value};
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

    fn answer(&mut self, request: &Request) -> (u16, Value) {
        let fail = |status: u16, reason: &str| (status, json!({"error": {"code": status, "errors": [{"reason": reason}]}}));
        let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
        assert_eq!(request.method.as_str(), "GET", "reading must never change anything");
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
