//! A Gmail mailbox that behaves like the real one: labels, history, drafts, sending and failures.
#![allow(dead_code)]

use kite_core::actions::Target;
use kite_core::compose::Content;
use kite_core::gmail::Gmail;
use kite_core::outbox::{Event, Outbox};
use kite_core::quota::Quota;
use kite_core::store::{Store, ALL_MAIL};
use kite_core::sync::Syncer;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[derive(Default)]
pub struct Mailbox {
    /// Number to (thread, labels, text). A higher number is newer.
    pub messages: BTreeMap<u32, (String, BTreeSet<String>, String)>,
    pub history: Vec<Value>,
    /// History before this is forgotten.
    pub oldest: usize,
    /// Message downloads left before every call fails with this status.
    pub fail_after: Option<(usize, u16)>,
    /// Messages Gmail always refuses to hand over.
    pub broken: BTreeSet<u32>,
    pub downloads: Vec<u32>,
    /// Runs just after the next history position is handed out.
    pub surprise: Option<fn(&mut Mailbox)>,
    pub page: usize,
    /// When messages were written, in milliseconds. Others are from November 2023.
    pub dates: BTreeMap<u32, i64>,
    pub headers: BTreeMap<u32, Vec<(String, String)>>,
    /// Name, type, disposition and content of each message's files.
    pub files: BTreeMap<u32, Vec<[&'static str; 4]>>,
    /// Attachments fetched.
    pub fetched: usize,
    /// Draft number to the message holding it.
    pub drafts: BTreeMap<u32, u32>,
    pub labels: BTreeMap<String, String>,
    pub deleted_labels: BTreeSet<String>,
    /// Calls that change something, in order.
    pub writes: Vec<String>,
    /// The write with this number fails, before or after Gmail has done it.
    pub fail_write: Option<(usize, bool, u16)>,
    next: u32,
}

impl Mailbox {
    pub fn add(&mut self, n: u32, thread: &str, labels: &[&str], text: &str) {
        self.messages.insert(n, (thread.into(), labels.iter().map(|l| l.to_string()).collect(), text.into()));
        self.history.push(json!({"messagesAdded": [{"message": reference(n, thread)}]}));
    }

    pub fn label(&mut self, n: u32, add: &[&str], remove: &[&str]) {
        let m = self.messages.get_mut(&n).unwrap();
        for l in add {
            m.1.insert(l.to_string());
        }
        for l in remove {
            m.1.remove(*l);
        }
        let message = reference(n, &m.0);
        if !add.is_empty() {
            self.history.push(json!({"labelsAdded": [{"message": message, "labelIds": add}]}));
        }
        if !remove.is_empty() {
            self.history.push(json!({"labelsRemoved": [{"message": message, "labelIds": remove}]}));
        }
    }

    pub fn delete(&mut self, n: u32) {
        let (thread, ..) = self.messages.remove(&n).unwrap();
        self.history.push(json!({"messagesDeleted": [{"message": reference(n, &thread)}]}));
    }

    /// Handles a change. Gmail may do it and still fail to say so.
    fn write(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let number = self.writes.len();
        self.writes.push(format!("{method} {path}"));
        match self.fail_write {
            Some((n, false, status)) if n == number => (status, json!({})),
            Some((n, true, status)) if n == number => {
                self.change(method, path, body);
                (status, json!({}))
            }
            _ => self.change(method, path, body),
        }
    }

