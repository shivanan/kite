//! Mail that stays in Gmail until you ask for it.

mod fake_gmail;

use fake_gmail::{Mailbox, World};
use kite_core::store::{Filter, ALL_MAIL};
use kite_core::sync::{Control, Event, Status};
use std::sync::Arc;

const DAY: i64 = 86_400_000;

fn now() -> i64 {
    kite_core::logins::now() as i64 * 1000
}

/// Number n is 100 - n months old, so 88 and later are from the last year.
fn write(m: &mut Mailbox, n: u32, labels: &[&str]) {
    m.add(n, &format!("t{n}"), labels, &format!("mail {n}"));
    m.dates.insert(n, now() - (100 - n as i64) * 30 * DAY);
}

async fn world(fill: impl FnOnce(&mut Mailbox)) -> World {
    let w = World::new(fill).await;
    w.gmail().page = 200;
    w.store.set_all_mail(false).unwrap();
    w
}

fn long(m: &mut Mailbox) {
    for n in 1..=99 {
        write(m, n, if n == 5 { &["INBOX", "Work"] } else { &["Work"] });
    }
}

impl World {
    fn shown(&self, place: &str, since: Option<i64>) -> usize {
        self.store.place_since(None, place, None, None, 1000, since).unwrap().len()
    }
}

#[tokio::test]
async fn only_the_inbox_and_the_last_year_come_by_themselves() {
    let w = world(|m| {
        long(m);
        m.label(20, &["STARRED"], &[]);
        m.labels.insert("L1".into(), "Kite/Snoozed".into());
        m.label(30, &["L1"], &[]);
        m.label(95, &["TRASH"], &["Work"]);
    })
    .await;
    w.sync().await.unwrap();
    let mut here = w.gmail().downloads.clone();
    here.sort();
    assert_eq!(here, [vec![5, 20, 30], (88..=99).collect()].concat());
    let counts = w.store.counts(w.account).unwrap();
    assert_eq!((counts.messages, counts.downloading, counts.older), (15, 0, 84));
    assert_eq!(w.store.queue(w.account).unwrap().waiting, 0);
    // Changing your mind gets the rest.
    w.store.set_all_mail(true).unwrap();
    assert_eq!(w.store.counts(w.account).unwrap().downloading, 84);
    w.sync().await.unwrap();
    assert_eq!(w.gmail().downloads.len(), 99);
}

#[tokio::test]
async fn scrolling_gets_older_mail_without_gaps() {
    let w = world(long).await;
    w.sync().await.unwrap();
    // Something far older is here too, which must not look like the next one.
    w.syncer.search("mail 10", None).await.unwrap();
    let mut since = w.store.complete_since(None, "Work", None).unwrap();
    assert_eq!(w.shown("Work", since), 12);
    let mut sizes = vec![];
    while let Some(before) = since {
        since = w.syncer.older("Work", None, before).await.unwrap();
        sizes.push(w.shown("Work", since));
    }
    assert_eq!(sizes, [32, 52, 72, 93, 99]);
    assert_eq!(w.gmail().downloads.len(), 99, "nothing twice");
    // Everything is here now, so asking again costs one list.
    assert_eq!(w.syncer.older("Work", None, now() - 365 * DAY).await.unwrap(), None);
    assert_eq!(w.store.complete_since(None, "Work", None).unwrap(), None);
}

#[tokio::test]
async fn places_and_filters_ask_for_what_they_show() {
    let w = world(|m| {
        long(m);
        m.label(40, &["UNREAD"], &[]);
        m.label(41, &["TRASH"], &["Work"]);
    })
    .await;
    w.sync().await.unwrap();
    let before = now() - 365 * DAY;
    for complete in ["INBOX", "SPLIT:1", "STARRED", "DRAFT", "REMINDERS", "MUTED"] {
        assert_eq!(w.store.complete_since(None, complete, None).unwrap(), None, "{complete}");
    }
    let had = w.gmail().downloads.len();
    assert_eq!(w.syncer.older("Work", Some(Filter::Unread), before).await.unwrap(), None);
    assert_eq!(w.gmail().downloads[had..], [40]);
    assert_eq!(w.syncer.older("TRASH", None, before).await.unwrap(), None);
    assert_eq!(w.gmail().downloads[had + 1..], [41]);
    assert!(w.syncer.older("DONE", None, before).await.unwrap().is_some());
    assert!(!w.gmail().downloads.contains(&41) || w.shown(ALL_MAIL, None) == w.gmail().downloads.len() - 1, "not the bin");
}

