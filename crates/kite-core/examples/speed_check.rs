//! Measures the local database with 100,000 made-up messages, against the plan's limits.
//!   cargo run --release -p kite-core --example speed_check

use kite_core::email_html::{thread_page, Inline};
use kite_core::store::{Store, ALL_MAIL};
use kite_core::{demo, Result};
use std::time::Instant;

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
        thread_page(&thread.messages, false, &Inline::new());
        Ok(())
    })?;
    // Common words, a prefix, one exact match, a filter and no match at all.
    for query in ["review", "t", "me", "please review the", "ref077777", "from:ana invoice", "is:unread budget", "is:starred", "zzzz"] {
        measure(&format!("search \"{query}\""), 100.0, &mut || store.search(None, query, 100).map(drop))?;
    }
    std::process::exit(slow as i32);
}