    fn change(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let list = |key: &str| body[key].as_array().map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
        let number = |id: &str| id[1..].parse::<u32>().unwrap();
        self.next = self.next.max(1000) + 1;
        let new = self.next;
        match (method, &path.split('/').collect::<Vec<_>>()[1..]) {
            ("POST", ["messages", "batchModify"]) | ("POST", ["messages", _, "modify"]) => {
                let ids = if path.ends_with("batchModify") { list("ids") } else { vec![path.split('/').nth(2).unwrap().into()] };
                // Gmail refuses the whole change for a label it doesn't have.
                let missing = |l: &String| l.starts_with("new:") || self.deleted_labels.contains(l);
                if list("addLabelIds").iter().chain(&list("removeLabelIds")).any(missing) {
                    return (400, json!({"error": {"message": "Invalid label"}}));
                }
                for id in ids.iter().map(|id| number(id)).filter(|n| self.messages.contains_key(n)).collect::<Vec<_>>() {
                    let (add, remove) = (list("addLabelIds"), list("removeLabelIds"));
                    self.label(id, &add.iter().map(String::as_str).collect::<Vec<_>>(), &remove.iter().map(String::as_str).collect::<Vec<_>>());
                }
                (200, json!({}))
            }
            ("POST", ["labels"]) => {
                let (id, name) = (format!("Label_{new}"), body["name"].as_str().unwrap());
                if self.labels.values().any(|l| l.eq_ignore_ascii_case(name)) {
                    return (409, json!({}));
                }
                self.labels.insert(id.clone(), name.into());
                (200, json!({"id": id, "name": name}))
            }
            ("DELETE", ["labels", id]) => {
                if self.labels.remove(*id).is_none() {
                    return (404, json!({}));
                }
                self.deleted_labels.insert(id.to_string());
                for n in self.messages.iter().filter(|(_, m)| m.1.contains(*id)).map(|(n, _)| *n).collect::<Vec<_>>() {
                    self.label(n, &[], &[id]);
                }
                (204, json!(null))
            }
            ("POST", ["drafts"]) => {
                let raw = String::from_utf8(kite_core::gmail::decode(body["message"]["raw"].as_str().unwrap()).unwrap()).unwrap();
                let thread = body["message"]["threadId"].as_str().map_or(format!("t{new}"), String::from);
                let head = raw.split("\r\n\r\n").next().unwrap().replace("\r\n ", " ").replace("\r\n\t", " ");
                self.headers.insert(new, head.lines().filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.into(), v.into())).collect());
                self.add(new, &thread, &["DRAFT"], &raw);
                self.drafts.insert(new, new);
                (200, json!({"id": format!("d{new}"), "message": reference(new, &thread)}))
            }
            ("POST", ["drafts", "send"]) => {
                let Some(old) = self.drafts.remove(&number(body["id"].as_str().unwrap())) else { return (404, json!({})) };
                // As in Gmail, sending replaces the draft with a new message.
                let (thread, _, raw) = self.messages[&old].clone();
                self.delete(old);
                let headers = self.headers.remove(&old).unwrap();
                self.headers.insert(new, headers);
                self.add(new, &thread, &["SENT"], &raw);
                (200, reference(new, &thread))
            }
            ("DELETE", ["drafts", id]) => match self.drafts.remove(&number(id)) {
                Some(message) => {
                    self.delete(message);
                    (204, json!(null))
                }
                None => (404, json!({})),
            },
            _ => (500, json!({"unexpected": path})),
        }
    }

    pub fn sent(&self) -> Vec<u32> {
        self.messages.iter().filter(|(_, m)| m.1.contains("SENT")).map(|(n, _)| *n).collect()
    }

    pub fn has(&self, n: u32, label: &str) -> bool {
        self.messages[&n].1.contains(label)
    }

    fn date(&self, n: u32) -> i64 {
        self.dates.get(&n).copied().unwrap_or(1_700_000_000_000 + n as i64 * 1000)
    }

    /// Every word must fit: those Kite uses itself, or else part of the text.
    fn fits(&self, n: u32, query: &str) -> bool {
        let (_, labels, text) = &self.messages[&n];
        let mut words = vec![];
        for word in query.split(' ') {
            let fits = match word.split_once(':') {
                Some(("before", s)) => self.date(n) < s.parse::<i64>().unwrap() * 1000,
                Some(("after", s)) => self.date(n) >= s.parse::<i64>().unwrap() * 1000,
                Some(("-in", l)) => !labels.contains(&l.to_uppercase()),
                Some(("is", l)) => labels.contains(&l.to_uppercase()),
                _ => { words.push(word); true }
            };
            if !fits {
                return false;
            }
        }
        text.contains(&words.join(" "))
    }

    fn describe(&self, n: u32) -> Value {
        let (thread, labels, text) = &self.messages[&n];
        let mut headers = vec![json!({"name": "Subject", "value": text}), json!({"name": "From", "value": "Ann <ann@x.test>"}), json!({"name": "To", "value": "me@x.test"})];
        if let Some(extra) = self.headers.get(&n) {
            headers = extra.iter().map(|(k, v)| json!({"name": k, "value": v})).collect();
        }
        let mut parts = vec![json!({"mimeType": "text/plain", "body": {"data": base64(text)}})];
        parts.extend(self.files.get(&n).into_iter().flatten().enumerate().map(|(i, [name, mime, disposition, content])| {
            json!({"mimeType": mime, "filename": name, "headers": [{"name": "Content-Disposition", "value": disposition}],
                "body": {"attachmentId": i.to_string(), "size": content.len()}})
        }));
        json!({"id": format!("m{n}"), "threadId": thread, "labelIds": labels, "snippet": text,
            "internalDate": self.date(n).to_string(),
            "payload": {"mimeType": "multipart/mixed", "headers": headers, "parts": parts}})
    }

    fn answer(&mut self, path: &str, query: &HashMap<String, String>) -> (u16, Value) {
        let start: usize = query.get("pageToken").map_or(0, |t| t.parse().unwrap());
        let next = |total: usize, page: usize| (start + page < total).then(|| (start + page).to_string());
        if let Some((0, status)) = self.fail_after {
            return (status, json!({}));
        }
        match path.split('/').collect::<Vec<_>>()[1..] {
            ["profile"] => {
                let position = self.history.len();
                if let Some(surprise) = self.surprise.take() {
                    surprise(self);
                }
                (200, json!({"emailAddress": "me@x.test", "messagesTotal": 0, "historyId": position.to_string()}))
            }
            ["labels"] => {
                let ids: BTreeSet<_> = self.messages.values().flat_map(|m| &m.1).filter(|l| !self.labels.contains_key(*l)).collect();
                let mut all: Vec<_> = ids.iter().map(|l| json!({"id": l, "name": l, "type": "system"})).collect();
                all.extend(self.labels.iter().map(|(id, name)| json!({"id": id, "name": name, "type": "user"})));
                (200, json!({"labels": all}))
            }
            ["labels", id] => (200, if id == "Label_red" { json!({"id": id, "color": {"backgroundColor": "#fb4c2f"}}) } else { json!({"id": id}) }),
            ["messages"] => {
                let trash = query.contains_key("includeSpamTrash");
                let all: Vec<Value> = self.messages.iter().rev()
                    .filter(|(_, m)| query.get("labelIds").is_none_or(|l| m.1.contains(l)))
                    .filter(|(n, _)| query.get("q").is_none_or(|q| self.fits(**n, q)))
                    .filter(|(_, m)| trash || !m.1.contains("TRASH"))
                    .map(|(n, m)| reference(*n, &m.0)).collect();
                let page: Vec<_> = all.iter().skip(start).take(self.page).cloned().collect();
                (200, json!({"messages": page, "nextPageToken": next(all.len(), self.page)}))
            }
            ["messages", id] => {
                let n: u32 = id[1..].parse().unwrap();
                if self.broken.contains(&n) {
                    return (400, json!({}));
                }
                if !self.messages.contains_key(&n) {
                    return (404, json!({}));
                }
                if query.get("format").is_some_and(|f| f == "full") {
                    if let Some((left, _)) = &mut self.fail_after {
                        *left -= 1;
                    }
                    self.downloads.push(n);
                }
                if query.get("format").is_some_and(|f| f == "raw") {
                    return (200, json!({"id": id, "raw": base64(&format!("Subject: {}\r\n\r\nraw", self.messages[&n].2))}));
                }
                (200, self.describe(n))
            }
            ["messages", id, "attachments", file] => {
                self.fetched += 1;
                let content = self.files[&id[1..].parse().unwrap()][file.parse::<usize>().unwrap()][3];
                (200, json!({"data": base64(content), "size": content.len()}))
            }
            ["drafts", id] => match self.drafts.get(&id[1..].parse().unwrap()) {
                Some(m) => (200, json!({"id": id, "message": reference(*m, &self.messages[m].0)})),
                None => (404, json!({})),
            },
            ["threads", id] => {
                let all: Vec<_> = self.messages.iter().filter(|(_, m)| m.0 == id).map(|(n, _)| self.describe(*n)).collect();
                if all.is_empty() { (404, json!({})) } else { (200, json!({"messages": all})) }
            }
            ["settings", "sendAs"] => (200, json!({"sendAs": [
                {"sendAsEmail": "me@x.test", "displayName": "Me", "signature": "<b>Me</b>", "isPrimary": true, "isDefault": true},
                {"sendAsEmail": "unproven@x.test", "verificationStatus": "pending"}]})),
            ["history"] => {
                let from: usize = query["startHistoryId"].parse().unwrap();
                if from < self.oldest {
                    return (404, json!({}));
                }
                let all = &self.history[from..];
                let page: Vec<_> = all.iter().skip(start).take(self.page).cloned().collect();
                (200, json!({"history": page, "historyId": self.history.len().to_string(), "nextPageToken": next(all.len(), self.page)}))
            }
            _ => (500, json!({})),
        }
    }
}

