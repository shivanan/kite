//! Snooze, reminders, scheduled emails, splits and snippets against a fake Gmail mailbox.

mod fake_gmail;

use fake_gmail::{synced, Mailbox, World};
use kite_core::actions::Action;
use kite_core::compose::{Content, State};
use kite_core::outbox::Event;
use kite_core::store::{Filter, SNOOZED};
use std::cell::RefCell;

/// Every message in the fake mailbox is older than this.
const NOW: i64 = 1_800_000_000_000;
const DUE: i64 = NOW + 3_600_000;

fn inbox(m: &mut Mailbox) {
    m.add(1, "t1", &["INBOX"], "first");
    m.add(2, "t2", &["INBOX"], "second");
    m.add(3, "t1", &["SENT"], "my answer");
    m.add(4, "t4", &["INBOX"], "fourth");
}

async fn ready() -> World {
    let w = synced(inbox).await;
    w.syncer.ensure_label(SNOOZED).await.unwrap();
    w
}

fn has_snoozed(w: &World, n: u32) -> bool {
    let label = w.store.label_named(w.account, SNOOZED).unwrap().unwrap();
    w.gmail().has(n, &label)
}

fn due(w: &World) -> Vec<String> {
    w.store.reminders(None, false, 10).unwrap().into_iter().map(|t| t.subject).collect()
}

impl World {
    /// Schedules an email and lets the outbox put it in Gmail's drafts.
    async fn schedule(&self, content: Content) -> i64 {
        let id = self.write_email(content);
        assert!(self.store.unqueue_draft(id).unwrap());
        assert!(self.store.schedule_draft(id, DUE, "user").unwrap());
        self.outbox().tend_scheduled(&|_| {}).await.unwrap();
        id
    }

    /// Like the running outbox at this time, `tries` times over.
    async fn send_at(&self, now: i64, tries: usize) -> (Vec<String>, Vec<String>) {
        let (problems, late) = (RefCell::new(vec![]), RefCell::new(vec![]));
        let report = |e| match e {
            Event::Problem(p) => problems.borrow_mut().push(p),
            Event::Sent(Some(note)) => late.borrow_mut().push(note),
            _ => {}
        };
        for _ in 0..tries {
            let _ = self.outbox().send_due(now, &report).await;
            let _ = self.outbox().tend_scheduled(&report).await;
        }
        (problems.into_inner(), late.into_inner())
    }
}

#[tokio::test]
async fn a_snoozed_conversation_leaves_and_comes_back_on_top() {
    let w = ready().await;
    w.store.snooze(&[w.target("first")], DUE, "user").unwrap();
    w.flush().await;
    assert!(!w.gmail().has(1, "INBOX") && has_snoozed(&w, 1));
    assert_eq!(w.subjects("INBOX"), ["fourth", "second"]);
    assert_eq!(due(&w), ["first"]);
    assert_eq!(w.store.run_timers(w.account, DUE - 1).unwrap(), 0);
    assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 1);
    assert_eq!(w.subjects("INBOX"), ["first", "fourth", "second"]);
    assert_eq!(w.store.threads(None, "INBOX", 1).unwrap()[0].returned, Some(DUE));
    w.flush().await;
    assert!(w.gmail().has(1, "INBOX") && !has_snoozed(&w, 1));
    assert!(!w.gmail().has(3, "INBOX"), "only what was in the inbox returns");
    w.sync().await.unwrap();
    w.assert_matches_gmail();
    assert_eq!(w.store.run_timers(w.account, DUE * 2).unwrap(), 0, "once is enough");
    assert!(due(&w).is_empty());
}

#[tokio::test]
async fn undoing_a_snooze_restores_everything_even_an_earlier_time() {
    let w = ready().await;
    let before = w.gmail().messages.clone();
    let (edits, timers) = w.store.snooze(&[w.target("first")], DUE, "user").unwrap();
    let later_still = DUE + 5 * 60_000 + 5;
    let (more, later) = w.store.snooze(&[w.target("first")], later_still, "user").unwrap();
    assert_eq!(w.store.next_timer(w.account).unwrap(), Some(later_still));
    w.store.undo(&more).unwrap();
    w.store.undo_timers(&later).unwrap();
    assert_eq!(w.store.next_timer(w.account).unwrap(), Some(DUE));
    w.store.undo(&edits).unwrap();
    w.store.undo_timers(&timers).unwrap();
    w.flush().await;
    assert_eq!(w.gmail().messages, before);
    assert_eq!(w.store.next_timer(w.account).unwrap(), None);
}

