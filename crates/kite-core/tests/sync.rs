//! Sync against a fake Gmail mailbox that behaves like the real one: labels, history and failures.

use kite_core::gmail::Gmail;
use kite_core::quota::Quota;
use kite_core::store::{Store, ALL_MAIL};
use kite_core::sync::{Control, Event, Status, Syncer};
use kite_core::Error;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[derive(Default)]
struct Mailbox {
    /// Number to (thread, labels, text). A higher number is newer.
    messages: BTreeMap<u32, (String, BTreeSet<String>, String)>,
    history: Vec<Value>,
    /// History before this is forgotten.
    oldest: usize,
    /// Message downloads left before every call fails with this status.
    fail_after: Option<(usize, u16)>,
    /// Messages Gmail always refuses to hand over.
    broken: BTreeSet<u32>,
    downloads: Vec<u32>,
    /// Runs just after the next history position is handed out.
    surprise: Option<fn(&mut Mailbox)>,
    page: usize,
}

impl Mailbox {
    fn add(&mut self, n: u32, thread: &str, labels: &[&str], text: &str) {
        self.messages.insert(n, (thread.into(), labels.iter().map(|l| l.to_string()).collect(), text.into()));
        self.history.push(json!({"messagesAdded": [{"message": reference(n, thread)}]}));
    }

    fn label(&mut self, n: u32, add: &[&str], remove: &[&str]) {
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

    fn delete(&mut self, n: u32) {
        let (thread, ..) = self.messages.remove(&n).unwrap();
        self.history.push(json!({"messagesDeleted": [{"message": reference(n, &thread)}]}));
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
                let ids: BTreeSet<_> = self.messages.values().flat_map(|m| &m.1).collect();
                (200, json!({"labels": ids.iter().map(|l| json!({"id": l, "name": l, "type": "system"})).collect::<Vec<_>>()}))
            }
            ["messages"] => {
                let trash = query.contains_key("includeSpamTrash");
                let all: Vec<Value> = self.messages.iter().rev()
                    .filter(|(_, m)| query.get("labelIds").is_none_or(|l| m.1.contains(l)))
                    .filter(|(_, m)| query.get("q").is_none_or(|q| m.2.contains(q.as_str())))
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
                let Some((thread, labels, text)) = self.messages.get(&n) else { return (404, json!({})) };
                if let Some((left, _)) = &mut self.fail_after {
                    *left -= 1;
                }
                self.downloads.push(n);
                (200, json!({"id": id, "threadId": thread, "labelIds": labels, "snippet": text,
                    "internalDate": (1_700_000_000_000_u64 + n as u64 * 1000).to_string(),
                    "payload": {"mimeType": "text/plain", "body": {"data": base64(text)},
                        "headers": [{"name": "Subject", "value": text}, {"name": "From", "value": "Ann <ann@x.test>"}]}}))
            }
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

struct Server(Arc<Mutex<Mailbox>>);

impl Respond for Server {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        assert_eq!(request.method.as_str(), "GET", "sync must never change anything in Gmail");
        let query = request.url.query_pairs().into_owned().collect();
        let (status, body) = self.0.lock().unwrap().answer(request.url.path(), &query);
        ResponseTemplate::new(status).set_body_json(body)
    }
}

struct World {
    mailbox: Arc<Mutex<Mailbox>>,
    store: Arc<Store>,
    syncer: Syncer,
    account: i64,
    _server: MockServer,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new(fill: impl FnOnce(&mut Mailbox)) -> Self {
        let mut mailbox = Mailbox { page: 3, ..Mailbox::default() };
        fill(&mut mailbox);
        let mailbox = Arc::new(Mutex::new(mailbox));
        let server = MockServer::start().await;
        Mock::given(any()).respond_with(Server(mailbox.clone())).mount(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("kite.sqlite3")).unwrap());
        let account = store.add_account("me@x.test").unwrap();
        let gmail = Gmail::new(&server.uri(), "token").unwrap().with_quota(Quota::new(1e9, 1e9));
        let syncer = Syncer::new(store.clone(), account, gmail);
        Self { mailbox, store, syncer, account, _server: server, _dir: dir }
    }

    fn gmail(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.mailbox.lock().unwrap()
    }

    async fn sync(&self) -> kite_core::Result<()> {
        self.syncer.catch_up().await?;
        while self.syncer.download().await? {}
        Ok(())
    }

    fn subjects(&self, label: &str) -> Vec<String> {
        self.store.threads(None, label, 1000).unwrap().into_iter().map(|t| t.subject).collect()
    }

