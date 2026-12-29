//! Actions and sending against a fake Gmail mailbox.

mod fake_gmail;

use fake_gmail::{synced, Mailbox};
use kite_core::actions::Action;
use kite_core::compose::{answer, Content, Kind, State};
use kite_core::store::{Filter, MUTED};

fn inbox(m: &mut Mailbox) {
    m.add(1, "t1", &["INBOX", "UNREAD"], "first");
    m.add(2, "t2", &["INBOX"], "second");
    m.add(3, "t1", &["INBOX", "STARRED"], "first again");
    m.add(4, "t4", &["INBOX"], "fourth");
}

#[tokio::test]
async fn every_action_reaches_gmail_and_undo_restores_exactly() {
    for action in [Action::Archive, Action::Star, Action::ToggleRead, Action::Trash, Action::Spam, Action::Mute,
        Action::Labels { add: vec!["Label_9".into()], remove: vec!["INBOX".into()] }]
    {
        let w = synced(inbox).await;
        w.syncer.ensure_label(MUTED).await.unwrap();
        let before = w.gmail().messages.clone();
        let edits = w.store.act(&[w.target("first"), w.target("second")], &action, "user").unwrap();
        assert!(!edits.is_empty());
        assert!(w.flush().await.is_empty());
        assert_ne!(w.gmail().messages, before, "{action:?} did nothing");
        w.assert_matches_gmail();
        w.store.undo(&edits).unwrap();
        w.flush().await;
        assert_eq!(w.gmail().messages, before, "undoing {action:?}");
        w.sync().await.unwrap();
        w.assert_matches_gmail();
        assert_eq!(w.store.changes_waiting().unwrap(), 0);
    }
}

#[tokio::test]
async fn a_reply_that_arrives_while_archiving_stays_in_the_inbox() {
    let w = synced(inbox).await;
    let on_screen = w.target("first");
    w.gmail().add(5, "t1", &["INBOX", "UNREAD"], "wait, one more thing");
    w.sync().await.unwrap();
    w.store.act(&[on_screen], &Action::Archive, "user").unwrap();
    w.flush().await;
    assert!(!w.gmail().has(3, "INBOX") && w.gmail().has(5, "INBOX"));
    assert!(w.subjects("INBOX").contains(&"first".to_string()));
    w.assert_matches_gmail();
}

#[tokio::test]
async fn sync_does_not_undo_an_action_gmail_has_not_heard_of() {
    let w = synced(inbox).await;
    w.store.act(&[w.target("second")], &Action::Archive, "user").unwrap();
    // Something else happens to the same message on another device.
    w.gmail().label(2, &["STARRED"], &[]);
    w.gmail().label(2, &[], &["INBOX"]);
    w.gmail().label(2, &["INBOX"], &[]);
    w.sync().await.unwrap();
    assert!(!w.subjects("INBOX").contains(&"second".to_string()));
    assert!(w.subjects("STARRED").contains(&"second".to_string()));
    // The same when history expires and everything is compared again.
    let end = w.gmail().history.len();
    w.gmail().oldest = end + 1;
    w.gmail().label(4, &["STARRED"], &[]);
    w.gmail().label(4, &["UNREAD"], &[]);
    w.sync().await.unwrap();
    assert!(!w.subjects("INBOX").contains(&"second".to_string()));
    w.flush().await;
    w.sync().await.unwrap();
    w.assert_matches_gmail();
}

#[tokio::test]
async fn a_refused_action_is_taken_back_and_reported() {
    let w = synced(inbox).await;
    w.gmail().fail_write = Some((0, false, 400));
    w.store.act(&[w.target("second")], &Action::Archive, "user").unwrap();
    w.store.act(&[w.target("second")], &Action::Star, "user").unwrap();
    assert_eq!(w.flush().await.len(), 1);
    assert!(w.subjects("INBOX").contains(&"second".to_string()));
    assert!(w.subjects("STARRED").contains(&"second".to_string()), "the later action still counts");
    w.assert_matches_gmail();
}

