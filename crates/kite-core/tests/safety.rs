//! What must hold when things go badly: a damaged file, an old backup, a full disk, an account that has to go.

mod fake_gmail;

use fake_gmail::*;
use kite_core::actions::Action;
use kite_core::compose::{Content, State};
use kite_core::store::{Store, ALL_MAIL, SNOOZED};
use kite_core::sync::Syncer;
use kite_core::{backup, Error};
use std::path::Path;
use std::sync::Arc;

const SECRET: &str = "xylophone";

fn inbox(m: &mut Mailbox) {
    m.add(1, "t1", &["INBOX", "UNREAD"], "first");
    m.add(2, "t2", &["INBOX"], "second");
    m.add(3, "t3", &["SENT"], "asked");
    m.labels.insert("Label_9".into(), SNOOZED.into());
}

fn folder(w: &World) -> std::path::PathBuf {
    w.store.folder().to_path_buf()
}

fn rows(db: &Path, sql: &str) -> i64 {
    rusqlite::Connection::open(db).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Overwrites everything after the first page, as a failing disk might.
fn damage(folder: &Path) {
    let path = backup::database(folder);
    drop(rusqlite::Connection::open(&path).unwrap().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)"));
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[4096..].fill(0x5a);
    std::fs::write(&path, bytes).unwrap();
}

#[tokio::test]
async fn an_old_backup_brings_back_your_work_and_sends_nothing() {
    let w = synced(inbox).await;
    let long_ago = 1_000;
    w.store.snooze(&[w.target("first")], 4_000_000_000_000, "user").unwrap();
    w.flush().await;
    w.store.save_snippet(None, "Hi", "Hello {name}").unwrap();
    w.store.add_split("Boss", "from:boss").unwrap();
    w.store.set_setting("zoom", "1.5").unwrap();
    let content = |subject: &str| Content { from: "me@x.test".into(), to: "ann@x.test".into(), subject: subject.into(), ..Content::default() };
    let scheduled = w.store.new_draft(w.account, &content("scheduled"), 0).unwrap();
    assert!(w.store.schedule_draft(scheduled, long_ago, "user").unwrap());
    w.outbox().tend_scheduled(&|_| {}).await.unwrap();
    let queued = w.store.new_draft(w.account, &content("queued"), 0).unwrap();
    assert!(w.store.queue_draft(queued, long_ago, "user").unwrap());
    // An action Gmail hasn't heard of. Replaying it later could undo what you did since.
    w.store.act(&[w.target("second")], &Action::Archive, "user").unwrap();
    w.store.tend().unwrap();
    let (file, made) = backup::list(&folder(&w)).remove(0);

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&backup::database(dir.path())).unwrap());
    store.restore(&file, made).unwrap();
    assert_eq!(store.accounts().unwrap()[0].email, "me@x.test");
    assert_eq!(store.snippets().unwrap()[0].name, "Hi");
    assert_eq!(store.setting("zoom").unwrap().as_deref(), Some("1.5"));
    let drafts = store.drafts(None).unwrap();
    assert_eq!(drafts.len(), 2);
    assert!(drafts.iter().all(|d| d.state == State::Editing && d.pending.is_none() && d.note.contains("check Sent")));

    let writes = w.gmail().writes.len();
    let again = World { store: store.clone(), syncer: Syncer::new(store.clone(), w.account, w.api.clone()), ..w };
    let due = kite_core::logins::now() as i64 * 1000;
    assert_eq!(store.run_timers(again.account, due).unwrap(), 0);
    again.sync().await.unwrap();
    assert_eq!(store.run_timers(again.account, due).unwrap(), 0);
    again.outbox().send_changes(&|_| {}).await.unwrap();
    again.outbox().send_due(due, &|_| {}).await.unwrap();
    again.outbox().tend_scheduled(&|_| {}).await.unwrap();
    assert_eq!(again.gmail().writes.len(), writes, "a restore changes nothing in Gmail");
    assert_eq!(store.splits(None).unwrap().iter().filter(|s| s.name == "Boss").count(), 1);
    assert_eq!(store.reminders(None, false, 10).unwrap()[0].subject, "first", "still snoozed");
    assert!(again.subjects("INBOX").contains(&"second".to_string()), "as Gmail has it");
}

