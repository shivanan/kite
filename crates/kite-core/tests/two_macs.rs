//! Snoozes and reminders on two Macs with the same account, which only meet in a fake Gmail.

mod fake_gmail;

use fake_gmail::{synced, Mailbox, World};
use kite_core::actions::Action;
use kite_core::compose::Content;
use kite_core::store::{ALL_MAIL, SNOOZED};

const DUE: i64 = 4_000_000_020_000;
const HOUR: i64 = 3_600_000;

fn inbox(m: &mut Mailbox) {
    m.add(1, "t1", &["INBOX"], "first");
    m.add(2, "t2", &["INBOX"], "second");
    m.add(3, "t1", &["SENT"], "my answer");
}

async fn two() -> (World, World) {
    let a = synced(inbox).await;
    a.syncer.ensure_label(SNOOZED).await.unwrap();
    let b = a.another().await;
    b.sync().await.unwrap();
    (a, b)
}

impl World {
    /// Like the running sync at this time. Returns how many conversations came back.
    async fn look(&self, now: i64) -> usize {
        self.sync().await.unwrap();
        let back = self.store.run_timers(self.account, now).unwrap();
        self.store.share_timers(self.account, now).unwrap();
        assert!(self.flush().await.is_empty());
        self.sync().await.unwrap();
        back
    }

    fn waiting(&self) -> Vec<(String, i64)> {
        self.store.reminders(None, false, 10).unwrap().into_iter().map(|t| (t.subject, t.due.unwrap())).collect()
    }

    /// Kite's labels with times on these messages, by name.
    fn times(&self) -> Vec<(u32, String)> {
        let gmail = self.gmail();
        gmail.messages.iter().flat_map(|(n, m)| m.1.iter().map(|l| (*n, gmail.labels.get(l).cloned().unwrap_or_default()))).filter(|(_, l)| l.ends_with("UTC")).collect()
    }

    fn snooze(&self, subject: &str, due: i64) -> kite_core::timers::Changed {
        self.store.snooze(&[self.target(subject)], due, "user").unwrap()
    }
}

#[tokio::test]
async fn a_snooze_is_the_same_on_both_and_returns_once() {
    let (a, b) = two().await;
    a.snooze("first", DUE);
    assert_eq!(a.look(0).await, 0);
    assert_eq!(a.times(), [(3, "Kite/Snoozed/2096-10-02 07:07 UTC".to_string())]);
    assert_eq!(b.look(0).await, 0, "it doesn't come back at once any more");
    assert_eq!(b.waiting(), [("first".to_string(), DUE)]);
    assert!(!b.subjects("INBOX").contains(&"first".to_string()));
    // Nobody sees these labels.
    for w in [&a, &b] {
        assert!(w.store.labels(w.account).unwrap().is_empty());
        assert!(w.store.threads(None, ALL_MAIL, 10).unwrap().iter().all(|t| t.labels.is_empty()));
        assert!(w.store.activity(10).unwrap().iter().all(|e| !e.what.contains("label") && !e.what.is_empty()));
    }
    // B is awake when it is due. A was asleep, and wakes to find it done.
    assert_eq!(b.look(DUE).await, 1);
    assert_eq!(b.subjects("INBOX")[0], "first");
    assert_eq!(a.look(DUE + HOUR).await, 0);
    assert!(a.subjects("INBOX").contains(&"first".to_string()) && a.waiting().is_empty() && a.times().is_empty());
    assert_eq!(a.store.next_timer(a.account).unwrap(), None);
    a.assert_matches_gmail();
    b.assert_matches_gmail();
}

#[tokio::test]
async fn both_returning_it_at_once_does_no_harm() {
    let (a, b) = two().await;
    a.snooze("first", DUE);
    a.look(0).await;
    b.look(0).await;
    for w in [&a, &b] {
        assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 1);
    }
    for w in [&a, &b, &a] {
        assert_eq!(w.look(DUE).await, 0);
        assert!(w.subjects("INBOX").contains(&"first".to_string()) && w.times().is_empty());
    }
}