fn reference(n: u32, thread: &str) -> Value {
    json!({"id": format!("m{n}"), "threadId": thread})
}

fn base64(text: &str) -> String {
    use ::base64::{engine::general_purpose::URL_SAFE, Engine};
    URL_SAFE.encode(text)
}

/// Plain JSON, or Gmail's two-part upload: JSON details, then the raw email.
fn body_of(request: &Request) -> Value {
    let kind = request.headers.get("content-type").map(|v| v.to_str().unwrap()).unwrap_or_default();
    let Some(boundary) = kind.strip_prefix("multipart/related; boundary=") else {
        return serde_json::from_slice(&request.body).unwrap_or_default();
    };
    assert_eq!(request.url.query(), Some("uploadType=multipart"));
    let text = String::from_utf8(request.body.clone()).unwrap();
    let parts: Vec<_> = text.split(&format!("--{boundary}")).collect();
    assert_eq!((parts.len(), parts[0], parts[3]), (4, "", "--"));
    let content = |part: &str, kind: &str| {
        let (head, body) = part.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(kind), "{head}");
        body.strip_suffix("\r\n").unwrap().to_string()
    };
    let mut details: Value = serde_json::from_str(&content(parts[1], "application/json")).unwrap();
    details["message"]["raw"] = base64(&content(parts[2], "message/rfc822")).into();
    details
}

