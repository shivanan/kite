//! Calendar sync against a fake Google Calendar.

mod fake_calendar;

use fake_calendar::{on, Server, World};
use kite_core::calendar_sync::{CalendarSyncer, Event};
use kite_core::google_calendar::GoogleCalendar;
use kite_core::oauth::{Credentials, OAuthClient};
use kite_core::sync::{Control, Status};
use kite_core::Error;
use serde_json::json;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

const ME: &str = "me@x.test";
const FAMILY: &str = "family#1@group.calendar.google.com";

/// Five events on one calendar, one on another. Pages hold two.
fn some(s: &mut Server) {
    for day in 1..=5 {
        s.calendar(ME).put(&format!("e{day}"), on(day, &format!("day {day}")));
    }
    s.calendar(FAMILY).put("f1", on(9, "picnic"));
}

fn weekly(s: &mut Server) {
    let mut event = on(4, "weekly");
    event["recurrence"] = json!(["RRULE:FREQ=WEEKLY"]);
    s.calendar(ME).put("w", event);
}

#[tokio::test]
async fn everything_arrives_then_only_changes() {
    let w = World::new(some).await;
    assert!(w.sync().await.unwrap().changed);
    assert_eq!(w.january(), ["01 day 1", "02 day 2", "03 day 3", "04 day 4", "05 day 5", "09 picnic"]);
    assert_eq!(w.google().sent, 6);

    assert!(!w.sync().await.unwrap().changed, "nothing happened, so nothing is drawn again");
    assert_eq!(w.google().sent, 6, "and nothing is read twice");

    {
        let mut g = w.google();
        g.calendar(ME).put("e2", on(20, "moved"));
        g.calendar(ME).put("e6", on(6, "new"));
        g.calendar(ME).delete("e3");
        g.calendar(FAMILY).delete("f1");
    }
    assert!(w.sync().await.unwrap().changed);
    assert_eq!(w.january(), ["01 day 1", "04 day 4", "05 day 5", "06 new", "20 moved"]);
    assert_eq!(w.google().sent, 10);
}

#[tokio::test]
async fn one_date_of_a_series_changes_or_goes() {
    let w = World::new(weekly).await;
    w.sync().await.unwrap();
    assert_eq!(w.january(), ["04 weekly", "11 weekly", "18 weekly", "25 weekly"]);
    let mut moved = on(13, "moved");
    moved["recurringEventId"] = "w".into();
    moved["originalStartTime"] = json!({"date": "2027-01-11"});
    {
        let mut g = w.google();
        g.calendar(ME).put("w_11", moved);
        // Google says no more than this about a date that is gone.
        g.calendar(ME).put("w_18", json!({"status": "cancelled", "recurringEventId": "w", "originalStartTime": {"date": "2027-01-18"}}));
    }
    w.sync().await.unwrap();
    assert_eq!(w.january(), ["04 weekly", "13 moved", "25 weekly"]);
    w.google().calendar(ME).delete("w");
    w.sync().await.unwrap();
    assert!(w.january().is_empty(), "the changed dates go with the series");
}

#[tokio::test]
async fn changes_during_the_first_read_are_not_lost() {
    let w = World::new(|s| {
        some(s);
        s.surprise = Some(|s| {
            s.calendar(ME).put("e1", on(21, "changed meanwhile"));
            s.calendar(ME).delete("e5");
        });
    }).await;
    w.sync().await.unwrap();
    w.sync().await.unwrap();
    assert_eq!(w.january(), ["02 day 2", "03 day 3", "04 day 4", "09 picnic", "21 changed meanwhile"]);
}

#[tokio::test]
async fn when_google_forgets_the_place_everything_is_read_again() {
    let w = World::new(some).await;
    w.sync().await.unwrap();
    {
        let mut g = w.google();
        g.calendar(ME).delete("e1");
        g.calendar(ME).put("e2", on(20, "moved"));
        let calendar = g.calendar(ME);
        calendar.oldest = calendar.changes.len();
    }
    let round = w.sync().await.unwrap();
    assert!(round.changed && round.problems.is_empty());
    assert_eq!(w.january(), ["03 day 3", "04 day 4", "05 day 5", "09 picnic", "20 moved"], "deleted ones don't stay behind");
    assert!(!w.sync().await.unwrap().changed);
}

#[tokio::test]
async fn stopping_at_any_point_loses_nothing() {
    // The first look takes five answers: the list, three pages, and the other calendar.
    for answers in 0..5 {
        let w = World::new(|s| {
            some(s);
            s.fail_after = Some((answers, 429, "rateLimitExceeded"));
        }).await;
        assert!(matches!(w.sync().await, Err(Error::RateLimited)), "after {answers}");
        w.google().fail_after = None;
        w.google().calendar(ME).delete("e1");
        w.sync().await.unwrap();
        assert_eq!(w.january(), ["02 day 2", "03 day 3", "04 day 4", "05 day 5", "09 picnic"], "after {answers}");
    }
}