#[tokio::test]
async fn a_conversation_is_here_completely_or_not_at_all() {
    let w = world(|m| {
        long(m);
        m.labels.insert("L1".into(), "Kite/Snoozed".into());
        // An old conversation with an answer from last month.
        m.add(200, "t7", &["Work"], "answer");
        m.dates.insert(200, now() - 30 * DAY);
    })
    .await;
    w.sync().await.unwrap();
    assert!(w.store.has(w.account, "m7").unwrap());
    // One from today, about something else that is old.
    w.gmail().add(201, "t8", &["INBOX"], "hello again");
    w.gmail().dates.insert(201, now());
    w.sync().await.unwrap();
    assert!(w.store.has(w.account, "m8").unwrap());
    // Snoozing it works, because nothing of it is missing.
    w.store.snooze(&[w.target("mail 8")], now() + 1000, "user").unwrap();
    assert_eq!(w.store.run_timers(w.account, now() + 2000).unwrap(), 1);
}

#[tokio::test]
async fn changed_labels_of_old_mail_dont_download_it() {
    let w = world(long).await;
    w.sync().await.unwrap();
    let had = w.gmail().downloads.len();
    for n in 10..50 {
        w.gmail().label(n, &["Archive 2019"], &["Work"]);
    }
    w.gmail().label(60, &["INBOX"], &[]);
    w.sync().await.unwrap();
    assert_eq!(w.gmail().downloads[had..], [60], "only what is back in the inbox");
    // When asked for, it has today's labels.
    w.syncer.search("mail 12", None).await.unwrap();
    assert_eq!(w.shown("Archive 2019", None), 1);
}

#[tokio::test]
async fn a_kite_that_was_downloading_everything_stops_and_keeps_what_it_has() {
    let w = world(long).await;
    w.store.set_all_mail(true).unwrap();
    w.syncer.catch_up().await.unwrap();
    for _ in 0..4 {
        w.syncer.download().await.unwrap();
    }
    let had = w.store.counts(w.account).unwrap().messages;
    assert!((20..60).contains(&had), "{had}");
    w.store.set_all_mail(false).unwrap();
    w.sync().await.unwrap();
    assert_eq!(w.store.counts(w.account).unwrap().messages, had, "the newest came first, so the year was here");
    // Gmail forgot where Kite was: it compares everything, and still leaves old mail alone.
    w.gmail().oldest = usize::MAX;
    let cursor = w.gmail().history.len();
    w.syncer.catch_up().await.unwrap();
    w.gmail().oldest = cursor;
    w.sync().await.unwrap();
    assert_eq!(w.store.counts(w.account).unwrap().messages, had);
}

#[tokio::test]
async fn more_search_results_come_page_by_page() {
    let w = world(long).await;
    w.gmail().page = 10;
    w.sync().await.unwrap();
    let (mut found, mut page) = (0, None);
    loop {
        let (rows, next) = w.syncer.search("mail", page.as_deref()).await.unwrap();
        found += rows.len();
        page = next;
        if page.is_none() {
            break;
        }
    }
    assert_eq!(found, 99);
}

#[tokio::test]
async fn being_told_to_slow_down_once_is_not_a_problem_to_report() {
    let w = world(long).await;
    w.gmail().fail_after = Some((3, 429));
    let control = Arc::new(Control::default());
    let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(w.syncer.clone().run(control.clone(), move |e| {
        if let Event::Status(s) = e {
            send.send(s).unwrap();
        }
    }));
    while w.gmail().fail_after != Some((0, 429)) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    w.gmail().fail_after = None;
    control.wake.notify_one();
    loop {
        let status = events.recv().await.unwrap();
        assert!(!matches!(status, Status::Retrying { .. }), "{status:?}");
        if status == (Status::UpToDate { failed: 0 }) {
            break;
        }
    }
    task.abort();
}