#[tokio::test]
async fn an_overdue_reminder_from_a_backup_waits_for_its_email() {
    let w = synced(inbox).await;
    let content = Content { thread: Some("t3".into()), remind: Some(10_000), ..Content::default() };
    w.write_email(content);
    w.send(1).await;
    w.store.tend().unwrap();
    let (file, made) = backup::list(&folder(&w)).remove(0);
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&backup::database(dir.path())).unwrap());
    store.restore(&file, made).unwrap();
    assert_eq!(store.run_timers(w.account, 20_000).unwrap(), 0, "its email isn't here yet");
    let again = World { store: store.clone(), syncer: Syncer::new(store.clone(), w.account, w.api.clone()), ..w };
    again.sync().await.unwrap();
    assert_eq!(store.run_timers(again.account, 20_000).unwrap(), 1);
    assert!(again.subjects("INBOX").contains(&"asked".to_string()));
}

#[tokio::test]
async fn a_damaged_file_is_set_aside_and_replaced() {
    let w = synced(inbox).await;
    w.store.save_snippet(None, "Hi", "Hello").unwrap();
    w.store.tend().unwrap();
    let folder = folder(&w);
    damage(&folder);
    assert!(matches!(w.store.check(), Err(Error::Damaged)));
    // Nothing more is written, and the good backup isn't replaced by a bad one.
    assert!(matches!(w.store.save_snippet(None, "No", ""), Err(Error::Damaged)));
    assert!(matches!(w.store.tend(), Err(Error::Damaged)));
    assert!(matches!(w.sync().await, Err(Error::Damaged)));

    let (store, note) = backup::open(&folder).unwrap();
    assert!(note.unwrap().contains("downloading again"));
    assert_eq!(store.snippets().unwrap()[0].name, "Hi");
    assert_eq!(store.activity(1).unwrap()[0].what, "Repaired the mail file");
    store.check().unwrap();
    let kept: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("damaged-")).collect();
    assert!(kept.len() == 1 && backup::database(&kept[0].path()).exists(), "the damaged file is kept");
    drop(store);
    let (store, note) = backup::open(&folder).unwrap();
    assert!(note.is_none(), "repaired once");
    let store = Arc::new(store);
    let again = World { store: store.clone(), syncer: Syncer::new(store, w.account, w.api.clone()), ..w };
    again.sync().await.unwrap();
    again.assert_matches_gmail();
}

#[tokio::test]
async fn repair_works_without_a_warning_a_backup_or_a_finished_first_try() {
    let dir = tempfile::tempdir().unwrap();
    // Not a database at all, and no backup.
    std::fs::write(backup::database(dir.path()), vec![7; 9000]).unwrap();
    let (store, note) = backup::open(dir.path()).unwrap();
    assert!(note.unwrap().contains("no backup"));
    store.save_snippet(None, "Hi", "Hello").unwrap();
    store.tend().unwrap();
    drop(store);
    // Stopped halfway: marked, the old file gone, a half-made new one left behind. The newest backup is unreadable too.
    std::fs::remove_file(backup::database(dir.path())).unwrap();
    std::fs::write(dir.path().join("damaged"), "").unwrap();
    std::fs::write(dir.path().join("new.sqlite3"), "junk").unwrap();
    std::fs::write(dir.path().join("backups/kite-9999-01-01.sqlite3"), vec![7; 9000]).unwrap();
    let (store, _) = backup::open(dir.path()).unwrap();
    assert_eq!(store.snippets().unwrap()[0].name, "Hi");
}

#[test]
fn backups_are_daily_and_old_ones_go() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&backup::database(dir.path())).unwrap();
    std::fs::create_dir(dir.path().join("backups")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86_400);
    for day in 10..30 {
        let file = std::fs::File::create(dir.path().join(format!("backups/kite-2020-01-{day}.sqlite3"))).unwrap();
        file.set_modified(old + std::time::Duration::from_secs(day * 86_400)).unwrap();
    }
    std::fs::File::create(dir.path().join("backups/before-version-4.sqlite3")).unwrap().set_modified(old).unwrap();
    store.tend().unwrap();
    store.save_snippet(None, "Later", "x").unwrap();
    store.tend().unwrap();
    let all = backup::list(dir.path());
    assert_eq!(all.len(), 14 + 1, "two weeks, and the one from before the upgrade");
    assert_eq!(rows(&all[0].0, "SELECT count(*) FROM snippets"), 1, "today's is kept up to date");
}

#[tokio::test]
async fn a_full_disk_stops_downloads_until_there_is_room() {
    let w = World::new(inbox).await;
    w.store.keep_free(u64::MAX);
    assert!(matches!(w.sync().await, Err(Error::DiskFull)));
    assert!(w.gmail().downloads.is_empty());
    w.store.keep_free(0);
    w.sync().await.unwrap();
    w.assert_matches_gmail();
}

