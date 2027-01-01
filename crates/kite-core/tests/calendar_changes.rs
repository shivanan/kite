//! Adding, changing and deleting events against a fake Google Calendar, with a failure at every step.

mod fake_calendar;

use fake_calendar::{on, Server, Trouble, World};
use kite_core::event_changes::{Change, EventChange, Fields, Undone, Which, UNDO};
use kite_core::Error;
use serde_json::{json, Value};

const ME: &str = "me@x.test";
const FAMILY: &str = "family";
const NOW: i64 = 1_000_000;
const LATER: i64 = NOW + UNDO;

fn guests() -> Value {
    json!([{"email": ME, "self": true, "organizer": true, "responseStatus": "accepted"}, {"email": "ann@x.test", "displayName": "Ann Lee", "responseStatus": "needsAction"}])
}

fn some(s: &mut Server) {
    s.page = 50;
    s.calendar(FAMILY);
    let etag = |mut event: Value, etag: &str| {
        event["etag"] = etag.into();
        event["organizer"] = json!({"self": true});
        event
    };
    s.calendar(ME).put("lunch", etag(on(5, "lunch"), "a"));
    let mut review = etag(on(6, "review"), "b");
    review["attendees"] = guests();
    s.calendar(ME).put("review", review);
    let mut weekly = etag(on(4, "weekly"), "c");
    weekly["recurrence"] = json!(["RRULE:FREQ=WEEKLY;COUNT=4"]);
    s.calendar(ME).put("weekly", weekly);
    let mut theirs = etag(on(7, "theirs"), "d");
    theirs["organizer"] = json!({"email": "bo@y.test", "displayName": "Bo"});
    theirs["attendees"] = guests();
    s.calendar(ME).put("theirs", theirs);
    s.calendar("holidays").access = "reader";
    s.calendar("holidays").put("day", on(1, "New Year"));
}

async fn ready() -> World {
    let w = World::new(some).await;
    w.sync().await.unwrap();
    w
}

fn title(title: &str) -> Fields {
    Fields { title: Some(title.into()), ..Fields::default() }
}

fn day(from: u32) -> Fields {
    Fields { start: Some(format!("2027-01-{from:02}")), end: Some(format!("2027-01-{:02}", from + 1)), ..Fields::default() }
}

fn change(w: &World, name: &str, on: u32, which: Which, fields: &Fields, notify: bool) -> Vec<EventChange> {
    let (id, key) = w.find(name, on);
    w.store.change_event(id, &key, which, fields, notify, NOW).unwrap()
}

fn delete(w: &World, name: &str, on: u32, which: Which, notify: bool) -> Vec<EventChange> {
    let (id, key) = w.find(name, on);
    w.store.delete_event(id, &key, which, notify, NOW).unwrap()
}

fn answer(w: &World, name: &str, on: u32, which: Which, answer: &str, notify: bool) -> Vec<EventChange> {
    let (id, key) = w.find(name, on);
    w.store.answer_event(id, &key, which, answer, notify, NOW).unwrap()
}

/// What somebody else sees: the titles on each day, worked out by a second Kite that has only read.
async fn at_google(w: &World) -> Vec<String> {
    let other = World::new(|s| {
        s.page = 50;
        for (id, from) in &w.google().calendars {
            let to = s.calendar(id);
            to.access = from.access;
            for (id, event) in &from.events {
                to.put(id, event.clone());
            }
        }
    }).await;
    other.sync().await.unwrap();
    other.january()
}

type Step = fn(&World);