#[tokio::test]
async fn deciding_about_a_snoozed_conversation_ends_the_snooze() {
    for action in [Action::Archive, Action::Trash, Action::Unarchive] {
        let w = ready().await;
        w.store.snooze(&[w.target("second")], DUE, "user").unwrap();
        let edits = w.store.act(&[w.target("second")], &action, "user").unwrap();
        assert!(due(&w).is_empty(), "{action:?}");
        let inbox = w.subjects("INBOX");
        assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 0, "{action:?}");
        assert_eq!(w.subjects("INBOX"), inbox, "{action:?}");
        w.flush().await;
        assert!(!has_snoozed(&w, 2));
        // Undoing that before it was due snoozes it again.
        let w = ready().await;
        w.store.snooze(&[w.target("second")], DUE, "user").unwrap();
        let again = w.store.act(&[w.target("second")], &action, "user").unwrap();
        assert_eq!(again.len(), edits.len());
        w.store.undo(&again).unwrap();
        assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 1);
        assert!(w.subjects("INBOX").contains(&"second".to_string()));
    }
}

#[tokio::test]
async fn a_reply_wakes_a_snoozed_conversation_early() {
    let w = ready().await;
    w.store.snooze(&[w.target("first")], DUE, "user").unwrap();
    w.flush().await;
    // Your own answer from another device doesn't.
    w.gmail().add(5, "t1", &["SENT"], "from my phone");
    w.sync().await.unwrap();
    assert_eq!(due(&w), ["first"]);
    w.gmail().add(6, "t1", &["INBOX", "UNREAD"], "answer");
    w.sync().await.unwrap();
    assert!(due(&w).is_empty());
    assert_eq!(w.subjects("INBOX")[0], "first");
    w.flush().await;
    assert!(w.gmail().has(1, "INBOX") && !has_snoozed(&w, 1));
    assert_eq!(w.store.next_timer(w.account).unwrap(), None);
}

#[tokio::test]
async fn old_mail_that_downloads_late_wakes_nothing() {
    let w = World::new(|m| {
        m.add(1, "t1", &[], "older part");
        m.add(9, "t1", &["INBOX"], "newer part");
    })
    .await;
    w.syncer.catch_up().await.unwrap();
    w.syncer.download().await.unwrap();
    w.syncer.ensure_label(SNOOZED).await.unwrap();
    assert_eq!(w.store.threads(None, "INBOX", 5).unwrap()[0].count, 1);
    w.store.snooze(&[w.target("newer part")], DUE, "user").unwrap();
    w.flush().await;
    w.sync().await.unwrap();
    assert_eq!(w.store.threads(None, "ALL", 5).unwrap()[0].count, 2);
    assert_eq!(due(&w).len(), 1);
    assert!(w.subjects("INBOX").is_empty());
}

#[tokio::test]
async fn nothing_is_lost_when_the_timer_or_the_label_is() {
    // The label without a timer, as on a new computer: back to the inbox at once.
    let w = ready().await;
    let label = w.store.label_named(w.account, SNOOZED).unwrap().unwrap();
    w.gmail().label(2, &[&label], &["INBOX"]);
    w.sync().await.unwrap();
    assert!(!w.subjects("INBOX").contains(&"second".to_string()));
    assert_eq!(w.store.run_timers(w.account, NOW).unwrap(), 1);
    w.flush().await;
    assert!(w.gmail().has(2, "INBOX") && !has_snoozed(&w, 2));

    // The label removed on another device: you decided, so nothing returns.
    let w = ready().await;
    w.store.snooze(&[w.target("second")], DUE, "user").unwrap();
    w.flush().await;
    w.gmail().label(2, &[], &[&label]);
    w.sync().await.unwrap();
    assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 0);
    assert!(!w.subjects("INBOX").contains(&"second".to_string()));

    // Binned on another device: it stays in the bin.
    let w = ready().await;
    w.store.snooze(&[w.target("second")], DUE, "user").unwrap();
    w.flush().await;
    w.gmail().label(2, &["TRASH"], &[]);
    w.sync().await.unwrap();
    w.store.run_timers(w.account, DUE).unwrap();
    w.flush().await;
    assert!(w.gmail().has(2, "TRASH") && !w.gmail().has(2, "INBOX") && !has_snoozed(&w, 2));
}