#[tokio::test]
async fn changing_cancelling_and_deciding_reach_the_other_mac() {
    let (a, b) = two().await;
    a.snooze("first", DUE);
    a.look(0).await;
    b.look(0).await;
    // Later, then earlier, each from the other Mac.
    for (w, other, due) in [(&b, &a, DUE + HOUR), (&a, &b, DUE - HOUR)] {
        w.snooze("first", due);
        w.look(0).await;
        other.look(0).await;
        assert_eq!(other.waiting(), [("first".to_string(), due)]);
        assert_eq!(a.times().len(), 1);
    }
    let (edits, timers) = b.store.cancel_timers(&[b.target("first")], "user").unwrap();
    b.look(0).await;
    assert_eq!(a.look(0).await, 0);
    assert!(a.waiting().is_empty() && a.subjects("INBOX").contains(&"first".to_string()) && a.times().is_empty());
    b.store.undo(&edits).unwrap();
    b.store.undo_timers(&timers).unwrap();
    b.look(0).await;
    a.look(0).await;
    assert_eq!(a.waiting(), b.waiting());
    assert_eq!(a.waiting(), [("first".to_string(), DUE - HOUR)]);
    // Done on one means done on both, also when it would have been due.
    b.store.act(&[b.target("first")], &Action::Archive, "user").unwrap();
    b.look(0).await;
    assert_eq!((a.look(DUE).await, b.look(DUE).await), (0, 0));
    assert!(!a.subjects("INBOX").contains(&"first".to_string()));
}

#[tokio::test]
async fn the_other_mac_may_look_after_any_single_change() {
    // Snoozing, changing the time and cancelling, stopped after each write that reaches Gmail.
    for steps in 1..9 {
        let (a, b) = two().await;
        a.snooze("first", DUE);
        a.snooze("first", DUE + HOUR);
        let from = a.gmail_writes();
        a.gmail().fail_write = Some((from + steps, false, 503));
        let stopped = a.outbox().send_changes(&|_| {}).await.is_err();
        assert_eq!(b.look(0).await, 0, "after {steps}");
        a.gmail().fail_write = None;
        a.look(0).await;
        assert_eq!(b.look(0).await, 0);
        assert_eq!(b.waiting(), [("first".to_string(), DUE + HOUR)], "after {steps}");
        assert!(stopped || steps > 5);
    }
}

#[tokio::test]
async fn it_works_offline_and_undo_leaves_nothing_behind() {
    let (a, b) = two().await;
    let before = a.gmail().messages.clone();
    let (edits, timers) = a.snooze("first", DUE);
    // Gmail has nothing yet, and here it is snoozed already.
    assert_eq!(a.waiting(), [("first".to_string(), DUE)]);
    a.sync().await.unwrap();
    assert_eq!(a.waiting(), [("first".to_string(), DUE)]);
    a.look(0).await;
    // Undone after Gmail made the label, so its ID has changed since.
    a.store.undo(&edits).unwrap();
    a.store.undo_timers(&timers).unwrap();
    a.look(0).await;
    b.look(0).await;
    assert_eq!(a.gmail().messages, before);
    assert!(a.waiting().is_empty() && b.waiting().is_empty());
    // Both Macs use the same new label while offline.
    a.snooze("first", DUE);
    b.snooze("second", DUE);
    a.look(0).await;
    b.look(0).await;
    a.look(0).await;
    assert_eq!(a.waiting().len(), 2);
    assert_eq!(b.waiting().len(), 2);
    assert_eq!(a.gmail().labels.len(), 2, "Kite/Snoozed and one time");
}

#[tokio::test]
async fn a_new_mac_learns_the_times_while_it_downloads() {
    let (a, _) = two().await;
    a.snooze("first", DUE);
    a.look(0).await;
    a.gmail().page = 1;
    let c = a.another().await;
    c.syncer.catch_up().await.unwrap();
    loop {
        let more = c.syncer.download().await.unwrap();
        assert_eq!(c.store.run_timers(c.account, 0).unwrap(), 0);
        if !more {
            break;
        }
    }
    assert_eq!(c.waiting(), [("first".to_string(), DUE)]);
    // Someone answered while every Mac was off: a newer one brings it back instead of sleeping on.
    a.gmail().add(9, "t1", &["INBOX"], "answer");
    let d = a.another().await;
    assert_eq!(d.look(0).await, 1);
    assert_eq!(a.look(0).await, 0);
    assert!(a.waiting().is_empty() && a.times().is_empty() && a.subjects("INBOX").contains(&"first".to_string()));
}

