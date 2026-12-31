//! Sync against a fake Gmail mailbox.

mod fake_gmail;

use fake_gmail::{Mailbox, World};
use kite_core::store::{Store, ALL_MAIL};
use kite_core::sync::{Control, Event, Status};
use kite_core::Error;
use std::collections::BTreeSet;
use std::sync::Arc;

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
    assert!(w.gmail().writes.is_empty(), "sync only reads");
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
    let found = w.syncer.search("mail 3", None).await.map(|(rows, _)| rows).unwrap();
    assert_eq!(found.iter().map(|t| t.subject.as_str()).collect::<Vec<_>>(), ["mail 3"]);
    w.sync().await.unwrap();
    assert_eq!(w.gmail().downloads.len(), 10);
}

#[tokio::test]
async fn details_and_source_come_from_gmail() {
    let w = World::new(ten).await;
    let all = w.syncer.thread_details("t3").await.unwrap();
    assert_eq!((all.len(), all[0].id.as_str(), all[0].header("to")), (1, "m3", Some("me@x.test")));
    assert_eq!(w.syncer.source("m3").await.unwrap(), b"Subject: mail 3\r\n\r\nraw");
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

/// The database your copy of Kite has today must open in the new version with nothing lost.
#[test]
fn mail_from_the_previous_version_survives_the_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kite.sqlite3");
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(include_str!("version_1.sql")).unwrap();
    drop(old);
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        let rows = store.threads(None, "INBOX", 10).unwrap();
        assert_eq!((rows.len(), rows[0].subject.as_str()), (1, "Old mail"));
        assert_eq!(store.cursor(1).unwrap().as_deref(), Some("77"));
        assert_eq!(store.people("ann").unwrap(), ["Ann <ann@x.test>"]);
        let message = store.thread(rows[0].id).unwrap().unwrap().messages.remove(0);
        assert_eq!(store.headers(message.id).unwrap(), None, "asked for again when needed");
        assert_eq!(store.search(None, "hello", 5).unwrap().unwrap().len(), 1);
        while store.count_files(1).unwrap() > 0 {}
    }
}

#[tokio::test]
async fn rows_show_attachments_labels_and_who_wrote_last() {
    let photo: &str = Box::leak("x".repeat(30_000).into_boxed_str());
    let w = World::new(|m| {
        m.labels.insert("Label_red".into(), "Urgent".into());
        m.labels.insert("Label_none".into(), "Plain".into());
        m.add(1, "t1", &["INBOX", "UNREAD", "Label_red"], "https://docs.google.com/document/d/abc/edit");
        m.add(2, "t1", &["INBOX", "Label_none"], "again https://docs.google.com/document/d/abc/edit");
        m.add(3, "t2", &["INBOX"], "plain");
        m.files.insert(2, vec![["Budget.xlsx", "application/xlsx", "attachment", "v1"], ["photo.png", "image/png", "inline; filename=photo.png", photo]]);
    })
    .await;
    w.sync().await.unwrap();
    let rows = || w.store.threads(None, "INBOX", 9).unwrap();
    assert_eq!(rows().iter().map(|r| r.files).collect::<Vec<_>>(), [0, 2], "one file and one Drive link, sent twice");
    let names = || rows()[1].shown.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(), ["Budget.xlsx", "Google Doc"], "the newest first");
    let chips: Vec<_> = rows()[1].labels.iter().map(|l| (l.name.clone(), l.tone.clone())).collect();
    assert_eq!(chips, [("Plain".into(), "lilac".into()), ("Urgent".into(), "rose".into())]);
    assert_eq!(w.store.inbox_unread().unwrap(), [(w.account, 1)]);
    assert!(w.store.labels_without_tone(w.account).unwrap().is_empty(), "each colour is asked for once");

    // As after upgrading a database from before Kite counted.
    rusqlite::Connection::open(w._dir.path().join("kite.sqlite3")).unwrap().execute_batch("UPDATE messages SET files=NULL, links=NULL, shown=NULL; UPDATE threads SET files=0, shown='[0,[]]'").unwrap();
    assert_eq!((w.store.count_files(2).unwrap(), w.store.count_files(2).unwrap(), w.store.count_files(2).unwrap()), (2, 1, 0));
    assert_eq!(rows().iter().map(|r| r.files).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(names(), ["Budget.xlsx", "Google Doc"]);
}

#[tokio::test]
async fn old_mail_learns_what_the_attachment_list_needs() {
    let w = World::new(|m| {
        for n in 1..=3 {
            m.add(n, "t1", &["INBOX"], "mail");
        }
        let photo: &str = Box::leak("x".repeat(30_000).into_boxed_str());
        m.files.insert(1, vec![["Budget.xlsx", "application/xlsx", "attachment", "v1"], ["photo.png", "image/png", "inline; filename=photo.png", photo]]);
        m.files.insert(2, vec![["Budget.xlsx", "application/xlsx", "attachment", "v1"]]);
        m.files.insert(3, vec![["Budget.xlsx", "application/xlsx", "attachment", "v2"], ["site.png", "image/png", "attachment", photo]]);
    })
    .await;
    w.sync().await.unwrap();
    // As in a database from before Kite kept this.
    rusqlite::Connection::open(w._dir.path().join("kite.sqlite3")).unwrap().execute("UPDATE files SET inline=NULL", []).unwrap();
    let id = w.store.threads(None, "INBOX", 1).unwrap()[0].id;
    let list = || {
        let files = kite_core::attachments::list(&w.store.thread(id).unwrap().unwrap().messages);
        files.into_iter().filter(|f| !f.hidden).map(|f| (f.name, f.version)).collect::<Vec<_>>()
    };
    let named = |name: &str, version| (name.to_string(), version);
    assert_eq!(list(), [named("Budget.xlsx", 1), named("photo.png", 1), named("Budget.xlsx", 1), named("Budget.xlsx", 1), named("site.png", 1)]);
    assert!(w.syncer.complete_files(id).await.unwrap());
    assert_eq!(w.store.threads(None, "INBOX", 1).unwrap()[0].files, 4, "the list agrees");
    assert_eq!(list(), [named("Budget.xlsx", 1), named("Budget.xlsx", 1), named("Budget.xlsx", 2), named("site.png", 1)]);
    assert_eq!(w.gmail().fetched, 3, "only files with the same name and size are compared");
    assert!(!w.syncer.complete_files(id).await.unwrap(), "asked once");
    assert_eq!(w.gmail().fetched, 3);
}