#[tokio::test]
async fn a_timer_waits_for_mail_that_is_still_downloading() {
    let w = ready().await;
    let email = w.write_email(Content { remind: Some(DUE), thread: Some("t1".into()), ..Content::default() });
    assert!(w.send(2).await.is_empty());
    w.sync().await.unwrap();
    assert!(w.store.draft(email).unwrap().is_none());
    w.gmail().add(2000, "t1", &["INBOX"], "the answer");
    w.syncer.catch_up().await.unwrap();
    assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 0);
    w.sync().await.unwrap();
    assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), 0, "it was answered");
    assert!(w.store.threads(None, "INBOX", 1).unwrap()[0].returned.is_none());
}

#[tokio::test]
async fn an_unanswered_email_returns_and_an_answer_cancels_the_reminder() {
    for (answer, automatic, returns) in [(false, false, true), (true, false, false), (true, true, true)] {
        let w = ready().await;
        w.write_email(Content { remind: Some(DUE), ..Content::default() });
        assert!(w.send(2).await.is_empty());
        w.sync().await.unwrap();
        let sent = w.gmail().sent().into_iter().max().unwrap();
        let thread = w.gmail().messages[&sent].0.clone();
        assert_eq!(w.store.place(None, "REMINDERS", Some(Filter::NoReply), None, 10).unwrap().len(), 1);
        if answer {
            let headers = [("Subject", "Re: Hello"), ("From", "ann@x.test"), ("Auto-Submitted", if automatic { "auto-replied" } else { "no" })];
            w.gmail().headers.insert(sent + 1, headers.map(|(k, v)| (k.into(), v.into())).to_vec());
            w.gmail().add(sent + 1, &thread, &["INBOX"], "re");
            w.sync().await.unwrap();
        }
        assert_eq!(w.store.run_timers(w.account, DUE).unwrap(), returns as usize, "answer {answer}, automatic {automatic}");
        assert_eq!(w.store.threads(None, "INBOX", 1).unwrap()[0].returned.is_some(), returns);
        w.flush().await;
        assert_eq!(w.gmail().has(sent, "INBOX"), !answer, "with no answer, your own email is what returns");
        w.sync().await.unwrap();
        w.assert_matches_gmail();
    }
}

#[tokio::test]
async fn cancelling_brings_back_a_snooze_and_forgets_a_reminder() {
    let w = ready().await;
    w.store.snooze(&[w.target("second")], DUE, "user").unwrap();
    let (edits, timers) = w.store.cancel_timers(&[w.target("second")], "user").unwrap();
    assert!(w.subjects("INBOX").contains(&"second".to_string()) && due(&w).is_empty());
    w.store.undo(&edits).unwrap();
    w.store.undo_timers(&timers).unwrap();
    assert_eq!(due(&w), ["second"]);
}

#[tokio::test]
async fn a_scheduled_email_waits_in_gmail_and_goes_out_on_time() {
    let w = ready().await;
    let id = w.schedule(Content::default()).await;
    assert_eq!(w.gmail().drafts.len(), 1);
    w.sync().await.unwrap();
    assert!(w.store.place(None, "DRAFT", None, None, 10).unwrap().is_empty(), "listed once, as Kite's own");
    // Restarting must not turn it back into a draft.
    assert_eq!(w.store.reopen_queued().unwrap(), 0);
    w.send_at(DUE - 1, 2).await;
    assert!(w.gmail().sent().len() == 1 && w.store.scheduled().unwrap() == 1);
    let (problems, late) = w.send_at(DUE, 2).await;
    assert!(problems.is_empty() && late.is_empty(), "{problems:?} {late:?}");
    assert_eq!(w.gmail().sent().len(), 2);
    assert!(w.gmail().drafts.is_empty() && w.store.draft(id).unwrap().is_none());

    // Kite was closed at the time.
    w.schedule(Content::default()).await;
    let (_, late) = w.send_at(DUE + 3_600_000, 1).await;
    assert_eq!((w.gmail().sent().len(), late.len()), (3, 1));
}

#[tokio::test]
async fn a_scheduled_email_changed_in_gmail_is_held() {
    for deleted in [true, false] {
        let w = ready().await;
        let id = w.schedule(Content::default()).await;
        let (draft, message) = w.gmail().drafts.iter().map(|(d, m)| (*d, *m)).next().unwrap();
        if deleted {
            w.gmail().drafts.remove(&draft);
            w.gmail().delete(message);
        } else {
            w.gmail().add(5000, "t5000", &["DRAFT"], "edited on my phone");
            w.gmail().drafts.insert(draft, 5000);
        }
        let (problems, _) = w.send_at(DUE, 3).await;
        assert_eq!(problems.len(), 1);
        assert_eq!(w.gmail().sent().len(), 1, "only the one from before");
        let expected = if deleted { State::Failed } else { State::Unconfirmed };
        assert_eq!(w.store.draft(id).unwrap().unwrap().state, expected);
    }
}