#[tokio::test]
async fn removing_an_account_leaves_nothing_of_it_and_everything_of_the_other() {
    let w = synced(|m| {
        inbox(m);
        m.add(4, "t4", &["INBOX"], SECRET);
    }).await;
    let other = w.store.add_account("other@x.test").unwrap();
    let mut mail = w.store.thread(w.target("second").thread).unwrap().unwrap().messages.remove(0).mail;
    (mail.from_name, mail.from_addr) = ("Bo".into(), "bo@x.test".into());
    w.store.save(other, &[mail.clone()]).unwrap();
    w.store.snooze(&[w.target(SECRET)], i64::MAX / 2, "user").unwrap();
    let draft = |account, subject: &str| w.store.new_draft(account, &Content { subject: subject.into(), ..Content::default() }, 0).unwrap();
    draft(w.account, SECRET);
    draft(other, "keep me");
    w.store.set_aliases(w.account, &w.api.aliases().await.unwrap()).unwrap();
    w.store.tend().unwrap();
    let before = w.gmail().writes.len();

    w.store.remove_account(w.account).unwrap();
    w.store.save(w.account, &[mail]).unwrap();
    w.store.compact().unwrap();
    assert_eq!(w.gmail().writes.len(), before, "Gmail isn't touched");
    assert_eq!(w.store.accounts().unwrap().iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["other@x.test"]);
    let database = backup::database(&folder(&w));
    for table in ["messages", "threads", "thread_labels", "queue", "labels", "changes", "drafts", "aliases", "timers", "leftovers", "log"] {
        assert_eq!(rows(&database, &format!("SELECT count(*) FROM {table} WHERE account_id={}", w.account)), 0, "{table}");
    }
    for (table, id) in [("bodies", "message_id"), ("files", "message_id"), ("message_labels", "message_id"), ("search", "rowid")] {
        assert_eq!(rows(&database, &format!("SELECT count(*) FROM {table} WHERE {id} NOT IN (SELECT id FROM messages)")), 0, "{table}");
    }
    let mut files = vec![database];
    files.extend(backup::list(&folder(&w)).into_iter().map(|(file, _)| file));
    assert_eq!(files.len(), 2);
    for file in files {
        let bytes = std::fs::read(&file).unwrap();
        assert!(!bytes.windows(SECRET.len()).any(|part| part == SECRET.as_bytes()), "{} still holds deleted mail", file.display());
    }
    assert_eq!(w.subjects(ALL_MAIL), ["second"]);
    assert_eq!(w.store.search(None, "second", 5).unwrap().unwrap().len(), 1);
    assert_eq!(w.store.drafts(None).unwrap()[0].content.subject, "keep me");
    assert_eq!(w.store.people("x.test").unwrap(), ["Bo <bo@x.test>"]);
}

#[tokio::test]
async fn the_activity_list_says_what_happened_without_keeping_what_was_in_it() {
    let w = synced(inbox).await;
    let latest = || w.store.activity(1).unwrap().remove(0);
    w.store.act(&[w.target("first")], &Action::Read, "opened").unwrap();
    assert!(w.store.activity(10).unwrap().is_empty(), "opening an email isn't listed");
    w.flush().await;

    let edits = w.store.act(&[w.target("first"), w.target("second")], &Action::Archive, "user").unwrap();
    let done = latest();
    assert_eq!((done.what.as_str(), done.count, done.who.as_str(), done.waiting, done.subject), ("Marked done", 2, "user", true, None));
    w.flush().await;
    assert!(!latest().waiting, "Gmail has it");
    w.store.undo(&edits).unwrap();
    assert_eq!((latest().what.as_str(), latest().who.as_str()), ("Moved to inbox", "undo"));

    w.store.snooze(&[w.target("first")], i64::MAX / 2, "user").unwrap();
    assert_eq!((latest().what.as_str(), latest().subject.as_deref()), ("Snoozed", Some("first")));
    w.flush().await;
    w.gmail().fail_write = Some((w.gmail_writes(), false, 400));
    w.store.act(&[w.target("second")], &Action::Trash, "user").unwrap();
    assert_eq!(latest().what, "Moved to bin");
    w.flush().await;
    assert!(latest().problem.unwrap().contains("refused"));

    w.write_email(Content::default());
    w.send(1).await;
    assert_eq!(latest().what, "Sent an email");
    let database = backup::database(&folder(&w));
    assert_eq!(rows(&database, "SELECT count(*) FROM log WHERE what || coalesce(problem,'') LIKE '%first%' OR what LIKE '%Hello%'"), 0);
}