/// Everything you can do, what should be left, and what guests should hear.
const STEPS: [(&str, Step, &[&str], &[&str]); 13] = [
    ("add", |w| {
        let fields = Fields { calendar: Some(w.calendar_id(ME)), title: Some("new".into()), guests: Some(vec!["Ann <ann@x.test>".into()]), ..day(12) };
        w.store.add_event(&fields, true, NOW).unwrap();
    }, &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly", "12 new", "18 weekly", "25 weekly"], &["invited to new"]),
    ("change", |w| drop(change(w, "review", 6, Which::One, &Fields { title: Some("better".into()), ..day(8) }, true)),
        &["01 New Year", "04 weekly", "05 lunch", "07 theirs", "08 better", "11 weekly", "18 weekly", "25 weekly"], &["change to better"]),
    ("change quietly", |w| drop(change(w, "review", 6, Which::One, &title("quiet"), false)),
        &["01 New Year", "04 weekly", "05 lunch", "06 quiet", "07 theirs", "11 weekly", "18 weekly", "25 weekly"], &[]),
    ("delete", |w| drop(delete(w, "review", 6, Which::One, true)),
        &["01 New Year", "04 weekly", "05 lunch", "07 theirs", "11 weekly", "18 weekly", "25 weekly"], &["cancelled review"]),
    ("move this one", |w| drop(change(w, "weekly", 11, Which::One, &day(13), false)),
        &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "13 weekly", "18 weekly", "25 weekly"], &[]),
    ("delete this one", |w| drop(delete(w, "weekly", 18, Which::One, false)),
        &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly", "25 weekly"], &[]),
    ("this and following", |w| drop(change(w, "weekly", 18, Which::Following, &Fields { title: Some("later".into()), ..day(19) }, false)),
        &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly", "19 later", "26 later"], &[]),
    ("delete this and following", |w| drop(delete(w, "weekly", 18, Which::Following, false)),
        &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly"], &[]),
    ("move all", |w| drop(change(w, "weekly", 11, Which::All, &day(12), false)),
        &["01 New Year", "05 lunch", "05 weekly", "06 review", "07 theirs", "12 weekly", "19 weekly", "26 weekly"], &[]),
    ("delete all", |w| drop(delete(w, "weekly", 11, Which::All, false)),
        &["01 New Year", "05 lunch", "06 review", "07 theirs"], &[]),
    ("another calendar and title", |w| drop(change(w, "lunch", 5, Which::One, &Fields { calendar: Some(w.calendar_id(FAMILY)), ..title("picnic") }, false)),
        &["01 New Year", "04 weekly", "05 picnic", "06 review", "07 theirs", "11 weekly", "18 weekly", "25 weekly"], &[]),
    ("answer", |w| drop(answer(w, "theirs", 7, Which::One, "maybe", true)),
        &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly", "18 weekly", "25 weekly"], &["change to theirs"]),
    ("several, one after the other", |w| {
        change(w, "weekly", 11, Which::One, &title("odd"), false);
        change(w, "weekly", 4, Which::All, &title("series"), false);
        change(w, "lunch", 5, Which::One, &day(9), false);
        change(w, "lunch", 9, Which::One, &title("late lunch"), false);
    }, &["01 New Year", "04 series", "06 review", "07 theirs", "09 late lunch", "11 odd", "18 series", "25 series"], &[]),
];

#[tokio::test]
async fn everything_shows_at_once_and_reaches_google_after_ten_seconds() {
    for (what, step, left, emails) in STEPS {
        let w = ready().await;
        let before = w.january();
        step(&w);
        assert_eq!(w.january(), left, "{what}: shown at once");
        w.send(LATER - 1).await.0.unwrap();
        assert!(w.google().writes.is_empty(), "{what}: too early");
        assert_eq!(at_google(&w).await, before, "{what}");
        // Reading meanwhile, even from the beginning, must not bring the old version back.
        w.google().calendar(ME).oldest = usize::MAX;
        w.sync().await.unwrap();
        w.google().calendar(ME).oldest = 0;
        assert_eq!(w.january(), left, "{what}: after reading everything again");

        let (sent, said) = w.send(LATER).await;
        sent.unwrap();
        assert!(said.is_empty(), "{what}: {said:?}");
        assert_eq!(w.january(), left, "{what}: once sent");
        assert_eq!(at_google(&w).await, left, "{what}: at Google");
        assert_eq!(w.google().emails, emails, "{what}");
        assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0);
        w.sync().await.unwrap();
        assert_eq!(w.january(), left, "{what}: after reading it back");
        assert!(w.store.agenda("2027-01-01".parse().unwrap(), "2027-01-31".parse().unwrap(), 0).unwrap().iter().all(|e| !e.waiting), "{what}");
    }
}

#[tokio::test]
async fn a_failure_at_any_request_loses_doubles_and_emails_nothing_wrong() {
    let all = STEPS.map(|(what, step, left, emails)| async move {
        for trouble in [Trouble::Before, Trouble::After] {
            for at in 0..20 {
                let w = ready().await;
                step(&w);
                w.google().trouble = Some((at, trouble));
                let (first, _) = w.send(LATER).await;
                if w.google().trouble.take().is_some() {
                    first.unwrap();
                    assert!(at > 0);
                    break;
                }
                assert!(first.is_err(), "{what}");
                assert_eq!(w.january(), left, "{what}: still shown after {trouble:?} at {at}");
                // Kite may read in between, or not.
                if at % 2 == 0 {
                    w.sync().await.unwrap();
                    assert_eq!(w.january(), left, "{what}: read after {trouble:?} at {at}");
                }
                let (second, said) = w.send(LATER).await;
                second.unwrap();
                assert!(said.is_empty(), "{what}: {said:?} after {trouble:?} at {at}");
                assert_eq!(at_google(&w).await, left, "{what}: {trouble:?} at {at}");
                assert_eq!(w.google().emails, emails, "{what}: {trouble:?} at {at}");
                w.sync().await.unwrap();
                assert_eq!(w.january(), left, "{what}: {trouble:?} at {at}");
            }
        }
    });
    futures_util::future::join_all(all).await;
}

/// Those of `STEPS` that return what they did, for undo.
async fn undoing(sent: bool) {
    type Do = fn(&World) -> Vec<EventChange>;
    let all: [(&str, Do); 6] = [
        ("add", |w| w.store.add_event(&Fields { calendar: Some(w.calendar_id(ME)), ..day(12) }, false, NOW).unwrap()),
        ("change", |w| change(w, "review", 6, Which::One, &Fields { title: Some("x".into()), guests: Some(vec!["cy@x.test".into()]), ..day(8) }, false)),
        ("this one", |w| change(w, "weekly", 11, Which::One, &day(13), false)),
        ("following", |w| change(w, "weekly", 18, Which::Following, &title("later"), false)),
        ("all", |w| change(w, "weekly", 18, Which::All, &day(19), false)),
        ("calendar", |w| change(w, "lunch", 5, Which::One, &Fields { calendar: Some(w.calendar_id(FAMILY)), ..title("y") }, false)),
    ];
    for (what, act) in all {
        let w = ready().await;
        let before = w.january();
        let done = act(&w);
        assert_ne!(w.january(), before, "{what}");
        if sent {
            w.send(LATER).await.0.unwrap();
        }
        assert_eq!(w.store.undo_events(&done, LATER).unwrap(), Undone::Yes, "{what}");
        assert_eq!(w.january(), before, "{what}: undone here");
        let (result, said) = w.send(LATER).await;
        result.unwrap();
        assert!(said.is_empty(), "{what}: {said:?}");
        assert_eq!(at_google(&w).await, before, "{what}: undone at Google");
        assert_eq!(w.google().writes.is_empty(), !sent, "{what}");
        assert!(w.google().emails.is_empty(), "{what}");
        w.sync().await.unwrap();
        assert_eq!(w.january(), before, "{what}: read back");
        let review = w.google().calendar(ME).events["review"].clone();
        assert!(review["attendees"].as_array().unwrap().iter().any(|g| g["email"] == "ann@x.test"), "{what}: {review}");
    }
}

#[tokio::test]
async fn undo_in_time_means_google_never_hears_of_it() {
    undoing(false).await;
}

#[tokio::test]
async fn undo_after_sending_puts_it_back() {
    undoing(true).await;
}

#[tokio::test]
async fn undo_says_when_it_is_too_late() {
    let w = ready().await;
    let told = change(&w, "review", 6, Which::One, &title("told"), true);
    let gone = delete(&w, "lunch", 5, Which::One, false);
    let mine = change(&w, "weekly", 4, Which::All, &title("mine"), false);
    w.send(LATER).await.0.unwrap();
    w.google().calendar(ME).events.get_mut("weekly").unwrap()["summary"] = "somebody's".into();
    let again = w.google().calendar(ME).events["weekly"].clone();
    w.google().calendar(ME).put("weekly", again);
    w.sync().await.unwrap();
    for (changes, says) in [(told, "guests"), (gone, "deleted"), (mine, "changed since")] {
        let Undone::TooLate(why) = w.store.undo_events(&changes, LATER).unwrap() else { panic!("{says}") };
        assert!(why.contains(says), "{why}");
    }
    assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0);
}

/// Somebody else changes an event in Google Calendar.
fn elsewhere(w: &World, id: &str, etag: &str, fields: Value) {
    let mut g = w.google();
    let mut event = g.calendar(ME).events[id].clone();
    event.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    event["etag"] = etag.into();
    g.calendar(ME).put(id, event);
}

#[tokio::test]
async fn changes_to_different_things_are_both_kept() {
    for read_first in [false, true] {
        let w = ready().await;
        change(&w, "review", 6, Which::One, &Fields { guests: Some(vec!["ann@x.test".into(), "cy@x.test".into()]), ..title("mine") }, false);
        let mut answered = guests();
        answered[1]["responseStatus"] = "accepted".into();
        elsewhere(&w, "review", "z", json!({"location": "Room 4", "attendees": answered}));
        if read_first {
            w.sync().await.unwrap();
        }
        let (result, said) = w.send(LATER).await;
        result.unwrap();
        assert!(said.is_empty(), "{said:?}");
        let event = w.google().calendar(ME).events["review"].clone();
        assert_eq!((event["summary"].as_str(), event["location"].as_str()), (Some("mine"), Some("Room 4")));
        assert_eq!(event["attendees"].as_array().unwrap().len(), 3);
        assert_eq!(event["attendees"][1]["responseStatus"], "accepted", "Ann's answer isn't lost: {event}");
    }
}

#[tokio::test]
async fn changes_to_the_same_thing_are_for_you_to_choose() {
    for (mine, left) in [(true, "05 mine"), (false, "05 theirs too")] {
        let w = ready().await;
        change(&w, "lunch", 5, Which::One, &title("mine"), false);
        elsewhere(&w, "lunch", "z", json!({"summary": "theirs too"}));
        let (result, said) = w.send(LATER).await;
        result.unwrap();
        assert_eq!(said, ["conflict"]);
        assert!(w.january().contains(&"05 theirs too".to_string()), "theirs is shown until you choose");
        let conflict = w.store.event_conflicts().unwrap().remove(0);
        assert_eq!(conflict.fields, [("Title", "mine".to_string(), "theirs too".to_string())]);
        assert!(w.google().writes.is_empty());
        // It is still there after a restart, and nothing goes out by itself.
        w.send(LATER * 2).await.0.unwrap();
        assert_eq!(w.store.event_conflicts().unwrap().len(), 1);

        w.store.resolve_conflict(conflict.id, mine).unwrap();
        w.send(LATER).await.0.unwrap();
        assert!(w.store.event_conflicts().unwrap().is_empty());
        assert!(w.january().contains(&left.to_string()), "{:?}", w.january());
        assert_eq!(at_google(&w).await, w.january());
    }
}

#[tokio::test]
async fn deleting_something_that_changed_asks_first() {
    let w = ready().await;
    delete(&w, "lunch", 5, Which::One, false);
    elsewhere(&w, "lunch", "z", json!({"start": {"date": "2027-01-15"}, "end": {"date": "2027-01-16"}}));
    assert_eq!(w.send(LATER).await.1, ["conflict"]);
    let conflict = w.store.event_conflicts().unwrap().remove(0);
    assert!(conflict.deleted && w.january().contains(&"15 lunch".to_string()));
    w.store.resolve_conflict(conflict.id, true).unwrap();
    w.send(LATER).await.0.unwrap();
    assert!(!at_google(&w).await.iter().any(|e| e.contains("lunch")));
}

#[tokio::test]
async fn a_split_that_cannot_be_finished_leaves_no_doubles() {
    // Somebody ends the series earlier while Kite splits it, and you keep their version.
    let w = ready().await;
    change(&w, "weekly", 18, Which::Following, &title("later"), false);
    elsewhere(&w, "weekly", "z", json!({"recurrence": ["RRULE:FREQ=WEEKLY;COUNT=2"]}));
    assert_eq!(w.send(LATER).await.1, ["conflict"]);
    let id = w.store.event_conflicts().unwrap().remove(0).id;
    w.store.resolve_conflict(id, false).unwrap();
    w.send(LATER).await.0.unwrap();
    let left = ["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 weekly"];
    assert_eq!(at_google(&w).await, left);
    assert_eq!(w.january(), left);

    // Or deletes it.
    let w = ready().await;
    change(&w, "weekly", 18, Which::Following, &title("later"), false);
    w.google().calendar(ME).delete("weekly");
    let (result, said) = w.send(LATER).await;
    result.unwrap();
    assert!(said[0].contains("deleted"), "{said:?}");
    assert_eq!(at_google(&w).await, ["01 New Year", "05 lunch", "06 review", "07 theirs"]);
    assert_eq!(w.january(), at_google(&w).await);
}

#[tokio::test]
async fn dates_changed_earlier_go_with_the_part_they_belong_to() {
    for following in ["delete", "change"] {
        let w = ready().await;
        change(&w, "weekly", 11, Which::One, &title("early"), false);
        change(&w, "weekly", 25, Which::One, &day(26), false);
        w.send(LATER).await.0.unwrap();
        assert!(w.january().contains(&"26 weekly".to_string()));
        let left: &[&str] = if following == "delete" {
            delete(&w, "weekly", 18, Which::Following, false);
            &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 early"]
        } else {
            change(&w, "weekly", 18, Which::Following, &title("later"), false);
            &["01 New Year", "04 weekly", "05 lunch", "06 review", "07 theirs", "11 early", "18 later", "25 later"]
        };
        assert_eq!(w.january(), left, "{following}: at once");
        w.send(LATER).await.0.unwrap();
        assert_eq!(w.january(), left, "{following}: once sent");
    }
}

#[tokio::test]
async fn what_google_refuses_is_put_back_and_explained() {
    for (what, step, ..) in STEPS {
        let w = ready().await;
        let before = w.january();
        step(&w);
        for name in [ME, FAMILY] {
            w.google().calendar(name).access = "reader";
        }
        let (result, said) = w.send(LATER).await;
        result.unwrap();
        assert!(said.iter().all(|s| s.contains("refused")) && !said.is_empty(), "{what}: {said:?}");
        assert_eq!(w.january(), before, "{what}");
        assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0, "{what}");
        let activity = format!("{:?}", w.store.activity(20).unwrap());
        assert!(activity.contains("refused"), "{activity}");
        for secret in ["better", "review", "lunch", "ann@", "picnic", "weekly"] {
            assert!(!activity.contains(secret), "{what}: the activity list says {secret}: {activity}");
        }
    }
}

#[tokio::test]
async fn an_event_deleted_elsewhere_stays_deleted() {
    let w = ready().await;
    change(&w, "lunch", 5, Which::One, &title("mine"), false);
    delete(&w, "review", 6, Which::One, false);
    w.google().calendar(ME).delete("lunch");
    w.google().calendar(ME).delete("review");
    let (result, said) = w.send(LATER).await;
    result.unwrap();
    assert_eq!(said.len(), 1, "deleting something that is gone needs no words: {said:?}");
    assert_eq!(w.january(), at_google(&w).await);
    assert!(w.google().writes.is_empty());
}

#[tokio::test]
async fn what_you_may_not_change_says_so() {
    let w = ready().await;
    let says = |result: kite_core::Result<Vec<EventChange>>, words: &str| match result {
        Err(Error::Unusable(why)) => assert!(why.contains(words), "{why}"),
        other => panic!("{words}: {other:?}"),
    };
    let (id, key) = w.find("New Year", 1);
    says(w.store.change_event(id, &key, Which::One, &title("x"), false, NOW), "only look");
    says(w.store.delete_event(id, &key, Which::One, false, NOW), "only look");
    says(w.store.add_event(&Fields { calendar: Some(w.calendar_id("holidays")), ..day(2) }, false, NOW), "only look");
    let (id, key) = w.find("theirs", 7);
    says(w.store.change_event(id, &key, Which::One, &title("x"), false, NOW), "person who made");
    assert_eq!(w.store.event_form(id, &key).unwrap().owner.as_deref(), Some("Bo"));
    // But you may copy it, and then it is yours.
    let copy = w.store.event_copy(id, &key).unwrap();
    assert_eq!((copy.title.as_str(), copy.owner, copy.meet), ("theirs", None, Some(false)));
    assert!(copy.guests[0].contains("Bo") || copy.guests[0].contains("bo@"), "{:?}", copy.guests);
    let (holiday, day_key) = w.find("New Year", 1);
    let copy = w.store.event_copy(holiday, &day_key).unwrap();
    assert!(copy.title.contains("New Year") && copy.guests.is_empty(), "{:?}", copy.guests);
    let (id, key) = w.find("lunch", 5);
    says(w.store.change_event(id, &key, Which::One, &Fields { guests: Some(vec!["nobody".into()]), ..title("x") }, false, NOW), "email address");
    says(w.store.change_event(id, &key, Which::One, &Fields { start: Some("2027-01-09".into()), end: Some("2027-01-09".into()), ..title("x") }, false, NOW), "end after");
    assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0);
    assert!(w.store.change_event(id, &key, Which::One, &title("lunch"), false, NOW).unwrap().is_empty(), "nothing is different");
}