#[tokio::test]
async fn failing_at_any_step_sends_a_scheduled_email_exactly_once() {
    for step in 0..2 {
        for done in [false, true] {
            let w = ready().await;
            let before = w.gmail().writes.len();
            let id = w.write_email(Content::default());
            w.store.unqueue_draft(id).unwrap();
            w.store.schedule_draft(id, DUE, "user").unwrap();
            w.gmail().fail_write = Some((before + step, done, 503));
            let _ = w.outbox().tend_scheduled(&|_| {}).await;
            let (problems, _) = w.send_at(DUE, 4).await;
            assert!(problems.is_empty(), "step {step}, done {done}: {problems:?}");
            assert_eq!(w.gmail().sent().len(), 2, "step {step}, done {done}");
        }
    }
}

#[tokio::test]
async fn taking_back_a_scheduled_email_removes_its_copy_but_never_your_edits() {
    for edited in [false, true] {
        let w = ready().await;
        let id = w.schedule(Content::default()).await;
        if edited {
            let draft = *w.gmail().drafts.keys().next().unwrap();
            w.gmail().add(5000, "t5000", &["DRAFT"], "edited on my phone");
            w.gmail().drafts.insert(draft, 5000);
        }
        assert!(w.store.unqueue_draft(id).unwrap());
        w.send_at(DUE, 2).await;
        assert_eq!(w.gmail().drafts.len(), edited as usize);
        assert_eq!(w.gmail().sent().len(), 1);
        let draft = w.store.draft(id).unwrap().unwrap();
        assert_eq!((draft.state, draft.content.html.as_str()), (State::Editing, "Hi"));
    }
}

#[tokio::test]
async fn an_unsent_answer_does_not_change_its_conversation_in_the_list() {
    let w = ready().await;
    let before = w.store.threads(None, "INBOX", 10).unwrap();
    w.schedule(Content { thread: Some("t2".into()), ..Content::default() }).await;
    w.sync().await.unwrap();
    let after = w.store.threads(None, "INBOX", 10).unwrap();
    let look = |rows: &[kite_core::store::ThreadRow]| rows.iter().map(|r| (r.subject.clone(), r.snippet.clone(), r.date, r.count)).collect::<Vec<_>>();
    assert_eq!(look(&before), look(&after));
    let thread = w.store.thread(w.target("second").thread).unwrap().unwrap();
    assert_eq!(thread.messages.len(), 1, "the copy isn't shown as part of the conversation");
}