struct Server(Arc<Mutex<Mailbox>>);

impl Respond for Server {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let query = request.url.query_pairs().into_owned().collect();
        let mut mailbox = self.0.lock().unwrap();
        let (status, body) = match request.method.as_str() {
            "GET" => mailbox.answer(request.url.path(), &query),
            method => mailbox.write(method, request.url.path(), &body_of(request)),
        };
        ResponseTemplate::new(status).set_body_json(body)
    }
}

pub struct World {
    pub mailbox: Arc<Mutex<Mailbox>>,
    pub store: Arc<Store>,
    pub syncer: Syncer,
    pub account: i64,
    pub api: Gmail,
    pub _server: MockServer,
    pub _dir: tempfile::TempDir,
}

impl World {
    pub async fn new(fill: impl FnOnce(&mut Mailbox)) -> Self {
        let mut mailbox = Mailbox { page: 3, ..Mailbox::default() };
        fill(&mut mailbox);
        let mailbox = Arc::new(Mutex::new(mailbox));
        let server = MockServer::start().await;
        Mock::given(any()).respond_with(Server(mailbox.clone())).mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("kite.sqlite3")).unwrap());
        let account = store.add_account("me@x.test").unwrap();
        // Most tests are about other things. `older.rs` is about this.
        store.set_all_mail(true).unwrap();
        let gmail = Gmail::new(&server.uri(), "token").unwrap().with_quota(Quota::new(1e9, 1e9));
        let syncer = Syncer::new(store.clone(), account, gmail.clone());
        Self { mailbox, store, syncer, account, api: gmail, _server: server, _dir: dir }
    }

    /// Another Mac with the same account, and no mail yet.
    pub async fn another(&self) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("kite.sqlite3")).unwrap());
        let account = store.add_account("me@x.test").unwrap();
        store.set_all_mail(true).unwrap();
        let syncer = Syncer::new(store.clone(), account, self.api.clone());
        Self { mailbox: self.mailbox.clone(), store, syncer, account, api: self.api.clone(), _server: MockServer::start().await, _dir: dir }
    }

    pub fn gmail(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.mailbox.lock().unwrap()
    }

    pub fn gmail_writes(&self) -> usize {
        self.gmail().writes.len()
    }

    pub async fn sync(&self) -> kite_core::Result<()> {
        self.syncer.catch_up().await?;
        while self.syncer.download().await? {}
        Ok(())
    }

    pub fn subjects(&self, label: &str) -> Vec<String> {
        self.store.threads(None, label, 1000).unwrap().into_iter().map(|t| t.subject).collect()
    }

    /// Every label's threads must match what Gmail holds.
    pub fn assert_matches_gmail(&self) {
        let gmail = self.gmail();
        for label in ["INBOX", "UNREAD", "STARRED", "TRASH", "SENT"] {
            let expected: BTreeSet<_> = gmail.messages.values().filter(|m| m.1.contains(label)).map(|m| m.0.clone()).collect();
            let rows = self.store.threads(Some(self.account), label, 1000).unwrap();
            let actual: BTreeSet<_> = rows.iter().map(|r| self.store.thread(r.id).unwrap().unwrap().gmail_id).collect();
            assert_eq!(actual, expected, "{label}");
        }
        for n in gmail.messages.keys() {
            assert!(self.store.has(self.account, &format!("m{n}")).unwrap(), "m{n} is missing");
        }
    }
}