#[tokio::test]
async fn actions_wait_out_failures_in_order() {
    for done in [false, true] {
        let w = synced(inbox).await;
        w.gmail().fail_write = Some((0, done, 503));
        w.store.act(&[w.target("second")], &Action::Archive, "user").unwrap();
        w.store.act(&[w.target("second")], &Action::Unarchive, "user").unwrap();
        assert!(w.outbox().send_changes(&|_| {}).await.is_err());
        assert_eq!(w.store.changes_waiting().unwrap(), 2);
        w.flush().await;
        assert!(w.gmail().has(2, "INBOX"));
        w.assert_matches_gmail();
    }
}

#[tokio::test]
async fn quick_repeats_are_sent_together() {
    let w = synced(|m| (1..=30).for_each(|n| m.add(n, &format!("t{n}"), &["INBOX"], &format!("mail {n}")))).await;
    for n in 1..=30 {
        w.store.act(&[w.target(&format!("mail {n}"))], &Action::Archive, "user").unwrap();
    }
    w.flush().await;
    assert_eq!(w.gmail().writes, ["POST /messages/batchModify"]);
    w.assert_matches_gmail();
}

#[tokio::test]
async fn muted_conversations_stay_out_of_the_inbox() {
    let w = synced(inbox).await;
    w.syncer.ensure_label(MUTED).await.unwrap();
    w.store.act(&[w.target("second")], &Action::Mute, "user").unwrap();
    w.flush().await;
    w.gmail().add(5, "t2", &["INBOX", "UNREAD"], "still talking");
    w.sync().await.unwrap();
    assert!(!w.subjects("INBOX").contains(&"second".to_string()));
    w.flush().await;
    assert!(!w.gmail().has(5, "INBOX"));
    let muted = w.store.place(None, "MUTED", None, None, 10).unwrap();
    assert_eq!(muted.iter().map(|t| t.subject.as_str()).collect::<Vec<_>>(), ["second"]);
}

#[tokio::test]
async fn places_and_filters() {
    let w = synced(inbox).await;
    let subjects = |label, filter, keep| -> Vec<String> {
        w.store.place(None, label, filter, keep, 10).unwrap().into_iter().map(|t| t.subject).collect()
    };
    assert_eq!(subjects("INBOX", Some(Filter::Unread), None), ["first"]);
    let first = w.target("first");
    w.store.act(&[first], &Action::Read, "user").unwrap();
    assert!(subjects("INBOX", Some(Filter::Unread), None).is_empty());
    assert_eq!(subjects("INBOX", Some(Filter::Unread), Some(first.thread)), ["first"], "what you're reading stays");
    assert!(subjects("DONE", None, None).is_empty());
    w.store.act(&[w.target("fourth")], &Action::Archive, "user").unwrap();
    assert_eq!(subjects("DONE", None, None), ["fourth"]);
}

#[tokio::test]
async fn an_email_is_sent_once_and_a_reply_joins_its_conversation() {
    let w = synced(inbox).await;
    w.gmail().headers.insert(3, vec![("Message-ID".into(), "<orig@x>".into()), ("References".into(), "<root@x>".into())]);
    let thread = w.store.thread(w.target("first").thread).unwrap().unwrap();
    let last = thread.messages.last().unwrap();
    // Forget the headers, as for mail downloaded by the previous version.
    w.store.write_headers_unknown(last.id);
    let reply = answer(Kind::Reply, last, None, &w.store.aliases(w.account).unwrap());
    w.write_email(Content { thread: reply.thread, answers: reply.answers, ..Content::default() });
    assert!(w.send(3).await.is_empty());
    let gmail = w.gmail();
    let sent = gmail.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(gmail.messages[&sent[0]].0, "t1");
    let header = |name: &str| gmail.headers[&sent[0]].iter().find(|(k, _)| k == name).unwrap().1.clone();
    assert_eq!(header("In-Reply-To"), "<orig@x>");
    assert!(header("References").contains("<root@x>") && header("References").contains("<orig@x>"));
    assert!(gmail.drafts.is_empty());
    drop(gmail);
    assert!(w.store.drafts(None).unwrap().is_empty());
}

