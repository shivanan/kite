//! The check for a real Google Calendar, against the fake one: it passes, leaves nothing, and keeps to its own calendars.

mod fake_calendar;
#[path = "../examples/calendar_check/steps.rs"]
mod steps;

use fake_calendar::{on, World};
use steps::NAMES;

#[tokio::test]
async fn only_touches_its_own_calendars_and_cleans_up() {
    // The real Google sometimes forgets where Kite had read up to, even within a minute.
    for (names, forgets) in [(&NAMES[..1], false), (&NAMES[..], false), (&NAMES[..], true)] {
        let w = World::new(|s| {
            s.calendar("me@x.test").put("lunch", on(5, "Kite check in the wrong place"));
            for name in names {
                s.calendar(name).put("mine", on(6, "yours"));
                s.calendar(name).oldest = if forgets { usize::MAX } else { 0 };
            }
        }).await;
        let found = steps::choose(&w.google.calendars().await.unwrap()).unwrap();
        w.google().asked.clear();
        let results = steps::run(w.google.clone(), &found).await.unwrap();
        assert!(results.iter().all(|(ok, _)| *ok), "{results:#?}");
        assert_eq!(results.len(), 7 + names.len());
        let google = w.google();
        assert!(google.asked.iter().all(|a| a.starts_with("calendars Kite test")), "{:?}", google.asked);
        assert!(google.emails.is_empty());
        for (id, calendar) in &google.calendars {
            assert_eq!(calendar.events.len(), 1, "{id}");
        }
    }
}

#[tokio::test]
async fn refuses_calendars_that_may_matter() {
    let w = World::new(|_| {}).await;
    let mut listed = w.google.calendars().await.unwrap();
    assert!(steps::choose(&listed).unwrap_err().contains("no calendar called"));
    listed[0].summary = NAMES[0].into();
    assert!(steps::choose(&listed).unwrap_err().contains("isn't a calendar you made"));
    listed[0].primary = false;
    assert_eq!(steps::choose(&listed).unwrap().len(), 1);
    listed[0].access_role = "writer".into();
    assert!(steps::choose(&listed).is_err());
    listed[0].access_role = "owner".into();
    listed.push(listed[0].clone());
    assert!(steps::choose(&listed).unwrap_err().contains("several"));
}