#[tokio::test]
async fn whole_days_you_add_leave_you_free_as_in_google() {
    let w = ready().await;
    let add = |name: &str, start: &str, end: &str| {
        w.store.add_event(&Fields { calendar: Some(w.calendar_id(ME)), start: Some(start.into()), end: Some(end.into()), ..title(name) }, false, NOW).unwrap();
    };
    add("holiday", "2027-01-12", "2027-01-13");
    add("call", "2027-01-12T10:00", "2027-01-12T11:00");
    w.send(LATER).await.0.unwrap();
    let mut google = w.google();
    let mut free = |name: &str| google.calendar(ME).events.values().find(|e| e["summary"] == name).unwrap()["transparency"].clone();
    assert_eq!((free("holiday"), free("call")), ("transparent".into(), serde_json::Value::Null));
}

#[tokio::test]
async fn the_email_an_event_came_from_is_known_here_only() {
    let w = ready().await;
    w.store.save(w.account, &[kite_core::mail::Mail { gmail_id: "m1".into(), thread_id: "secret-thread".into(), subject: "The plan".into(), ..Default::default() }]).unwrap();
    let thread = w.store.place(None, "ALL", None, None, 9).unwrap()[0].id;
    let fields = Fields { calendar: Some(w.calendar_id(ME)), rule: Some("FREQ=WEEKLY;COUNT=3".into()), ..title("plan") };
    let added = w.store.add_event(&Fields { start: day(12).start, end: day(12).end, ..fields }, false, NOW).unwrap();
    w.store.link_email(w.account, &added[0].event, thread).unwrap();
    let subject = |name: &str, on: u32| {
        let (id, key) = w.find(name, on);
        w.store.event_details(id, &key, NOW).unwrap().unwrap().email.map(|e| (e.id, e.subject))
    };
    let known = Some((thread, "The plan".to_string()));
    assert_eq!(subject("plan", 12), known);
    w.send(LATER).await.0.unwrap();
    w.sync().await.unwrap();
    change(&w, "plan", 19, Which::One, &title("moved"), false);
    change(&w, "plan", 26, Which::Following, &title("rest"), false);
    w.send(LATER).await.0.unwrap();
    assert_eq!([subject("plan", 12), subject("moved", 19), subject("rest", 26)], [known.clone(), known.clone(), known]);
    assert_eq!(subject("lunch", 5), None);
    let all = format!("{:?}", w.google().calendar(ME).events);
    assert!(!all.contains("secret-thread") && !all.contains("The plan"), "Google isn't told");
}