    /// Every label's threads must match what Gmail holds.
    fn assert_matches_gmail(&self) {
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

fn ten(m: &mut Mailbox) {
    for n in 1..=10 {
        m.add(n, &format!("t{n}"), if n % 5 == 0 { &["INBOX", "UNREAD"] } else { &[] }, &format!("mail {n}"));
    }
}

#[tokio::test]
async fn inbox_arrives_first_then_everything_else() {
    let w = World::new(ten).await;
    w.sync().await.unwrap();
    assert_eq!(w.gmail().downloads[..2].iter().copied().collect::<BTreeSet<_>>(), BTreeSet::from([5, 10]));
    assert_eq!(w.gmail().downloads.len(), 10, "nothing is downloaded twice");
    assert_eq!(w.subjects("INBOX"), ["mail 10", "mail 5"]);
    assert_eq!(w.subjects(ALL_MAIL).len(), 10);
    w.assert_matches_gmail();
}

#[tokio::test]
async fn changes_during_the_first_sync_are_not_lost() {
    let w = World::new(|m| {
        ten(m);
        m.surprise = Some(|m| {
            m.add(11, "t11", &["INBOX"], "just arrived");
            m.label(5, &[], &["INBOX"]);
            m.delete(3);
        });
    })
    .await;
    w.sync().await.unwrap();
    w.sync().await.unwrap();
    assert_eq!(w.subjects("INBOX"), ["just arrived", "mail 10"]);
    assert!(!w.store.has(w.account, "m3").unwrap());
    w.assert_matches_gmail();
}

#[tokio::test]
async fn later_changes_are_applied() {
    let w = World::new(ten).await;
    w.sync().await.unwrap();
    {
        let mut m = w.gmail();
        m.add(11, "t5", &["INBOX", "UNREAD"], "a reply");
        m.label(10, &["STARRED"], &["UNREAD"]);
        m.label(1, &["TRASH"], &[]);
        m.delete(2);
        m.add(12, "t12", &["INBOX"], "gone again");
        m.delete(12);
    }
    w.sync().await.unwrap();
    w.assert_matches_gmail();
    let inbox = w.store.threads(None, "INBOX", 10).unwrap();
    assert_eq!((inbox[0].subject.as_str(), inbox[0].snippet.as_str(), inbox[0].count), ("mail 5", "a reply", 2));
    assert!(!w.subjects(ALL_MAIL).contains(&"mail 1".to_string()), "binned mail leaves All Mail");
    assert_eq!(w.store.search(None, "mail 1", 10).unwrap().unwrap().iter().filter(|t| t.subject == "mail 1").count(), 0);
}

#[tokio::test]
async fn expired_history_triggers_a_full_comparison() {
    let w = World::new(ten).await;
    w.sync().await.unwrap();
    let before = w.gmail().downloads.len();
    {
        let mut m = w.gmail();
        m.add(11, "t11", &["INBOX"], "new");
        m.label(10, &["STARRED"], &["INBOX", "UNREAD"]);
        m.delete(5);
        m.oldest = m.history.len();
    }
    w.sync().await.unwrap();
    w.assert_matches_gmail();
    assert!(!w.store.has(w.account, "m5").unwrap());
    assert_eq!(w.gmail().downloads.len(), before + 1, "only the new message is downloaded");
}

#[tokio::test]
async fn sync_resumes_after_failing_at_any_download() {
    for status in [500, 429] {
        for stop in 0..10 {
            let w = World::new(ten).await;
            w.gmail().fail_after = Some((stop, status));
            let error = w.sync().await.unwrap_err();
            assert_eq!(matches!(error, Error::RateLimited), status == 429);
            w.gmail().fail_after = None;
            w.sync().await.unwrap();
            w.assert_matches_gmail();
            assert_eq!(w.gmail().downloads.len(), 10, "finished downloads are kept");
        }
    }
}

#[tokio::test]
async fn one_broken_message_does_not_block_the_rest() {
    let w = World::new(ten).await;
    w.gmail().broken.insert(10);
    w.sync().await.unwrap();
    assert_eq!(w.subjects("INBOX"), ["mail 5"]);
    let queue = w.store.queue(w.account).unwrap();
    assert_eq!((queue.waiting, queue.failed), (0, 1), "it is reported, not hidden");
}

#[tokio::test]
async fn gmail_search_finds_mail_that_is_not_here_yet() {
    let w = World::new(ten).await;
    w.syncer.catch_up().await.unwrap();
    assert!(w.store.search(None, "mail 3", 10).unwrap().unwrap().is_empty());
    let found = w.syncer.search("mail 3").await.unwrap();
    assert_eq!(found.iter().map(|t| t.subject.as_str()).collect::<Vec<_>>(), ["mail 3"]);
    w.sync().await.unwrap();
    assert_eq!(w.gmail().downloads.len(), 10);
}

#[tokio::test]
async fn opening_a_thread_fetches_its_missing_messages_first() {
    let w = World::new(|m| {
        ten(m);
        m.add(11, "t1", &["INBOX"], "newest in thread");
    })
    .await;
    w.syncer.catch_up().await.unwrap();
    while !w.store.listed(w.account).unwrap() {
        w.syncer.download().await.unwrap();
    }
    assert!(w.syncer.complete_thread("t1").await.unwrap());
    assert_eq!(w.store.threads(None, "INBOX", 1).unwrap()[0].count, 2);
    assert!(!w.syncer.complete_thread("t1").await.unwrap());
}

#[tokio::test]
async fn the_running_sync_reports_problems_and_recovers() {
    let w = World::new(ten).await;
    w.gmail().fail_after = Some((0, 503));
    let control = Arc::new(Control::default());
    let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(w.syncer.clone().run(control.clone(), move |e| {
        if let Event::Status(s) = e {
            send.send(s).unwrap();
        }
    }));
    assert_eq!(events.recv().await, Some(Status::Syncing));
    assert!(matches!(events.recv().await, Some(Status::Retrying { .. })));
    w.gmail().fail_after = None;
    control.wake.notify_one();
    while events.recv().await != Some(Status::UpToDate { failed: 0 }) {}
    w.assert_matches_gmail();
    w.gmail().add(11, "t11", &["INBOX"], "new");
    control.wake.notify_one();
    while events.recv().await != Some(Status::UpToDate { failed: 0 }) {}
    assert_eq!(w.subjects("INBOX")[0], "new");
    task.abort();
}