impl World {
    pub fn outbox(&self) -> Outbox {
        Outbox::new(self.store.clone(), self.account, self.api.clone()).recheck_every(Duration::ZERO)
    }

    pub fn target(&self, subject: &str) -> Target {
        let row = self.store.threads(None, ALL_MAIL, 100).unwrap().into_iter().find(|t| t.subject == subject).unwrap();
        Target { thread: row.id, newest: row.newest }
    }

    pub async fn flush(&self) -> Vec<String> {
        let problems = RefCell::new(vec![]);
        let report = |e| if let Event::Problem(p) = e { problems.borrow_mut().push(p) };
        self.outbox().send_changes(&report).await.unwrap();
        problems.into_inner()
    }

    pub fn write_email(&self, content: Content) -> i64 {
        let content = Content { from: "me@x.test".into(), to: "ann@x.test".into(), subject: "Hello".into(), html: "Hi".into(), ..content };
        let id = self.store.new_draft(self.account, &content, 0).unwrap();
        assert!(self.store.queue_draft(id, 10_000, "user").unwrap());
        id
    }

    /// Tries like the running worker would, but without the waiting.
    pub async fn send(&self, tries: usize) -> Vec<String> {
        let problems = RefCell::new(vec![]);
        let report = |e| if let Event::Problem(p) = e { problems.borrow_mut().push(p) };
        for _ in 0..tries {
            let _ = self.outbox().send_due(10_000, &report).await;
        }
        problems.into_inner()
    }
}

pub async fn synced(fill: impl FnOnce(&mut Mailbox)) -> World {
    let w = World::new(fill).await;
    w.sync().await.unwrap();
    w
}
