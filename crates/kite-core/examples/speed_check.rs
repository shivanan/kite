//! Measures the local database with 100,000 made-up messages, against the plan's limits.
//!   cargo run --release -p kite-core --example speed_check

use kite_core::attachments::{list, list_meetings};
use kite_core::email_html::{quote_texts, thread_page, View};
use kite_core::mail::Mail;
use kite_core::store::{Store, StoredMail, ALL_MAIL};
use kite_core::{demo, Result};
use std::time::Instant;

/// Dec 29, 2026.
const NOON: i64 = 1_798_516_800_000;

fn main() -> Result<()> {
    let count = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("speed.sqlite3");
    let start = Instant::now();
    demo::fill(&Store::open(&path)?, count)?;
    println!("INFO  filled {count} messages in {:.1} s, {} MB", start.elapsed().as_secs_f64(), std::fs::metadata(&path)?.len() / 1_000_000);

    let mut slow = false;
    let mut measure = |what: &str, limit: f64, work: &mut dyn FnMut() -> Result<()>| -> Result<()> {
        let mut times = vec![];
        for _ in 0..20 {
            let start = Instant::now();
            work()?;
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let worst = times.iter().cloned().fold(0.0, f64::max);
        slow |= worst > limit;
        println!("{}  {what}: first {:.1} ms, worst {worst:.1} ms (limit {limit})", if worst > limit { "FAIL" } else { "PASS" }, times[0]);
        Ok(())
    };
    measure("open the database and list the inbox", 100.0, &mut || Store::open(&path)?.threads(None, "INBOX", 200).map(drop))?;
    let store = Store::open(&path)?;
    measure("list 200 threads from all accounts", 10.0, &mut || store.threads(None, ALL_MAIL, 200).map(drop))?;
    measure("list 200 threads from one account", 10.0, &mut || store.threads(Some(1), "INBOX", 200).map(drop))?;
    let rows = store.threads(None, "INBOX", 20)?;
    let mut next = rows.iter().cycle();
    measure("open a conversation", 10.0, &mut || {
        let thread = store.thread(next.next().unwrap().id)?.unwrap();
        thread_page(&thread.messages, &View::default());
        Ok(())
    })?;
    // Like a real one: 39 replies, each quoting everything before it, 9 MB in all.
    let long: Vec<StoredMail> = (0..39)
        .map(|i| {
            let quote = "<div style=\"margin:0 0 0 4px\"><p class=\"m\"><span style=\"font-size:11pt\">please review the attached numbers</span></p></div>";
            let mail = Mail { html: Some(format!("<p>Reply {i}</p><div class=\"gmail_quote\">{}</div>", quote.repeat(1 + i * 107))), ..Mail::default() };
            StoredMail { id: i as i64, unread: false, mail, file_ids: vec![] }
        })
        .collect();
    println!("INFO  long conversation: {} KB", long.iter().map(|m| m.mail.html.as_ref().unwrap().len()).sum::<usize>() / 1000);
    measure("build a very long conversation", 100.0, &mut || {
        // The quotes stay behind, or the window would take a second to show them.
        assert!(thread_page(&long, &View::default()).len() < 100_000);
        Ok(())
    })?;
    // The same, with every reply also carrying the links of the earlier ones.
    let linked: Vec<StoredMail> = long.into_iter().enumerate().map(|(i, mut m)| {
        let links = "<p><a href=\"https://docs.google.com/document/d/abc/edit\">Plan</a> https://team.zoom.us/j/84512345678</p>".repeat(1 + i);
        m.mail.html = m.mail.html.map(|html| html + &links);
        m
    }).collect();
    measure("find the files and meetings of a very long conversation", 100.0, &mut || {
        assert_eq!((list(&linked).len(), list_meetings(&linked).len()), (1, 1));
        Ok(())
    })?;
    let long = linked;
    // Only for the first letter of a search inside it.
    measure("read the quotes of a very long conversation", 400.0, &mut || {
        assert_eq!(quote_texts(&long).len(), long.len());
        Ok(())
    })?;
    // Common words, a prefix, one exact match, a filter and no match at all.
    for query in ["review", "t", "me", "please review the", "ref077777", "from:ana invoice", "is:unread budget", "is:starred", "zzzz"] {
        measure(&format!("search \"{query}\""), 100.0, &mut || store.search(None, query, 100).map(drop))?;
    }
    demo::calendars(&store, NOON, 20_000)?;
    let day = |text: &str| text.parse::<jiff::civil::Date>().unwrap();
    println!("INFO  {} calendars, {} events in December 2026", store.calendars()?.len(), store.agenda(day("2026-12-01"), day("2026-12-31"), NOON)?.len());
    measure("a week of 20,000 events", 30.0, &mut || store.agenda(day("2026-12-28"), day("2027-01-03"), NOON).map(drop))?;
    measure("a month of them", 40.0, &mut || store.agenda(day("2026-11-30"), day("2027-01-10"), NOON).map(drop))?;
    measure("a year of them", 50.0, &mut || store.busy_days(day("2026-01-01"), day("2026-12-31")).map(drop))?;
    std::process::exit(slow as i32);
}