#[tokio::test]
async fn one_calendar_can_fail_alone() {
    let w = World::new(|s| {
        some(s);
        s.calendar(ME).fails = Some((403, "forbidden"));
    }).await;
    let round = w.sync().await.unwrap();
    assert_eq!(w.january(), ["09 picnic"]);
    assert_eq!(round.problems.len(), 1);
    assert!(round.problems[0].1.contains(ME), "{round:?}");

    w.google().calendar(FAMILY).fails = Some((500, "backendError"));
    assert!(matches!(w.sync().await, Err(Error::Api { status: 500, .. })), "if all fail it isn't about one of them");
    assert_eq!(w.january(), ["09 picnic"], "and what is here stays");
}

#[tokio::test]
async fn calendars_come_go_and_get_new_names() {
    let w = World::new(some).await;
    w.sync().await.unwrap();
    let family = w.store.calendars().unwrap().into_iter().find(|c| c.name == FAMILY).unwrap();
    assert!(family.yours && family.shown);
    w.store.show_calendar(family.id, false).unwrap();
    {
        let mut g = w.google();
        g.calendar(FAMILY).name = "Us".into();
        g.calendar(FAMILY).access = "reader";
        g.calendar("new").put("n1", on(12, "fresh"));
    }
    assert!(w.sync().await.unwrap().changed);
    let us = w.store.calendars().unwrap().into_iter().find(|c| c.id == family.id).unwrap();
    assert_eq!((us.name.as_str(), us.yours, us.shown), ("Us", false, false), "it stays hidden");
    assert!(w.january().contains(&"12 fresh".to_string()));

    w.google().calendars.remove("new");
    w.sync().await.unwrap();
    assert_eq!(w.store.calendars().unwrap().len(), 2);
    assert!(!w.january().contains(&"12 fresh".to_string()));

    // Without your own calendar the list can't be right, so nothing is deleted.
    w.google().calendars.remove(ME);
    assert!(matches!(w.sync().await, Err(Error::BadResponse(_))));
    assert_eq!(w.store.calendars().unwrap().len(), 2);
}

#[tokio::test]
async fn unreadable_events_are_counted_and_the_place_you_work_is_left_out() {
    let w = World::new(|s| {
        some(s);
        s.calendar(ME).put("odd", json!({"summary": "SECRET", "start": {"date": "someday"}}));
        let mut office = on(3, "Office");
        office["eventType"] = "workingLocation".into();
        s.calendar(ME).put("office", office);
    }).await;
    let round = w.sync().await.unwrap();
    assert_eq!(w.january().len(), 6);
    assert_eq!(round.problems.len(), 1);
    assert!(round.problems[0].2.contains("1 of its events") && !format!("{round:?}").contains("SECRET"), "{round:?}");
}

/// Runs until the sync says it is fine or gives up, and returns everything it said.
async fn run(syncer: CalendarSyncer) -> Vec<Status> {
    let said = RefCell::new(vec![]);
    let done = tokio::sync::Notify::new();
    let running = syncer.run(Arc::new(Control::default()), |event| if let Event::Status(status) = event {
        if matches!(status, Status::UpToDate { .. } | Status::Retrying { .. }) {
            done.notify_one();
        }
        said.borrow_mut().push(status);
    });
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::select! { () = running => {}, () = done.notified() => {} }
    }).await;
    said.into_inner()
}

#[tokio::test]
async fn each_problem_is_said_once_and_with_its_name() {
    let w = World::new(|s| {
        some(s);
        s.calendar(FAMILY).fails = Some((403, "forbidden"));
    }).await;
    assert_eq!(run(w.syncer()).await, [Status::Syncing, Status::UpToDate { failed: 1 }]);
    let entry = w.store.activity(5).unwrap().remove(0);
    assert!(entry.what.contains(FAMILY) && entry.problem.is_some(), "{entry:?}");

    for (status, reason, says) in [(403, "accessNotConfigured", "turned off"), (429, "rateLimitExceeded", "slow down"), (503, "backendError", "503")] {
        w.google().fail_after = Some((0, status, reason));
        let said = run(w.syncer()).await;
        assert!(matches!(&said[1], Status::Retrying { reason } if reason.contains(says)), "{said:?}");
    }
    for (status, reason, says) in [(403, "insufficientPermissions", "box"), (403, "domainPolicy", "admin")] {
        w.google().fail_after = Some((0, status, reason));
        let said = run(w.syncer()).await;
        assert!(matches!(&said[1], Status::Stopped { reason } if reason.contains(says)), "{said:?}");
    }
    assert_eq!(w.store.calendars().unwrap().len(), 2, "what is here stays");
}

#[tokio::test]
async fn an_ended_login_stops_only_the_calendar() {
    let w = World::new(some).await;
    w.sync().await.unwrap();
    let http = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/token")).respond_with(wiremock::ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"}))).mount(&http).await;
    let client = OAuthClient { client_id: "id".into(), client_secret: "s".into(), auth_uri: "https://a.test".into(), token_uri: format!("{}/token", http.uri()) };
    let google = GoogleCalendar::signed_in(&w._http.uri(), Credentials { client, refresh_token: "r".into() }).unwrap();
    let said = run(CalendarSyncer::new(w.store.clone(), w.account, google)).await;
    assert!(matches!(&said[1], Status::Stopped { reason } if reason.contains("Sign in again")), "{said:?}");
    assert_eq!(w.january().len(), 6, "the copy can still be read");
}
