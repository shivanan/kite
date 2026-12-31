//! What Kite did to your mail, for the activity list.
//!
//! It records which conversation, never the subject or text. Those are looked up when shown,
//! so they disappear together with the mail.

use crate::actions::Edit;
use crate::store::{label_id, Store, MUTED, SNOOZED};
use crate::Result;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// Older entries are removed once a day.
const KEEP: i64 = 5000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub at: i64,
    pub account: Option<String>,
    /// "user", "undo", "assistant", or the part of Kite that did it.
    pub who: String,
    pub what: String,
    /// How many conversations, and the subject if it was one that is still here.
    pub count: i64,
    pub subject: Option<String>,
    /// Gmail hasn't confirmed it yet.
    pub waiting: bool,
    pub problem: Option<String>,
}

fn now() -> i64 {
    crate::logins::now() as i64 * 1000
}

impl Store {
    /// Notes something that isn't about one conversation.
    pub fn log(&self, account: Option<i64>, who: &str, what: &str, problem: Option<&str>) -> Result<()> {
        self.write(|tx| note(tx, account, who, what, None, problem))
    }

    /// Newest first.
    pub fn activity(&self, limit: usize) -> Result<Vec<Entry>> {
        let db = self.read();
        let mut query = db.prepare_cached(
            "SELECT l.at, a.email, l.who, l.what, l.count, t.subject, l.problem,
               EXISTS(SELECT 1 FROM changes c WHERE c.account_id=l.account_id AND c.id BETWEEN l.first_change AND l.last_change)
             FROM log l LEFT JOIN accounts a ON a.id=l.account_id
             LEFT JOIN threads t ON t.account_id=l.account_id AND t.gmail_id=l.thread_id ORDER BY l.id DESC LIMIT ?")?;
        let rows = query.query_map([limit as i64], |r| {
            Ok(Entry { at: r.get(0)?, account: r.get(1)?, who: r.get(2)?, what: r.get(3)?, count: r.get(4)?, subject: r.get(5)?, problem: r.get(6)?, waiting: r.get(7)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn trim_log(&self) -> Result<()> {
        self.write(|tx| Ok(tx.execute("DELETE FROM log WHERE id<=(SELECT max(id) FROM log)-?", [KEEP]).map(|_| ())?))
    }
}

pub(crate) fn note(tx: &Transaction, account: Option<i64>, who: &str, what: &str, thread: Option<&str>, problem: Option<&str>) -> Result<()> {
    tx.prepare_cached("INSERT INTO log(at, account_id, who, what, thread_id, problem) VALUES(?,?,?,?,?,?)")?
        .execute(params![now(), account, who, what, thread, problem])?;
    Ok(())
}

/// Notes one action. `edits` come with the numbers they have in the queue for Gmail.
pub(crate) fn note_edits(tx: &Transaction, edits: &[(i64, &Edit)], who: &str) -> Result<()> {
    // Looking at an email marks it read. Listing each one would bury everything else.
    if who == "opened" {
        return Ok(());
    }
    let mut accounts: BTreeMap<i64, Vec<(i64, &Edit)>> = BTreeMap::new();
    for (change, edit) in edits {
        accounts.entry(edit.account).or_default().push((*change, edit));
    }
    for (account, edits) in accounts {
        let mut threads = HashSet::new();
        for id in edits.iter().flat_map(|(_, e)| &e.ids) {
            let mut query = tx.prepare_cached("SELECT thread_id FROM messages WHERE account_id=? AND gmail_id=?")?;
            threads.extend(query.query_row(params![account, id], |r| r.get::<_, String>(0)).optional()?);
        }
        let what = describe(tx, account, &edits)?;
        if what.is_empty() {
            continue;
        }
        let one = if threads.len() == 1 { threads.iter().next() } else { None };
        tx.prepare_cached("INSERT INTO log(at, account_id, who, what, thread_id, count, first_change, last_change) VALUES(?,?,?,?,?,?,?,?)")?
            .execute(params![now(), account, who, what, one, threads.len() as i64, edits[0].0, edits[edits.len() - 1].0])?;
    }
    Ok(())
}

fn describe(tx: &Transaction, account: i64, edits: &[(i64, &Edit)]) -> Result<String> {
    let mut add: HashSet<&str> = edits.iter().flat_map(|(_, e)| &e.add).map(String::as_str).collect();
    let mut remove: HashSet<&str> = edits.iter().flat_map(|(_, e)| &e.remove).map(String::as_str).collect();
    // The time of a snooze goes along with it.
    let times = crate::marks::all(tx, account)?;
    add.retain(|l| !times.contains_key(*l));
    remove.retain(|l| !times.contains_key(*l));
    let (snoozed, muted) = (label_id(tx, account, SNOOZED)?.unwrap_or_default(), label_id(tx, account, MUTED)?.unwrap_or_default());
    // Each explains the labels after it as well, so those aren't mentioned again.
    let known: [(bool, &str, &str, &[&str]); 14] = [
        (true, &snoozed, "Snoozed", &["INBOX"]),
        (true, &muted, "Muted", &["INBOX"]),
        (true, "TRASH", "Moved to bin", &["INBOX", "SPAM", &snoozed]),
        (true, "SPAM", "Marked as spam", &["INBOX", "TRASH", &snoozed]),
        (true, "INBOX", "Moved to inbox", &["TRASH", "SPAM", &snoozed]),
        (false, "TRASH", "Taken out of the bin", &[&snoozed]),
        (false, "SPAM", "Taken out of spam", &[&snoozed]),
        (false, "INBOX", "Marked done", &[&snoozed]),
        (false, &snoozed, "Ended the snooze", &[]),
        (false, &muted, "Unmuted", &[]),
        (true, "STARRED", "Starred", &[]),
        (false, "STARRED", "Removed star", &[]),
        (true, "UNREAD", "Marked unread", &[]),
        (false, "UNREAD", "Marked read", &[]),
    ];
    let mut parts = vec![];
    for (adds, label, text, also) in known {
        if if adds { add.remove(label) } else { remove.remove(label) } {
            parts.push(text.to_string());
            also.iter().for_each(|l| {
                remove.remove(l);
            });
        }
    }
    for (labels, text) in [(add, "Added label"), (remove, "Removed label")] {
        let mut labels: Vec<_> = labels.into_iter().collect();
        labels.sort_unstable();
        for id in labels {
            let name: Option<String> = tx.prepare_cached("SELECT name FROM labels WHERE account_id=? AND id=?")?
                .query_row(params![account, id], |r| r.get(0)).optional()?;
            parts.push(format!("{text} \"{}\"", name.as_deref().unwrap_or(id)));
        }
    }
    Ok(parts.join(", "))
}