#[tokio::test]
async fn failing_at_any_step_never_loses_or_repeats_an_email() {
    for status in [500, 503, 429] {
        for step in 0..2 {
            for done in [false, true] {
                let w = synced(inbox).await;
                w.write_email(Content::default());
                w.gmail().fail_write = Some((step, done, status));
                let problems = w.send(4).await;
                assert_eq!(w.gmail().sent().len(), 1, "status {status}, step {step}, done {done}: {problems:?}");
                assert!(w.store.drafts(None).unwrap().is_empty());
                assert!(problems.is_empty());
            }
        }
    }
}

#[tokio::test]
async fn a_refused_email_is_kept_and_can_be_sent_again() {
    for step in 0..2 {
        let w = synced(inbox).await;
        let id = w.write_email(Content::default());
        w.gmail().fail_write = Some((step, false, 400));
        assert_eq!(w.send(3).await.len(), 1);
        let draft = w.store.draft(id).unwrap().unwrap();
        assert_eq!((draft.state, draft.content.html.as_str()), (State::Failed, "Hi"));
        assert!(w.gmail().sent().is_empty() && w.gmail().drafts.is_empty());
        w.store.queue_draft(id, 10_000, "user").unwrap();
        w.send(1).await;
        assert_eq!(w.gmail().sent().len(), 1);
    }
}

#[tokio::test]
async fn an_email_that_may_have_been_sent_is_never_resent_without_asking() {
    // The draft vanishes and no sent copy turns up: deleted on a phone, or sent and then deleted.
    let w = synced(inbox).await;
    let id = w.write_email(Content::default());
    w.gmail().fail_write = Some((1, false, 503));
    assert!(w.outbox().send_due(10_000, &|_| {}).await.is_err());
    let draft = *w.gmail().drafts.keys().next().unwrap();
    let message = w.gmail().drafts.remove(&draft).unwrap();
    w.gmail().delete(message);
    assert_eq!(w.send(3).await.len(), 1);
    assert_eq!(w.store.draft(id).unwrap().unwrap().state, State::Unconfirmed);
    assert!(w.gmail().sent().is_empty());

    // The draft was edited on another device.
    let w = synced(inbox).await;
    let id = w.write_email(Content::default());
    w.gmail().fail_write = Some((1, false, 503));
    assert!(w.outbox().send_due(10_000, &|_| {}).await.is_err());
    let draft = *w.gmail().drafts.keys().next().unwrap();
    w.gmail().add(900, "t900", &["DRAFT"], "edited");
    w.gmail().drafts.insert(draft, 900);
    w.send(3).await;
    assert_eq!(w.store.draft(id).unwrap().unwrap().state, State::Unconfirmed);
    assert!(w.gmail().sent().is_empty());
}

#[tokio::test]
async fn nothing_is_sent_during_the_undo_window_or_after_a_restart() {
    let w = synced(inbox).await;
    let id = w.write_email(Content::default());
    w.outbox().send_due(9_999, &|_| {}).await.unwrap();
    assert!(w.gmail().writes.is_empty());
    assert!(w.store.unqueue_draft(id).unwrap());
    w.send(1).await;
    assert!(w.gmail().writes.is_empty());
    w.store.queue_draft(id, 10_000, "user").unwrap();
    assert_eq!(w.store.reopen_queued().unwrap(), 1);
    w.send(1).await;
    assert!(w.gmail().writes.is_empty());
    assert_eq!(w.store.draft(id).unwrap().unwrap().state, State::Editing);
    w.store.queue_draft(id, 10_000, "user").unwrap();
    w.send(1).await;
    assert!(!w.store.unqueue_draft(id).unwrap(), "too late to undo");
}