/// What each guest of an event at Google answered.
fn answers(w: &World, id: &str) -> Vec<String> {
    w.google().calendar(ME).events[id]["attendees"].as_array().unwrap().iter().map(|g| g["responseStatus"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn an_answer_goes_with_everyone_elses() {
    let w = ready().await;
    answer(&w, "theirs", 7, Which::One, "maybe", false);
    // Ann answers, and Bo invites Cy and moves it, before yours goes out.
    let mut all = guests();
    all[1]["responseStatus"] = "accepted".into();
    all.as_array_mut().unwrap().push(json!({"email": "cy@x.test", "responseStatus": "declined"}));
    elsewhere(&w, "theirs", "z", json!({"attendees": all, "location": "Room 9"}));
    let (result, said) = w.send(LATER).await;
    result.unwrap();
    assert!(said.is_empty(), "an answer never makes you choose: {said:?}");
    assert_eq!(answers(&w, "theirs"), ["tentative", "accepted", "declined"]);
    assert_eq!(w.google().calendar(ME).events["theirs"]["location"], "Room 9");
    assert!(w.google().emails.is_empty());
    assert!(answer(&w, "theirs", 7, Which::One, "maybe", true).is_empty(), "the same answer again");

    // Undone in time, and after it went out.
    let done = answer(&w, "theirs", 7, Which::One, "no", false);
    assert_eq!(w.store.undo_events(&done, NOW).unwrap(), Undone::Yes);
    assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0);
    let done = answer(&w, "theirs", 7, Which::One, "no", false);
    w.send(LATER).await.0.unwrap();
    assert_eq!(answers(&w, "theirs")[0], "declined");
    assert_eq!(w.store.undo_events(&done, LATER).unwrap(), Undone::Yes);
    w.send(LATER).await.0.unwrap();
    assert_eq!(answers(&w, "theirs"), ["tentative", "accepted", "declined"]);
    let (id, key) = w.find("lunch", 5);
    assert!(matches!(w.store.answer_event(id, &key, Which::One, "yes", false, NOW), Err(Error::Unusable(_))), "nobody asked");
}

#[tokio::test]
async fn an_answer_for_one_date_or_all_of_them() {
    let w = World::new(|s| {
        some(s);
        s.calendar(ME).events.get_mut("weekly").unwrap()["attendees"] = guests();
    }).await;
    w.sync().await.unwrap();
    answer(&w, "weekly", 11, Which::One, "no", false);
    w.send(LATER).await.0.unwrap();
    assert_eq!(answers(&w, "weekly")[0], "accepted");
    let one = w.google().calendar(ME).events.iter().find(|(id, _)| id.starts_with("weekly_")).map(|(_, e)| e.clone()).unwrap();
    assert_eq!(one["attendees"][0]["responseStatus"], "declined");
    answer(&w, "weekly", 18, Which::All, "maybe", false);
    w.send(LATER).await.0.unwrap();
    assert_eq!(answers(&w, "weekly"), ["tentative", "needsAction"]);
}

#[tokio::test]
async fn a_meet_link_comes_from_google_and_can_go_again() {
    let w = ready().await;
    let meet = |meet| Fields { meet: Some(meet), ..Fields::default() };
    let form = |name: &str, day| {
        let (id, key) = w.find(name, day);
        (w.store.event_form(id, &key).unwrap().meet, w.store.event_details(id, &key, NOW).unwrap().unwrap().event.join)
    };
    let link = |id: &str| w.google().calendar(ME).events[id]["hangoutLink"].as_str().map(String::from);
    // A new one, whose first try got no answer: still one event with one link.
    let made = w.store.add_event(&Fields { calendar: Some(w.calendar_id(ME)), title: Some("call".into()), ..Fields { meet: Some(true), ..day(12) } }, false, NOW).unwrap();
    assert_eq!(form("call", 12), (Some(true), None), "on its way");
    w.google().trouble = Some((0, Trouble::After));
    assert!(w.send(LATER).await.0.is_err());
    w.send(LATER).await.0.unwrap();
    let url = link(&made[0].event);
    assert!(url.is_some());
    assert_eq!(form("call", 12), (Some(true), url));

    // Added to one that was there, and undone after Google had it.
    let added = change(&w, "lunch", 5, Which::One, &meet(true), false);
    w.send(LATER).await.0.unwrap();
    assert!(link("lunch").is_some() && form("lunch", 5).1.is_some());
    assert!(change(&w, "lunch", 5, Which::One, &meet(true), false).is_empty(), "it has one already");
    assert_eq!(w.store.undo_events(&added, NOW).unwrap(), Undone::Yes);
    w.send(LATER).await.0.unwrap();
    assert_eq!((link("lunch"), form("lunch", 5)), (None, (Some(false), None)));

    // Taken away: gone here at once, then at Google.
    change(&w, "call", 12, Which::One, &meet(false), false);
    assert_eq!(form("call", 12), (Some(false), None));
    w.send(LATER).await.0.unwrap();
    assert_eq!(link(&made[0].event), None);

    // Other changes leave a link alone, and another service's call is never replaced.
    w.google().calendar(ME).events.get_mut("review").unwrap()["conferenceData"] = json!({"conferenceSolution": {"key": {"type": "addOn"}}});
    w.google().calendar(ME).changes.push("review".into());
    w.sync().await.unwrap();
    assert_eq!(form("review", 6).0, None);
    assert!(change(&w, "review", 6, Which::One, &meet(true), false).is_empty());
}

#[tokio::test]
async fn hidden_guests_are_never_removed() {
    let w = World::new(|s| {
        some(s);
        let event = s.calendar(ME).events.get_mut("review").unwrap();
        event["attendeesOmitted"] = true.into();
    }).await;
    w.sync().await.unwrap();
    let (id, key) = w.find("review", 6);
    assert!(matches!(w.store.change_event(id, &key, Which::One, &Fields { guests: Some(vec![]), ..Fields::default() }, false, NOW), Err(Error::Unusable(_))));
    w.store.change_event(id, &key, Which::One, &title("fine"), false, NOW).unwrap();
    w.send(LATER).await.0.unwrap();
    assert_eq!(w.google().calendar(ME).events["review"]["attendees"], guests());
    let sent = Change { answer: Some("declined".into()), ..Change::default() }.request(&json!({"attendeesOmitted": true, "attendees": guests()}));
    assert_eq!((sent["attendeesOmitted"].as_bool(), sent["attendees"].as_array().unwrap().len()), (Some(true), 1), "only your own answer: {sent}");
}

#[tokio::test]
async fn removing_the_account_or_quitting_leaves_nothing_behind() {
    let w = ready().await;
    change(&w, "lunch", 5, Which::One, &title("mine"), false);
    assert_eq!(w.store.next_event_change_at(w.account).unwrap(), Some(LATER));
    w.store.send_events_now().unwrap();
    w.send(NOW).await.0.unwrap();
    assert!(at_google(&w).await.contains(&"05 mine".to_string()), "quitting sends it without the wait");
    change(&w, "mine", 5, Which::One, &title("again"), false);
    w.store.remove_account(w.account).unwrap();
    assert_eq!(w.store.event_changes_waiting(None).unwrap(), 0);
}