#[tokio::test]
async fn timers_from_before_this_version_are_shared() {
    let (a, b) = two().await;
    a.snooze("first", DUE);
    a.look(0).await;
    // As version 12 left it.
    let (time, id) = { let g = a.gmail(); g.labels.iter().find(|(_, n)| n.ends_with("UTC")).map(|(i, n)| (n.clone(), i.clone())).unwrap() };
    a.api.delete_label(&id).await.unwrap();
    rusqlite::Connection::open(a.store.folder().join("kite.sqlite3")).unwrap()
        .execute_batch(&format!("DELETE FROM message_labels WHERE label='{id}'; DELETE FROM thread_labels WHERE label='{id}'; DELETE FROM labels WHERE id='{id}'; UPDATE timers SET marked=0;")).unwrap();
    assert!(a.times().is_empty());
    assert_eq!(a.look(0).await, 0);
    assert_eq!(a.times(), [(3, time)]);
    b.look(0).await;
    assert_eq!(b.waiting(), a.waiting());
}

#[tokio::test]
async fn a_reminder_is_on_both_until_someone_answers() {
    for (answered, automatic) in [(false, false), (true, false), (true, true)] {
        let (a, b) = two().await;
        // The email goes out now by the clock of the fake, which is in 2023.
        a.write_email(Content { remind: Some(DUE), ..Content::default() });
        assert!(a.send(2).await.is_empty());
        a.look(0).await;
        let sent = a.gmail().sent().into_iter().max().unwrap();
        assert_eq!(a.times(), [(sent, "Kite/Reminder/2096-10-02 07:07 UTC".to_string())]);
        b.look(0).await;
        assert_eq!(b.waiting(), [("Hello".to_string(), DUE)]);
        if answered {
            let thread = a.gmail().messages[&sent].0.clone();
            let headers = [("Subject", "Re: Hello"), ("From", "ann@x.test"), ("Auto-Submitted", if automatic { "auto-replied" } else { "no" })];
            a.gmail().headers.insert(sent + 1, headers.map(|(k, v)| (k.into(), v.into())).to_vec());
            a.gmail().add(sent + 1, &thread, &["INBOX"], "re");
        }
        let returns = !answered || automatic;
        assert_eq!(b.look(DUE).await, returns as usize, "{answered} {automatic}");
        assert_eq!(a.look(DUE).await, 0);
        assert!(a.times().is_empty() && a.waiting().is_empty());
        assert_eq!(a.gmail().has(sent, "INBOX"), !answered);
    }
}

#[tokio::test]
async fn old_times_are_tidied_and_your_own_labels_never_are() {
    let (a, b) = two().await;
    let now = kite_core::logins::now() as i64 * 1000;
    let day = 24 * HOUR;
    a.gmail().labels.extend([("Label_a".into(), "Kite/Snoozed/Later".into()), ("Label_b".into(), "2020-01-01 09:00 UTC".into())]);
    a.gmail().label(2, &["Label_a", "Label_b"], &[]);
    // One that was archived meanwhile, so its time is still on it.
    a.snooze("first", now - 5 * day);
    a.look(0).await;
    a.store.act(&[a.target("first")], &Action::Archive, "user").unwrap();
    a.look(0).await;
    a.syncer.tidy_marks().await.unwrap();
    assert_eq!(a.times().len(), 1 + 1, "not yet");
    b.look(0).await;
    let old = b.store.old_marks(b.account, now + 3 * day).unwrap();
    assert_eq!(old.len(), 1);
    b.api.delete_label(&old[0]).await.unwrap();
    b.store.forget_mark(b.account, &old[0]).unwrap();
    a.look(0).await;
    let names: Vec<String> = a.gmail().labels.values().cloned().collect();
    assert!(names.contains(&"Kite/Snoozed/Later".into()) && names.contains(&"2020-01-01 09:00 UTC".into()) && names.contains(&SNOOZED.into()));
    assert_eq!(names.len(), 3);
    // A change to one so old is never sent, because Gmail would refuse it.
    a.snooze("second", now - 30 * day);
    let writes = a.gmail_writes();
    assert_eq!(a.look(now).await, 1);
    assert!(a.subjects("INBOX").contains(&"second".to_string()), "{:?}", a.gmail().writes[writes..].to_vec());
    a.syncer.tidy_marks().await.unwrap();
    assert!(a.times().iter().all(|(_, n)| n == "2020-01-01 09:00 UTC"));
}