#[tokio::test]
async fn an_email_can_skip_the_rest_of_its_undo_window() {
    let w = synced(inbox).await;
    let first = w.write_email(Content::default());
    let last = w.write_email(Content::default());
    w.store.unqueue_draft(last).unwrap();
    w.store.queue_draft(last, 12_000, "user").unwrap();
    assert_eq!(w.store.send_now(5_000).unwrap(), Some(last), "the one sent last");
    w.outbox().send_due(5_000, &|_| {}).await.unwrap();
    assert_eq!(w.gmail().sent().len(), 1);
    assert!(w.store.draft(last).unwrap().is_none() && w.store.draft(first).unwrap().unwrap().state == State::Queued);
    // Scheduled emails keep their time.
    w.store.unqueue_draft(first).unwrap();
    w.store.schedule_draft(first, 90_000, "user").unwrap();
    assert_eq!(w.store.send_now(5_000).unwrap(), None);
}

#[tokio::test]
async fn quitting_sends_what_is_in_its_undo_window_but_nothing_scheduled() {
    let w = synced(inbox).await;
    let emails = [w.write_email(Content::default()), w.write_email(Content::default())];
    let later = w.write_email(Content::default());
    w.store.unqueue_draft(later).unwrap();
    w.store.schedule_draft(later, 90_000, "user").unwrap();
    assert_eq!(w.store.send_all_now(5_000).unwrap(), emails);
    w.outbox().send_due(5_000, &|_| {}).await.unwrap();
    assert_eq!(w.gmail().sent().len(), 2);
    assert!(w.store.send_all_now(5_000).unwrap().is_empty());
    assert_eq!(w.store.draft(later).unwrap().unwrap().state, State::Scheduled);
}

#[tokio::test]
async fn labels_say_whether_they_are_on_every_conversation() {
    let w = synced(|m| {
        m.add(1, "t1", &["INBOX", "Label_red"], "one");
        m.add(2, "t2", &["INBOX"], "two");
    })
    .await;
    let (_, on) = w.store.labels_on(&[w.target("one"), w.target("two")]).unwrap().unwrap();
    assert_eq!((on.get("INBOX"), on.get("Label_red")), (Some(&true), Some(&false)));
    assert!(w.store.labels_on(&[w.target("one")]).unwrap().unwrap().1["Label_red"]);
}

#[tokio::test]
async fn labels_are_created_once() {
    let w = synced(inbox).await;
    let first = w.syncer.ensure_label("Projects").await.unwrap();
    assert_eq!(w.syncer.ensure_label("projects").await.unwrap(), first);
    assert_eq!(w.gmail().labels.len(), 1);
}

#[tokio::test]
async fn big_attachments_arrive_whole_and_in_the_right_conversation() {
    use kite_core::compose::{Attached, Source};
    let w = synced(inbox).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy");
    std::fs::write(&path, vec![b'k'; 3_000_000]).unwrap();
    let file = Attached { name: "big.bin".into(), mime: "application/octet-stream".into(), size: 3_000_000, content_id: None,
        source: Source::Copy { path: path.to_string_lossy().into() } };
    w.write_email(Content { files: vec![file], thread: Some("t1".into()), ..Content::default() });
    assert!(w.send(2).await.is_empty());
    let gmail = w.gmail();
    let (thread, _, raw) = &gmail.messages[&gmail.sent()[0]];
    assert_eq!(thread, "t1");
    assert!(raw.contains("big.bin") && raw.len() > 4_000_000, "{}", raw.len());
    assert!(!path.exists(), "the copy is removed once sent");
}

#[tokio::test]
async fn a_missing_attachment_stops_the_email_and_says_so() {
    use kite_core::compose::{Attached, Source};
    let w = synced(inbox).await;
    let file = Attached { name: "gone.txt".into(), mime: "text/plain".into(), size: 1, content_id: None, source: Source::Copy { path: "/nowhere/gone".into() } };
    let id = w.write_email(Content { files: vec![file], ..Content::default() });
    assert_eq!(w.send(2).await.len(), 1);
    assert_eq!(w.store.draft(id).unwrap().unwrap().state, State::Failed);
    assert!(w.gmail().writes.is_empty());
}