#[tokio::test]
async fn the_inbox_is_split_and_stays_right_as_mail_changes() {
    let w = synced(|m| {
        m.labels.insert("Label_7".into(), "Big Client".into());
        m.add(1, "t1", &["INBOX", "IMPORTANT"], "invoice for May");
        m.add(2, "t2", &["INBOX", "IMPORTANT", "Label_7"], "hello");
        m.add(3, "t3", &["INBOX"], "newsletter");
        m.add(4, "t4", &["IMPORTANT"], "archived invoice");
    })
    .await;
    w.store.set_gmail_tabs(&["Important".into()]).unwrap();
    let look = || {
        let all = w.store.splits(None).unwrap();
        all.iter().map(|s| (s.name.clone(), w.subjects(&s.label))).collect::<Vec<_>>()
    };
    let is = |expected: &[(&str, &[&str])]| {
        let expected: Vec<_> = expected.iter().map(|(n, s)| (n.to_string(), s.iter().map(|s| s.to_string()).collect::<Vec<_>>())).collect();
        assert_eq!(look(), expected);
    };
    is(&[("Important", &["hello", "invoice for May"]), ("Other", &["newsletter"])]);
    w.store.add_split("Client", "label:big-client").unwrap();
    let invoices = w.store.add_split("Invoices", "subject:invoice from:@x.test").unwrap();
    is(&[("Important", &[]), ("Client", &["hello"]), ("Invoices", &["invoice for May"]), ("Other", &["newsletter"])]);
    w.gmail().add(5, "t5", &["INBOX"], "invoice for June");
    w.gmail().label(2, &[], &["Label_7"]);
    w.gmail().label(3, &["IMPORTANT"], &[]);
    w.sync().await.unwrap();
    is(&[("Important", &["newsletter", "hello"]), ("Client", &[]), ("Invoices", &["invoice for June", "invoice for May"]), ("Other", &[])]);
    w.store.act(&[w.target("invoice for May")], &Action::Archive, "user").unwrap();
    w.store.remove_split(invoices).unwrap();
    is(&[("Important", &["newsletter", "hello"]), ("Client", &[]), ("Other", &["invoice for June"])]);
    for bad in ["", "before:2020", "-news", " "] {
        assert!(w.store.add_split("Bad", bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn gmails_own_tabs_are_there_if_you_want_them() {
    let w = synced(|m| {
        m.add(1, "t1", &["INBOX", "IMPORTANT", "CATEGORY_PROMOTIONS"], "offer you like");
        m.add(2, "t2", &["INBOX", "CATEGORY_PROMOTIONS"], "offer");
        m.add(3, "t3", &["INBOX", "CATEGORY_UPDATES"], "receipt");
        m.add(4, "t4", &["INBOX"], "note to self");
        // It began as an update, and somebody wrote back.
        m.add(5, "t5", &["INBOX", "CATEGORY_UPDATES"], "ticket");
        m.add(6, "t5", &["INBOX", "CATEGORY_PERSONAL"], "ticket");
    })
    .await;
    let look = || w.store.splits(None).unwrap().iter().map(|s| format!("{}: {}", s.name, w.subjects(&s.label).join(", "))).collect::<Vec<_>>();
    let choose = |names: &[&str]| w.store.set_gmail_tabs(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
    let on = || w.store.gmail_tabs().unwrap().into_iter().filter(|t| t.on).map(|t| t.name).collect::<Vec<_>>();
    let before = look();
    assert_eq!(before, ["Primary: ticket, note to self", "Other: receipt, offer, offer you like"], "what Kite starts with");
    assert_eq!(on(), ["Primary"]);
    choose(&["Updates", "Promotions", "Important"]);
    assert_eq!(on(), ["Important", "Promotions", "Updates"]);
    assert_eq!(look(), ["Important: offer you like", "Promotions: offer", "Updates: receipt", "Other: ticket, note to self"]);
    // New mail and moves in Gmail go to the right one.
    w.gmail().add(7, "t7", &["INBOX", "CATEGORY_PROMOTIONS"], "sale");
    w.gmail().label(3, &["CATEGORY_PROMOTIONS"], &["CATEGORY_UPDATES"]);
    w.sync().await.unwrap();
    assert_eq!(look(), ["Important: offer you like", "Promotions: sale, receipt, offer", "Updates: ", "Other: ticket, note to self"]);
    // Your own part still goes first, and with all of them there is no "Other".
    w.store.add_split("Sales", "subject:sale").unwrap();
    choose(&["Primary", "Promotions", "Social", "Updates", "Forums"]);
    assert!(!on().contains(&"Important"));
    // It can come back, and is first again.
    choose(&["Primary", "Promotions", "Social", "Updates", "Forums", "Important"]);
    assert_eq!(look(), ["Important: offer you like", "Sales: sale", "Primary: ticket, note to self", "Promotions: receipt, offer", "Social: ", "Updates: ", "Forums: "]);
    assert_eq!(w.store.search(None, "category:promotions", 10).unwrap().unwrap().len(), 4);
    // A category Gmail may add one day must not hide an email.
    w.gmail().add(8, "t8", &["INBOX", "CATEGORY_NEW"], "surprise");
    w.sync().await.unwrap();
    assert_eq!(look()[2], "Primary: surprise, ticket, note to self");
    let sales = w.store.splits(None).unwrap()[1].id;
    w.store.remove_split(sales).unwrap();
    choose(&["Primary"]);
    assert_eq!(look(), ["Primary: surprise, ticket, note to self", "Other: sale, receipt, offer, offer you like"]);
    choose(&[]);
    assert!(look().is_empty(), "one list");
}

#[tokio::test]
async fn snippets_are_cleaned_and_names_are_unique() {
    let w = ready().await;
    w.store.save_snippet(None, "Thanks", "Hi {first name}<script>x()</script>").unwrap();
    assert!(w.store.save_snippet(None, "thanks", "again").is_err());
    let one = w.store.snippets().unwrap().remove(0);
    assert_eq!(one.html, "Hi {first name}");
    w.store.save_snippet(Some(one.id), "Thank you", "Bye").unwrap();
    assert_eq!(w.store.snippets().unwrap()[0].name, "Thank you");
    w.store.delete_snippet(one.id).unwrap();
    assert!(w.store.snippets().unwrap().is_empty());
}
