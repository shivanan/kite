//! Tells your other Macs when a conversation comes back, through a label in Gmail.
//!
//! ```text
//!  snooze:    "Kite/Snoozed/2026-12-31 08:00 UTC", then Kite/Snoozed --> every Mac sets the same timer
//!  changed:   a new time, then the old one goes  --> the others follow
//!  returned:  Kite/Snoozed goes, then the time   --> the others forget their timer
//! ```
//! The order matters: another Mac may look between two changes, and Kite/Snoozed without a time returns at once.
//! These are ordinary label changes, so they wait in the same queue, work offline and can be undone.
//! Such a label can be used before Gmail has it. Until then its ID is `new:` and its name.

use crate::actions::{apply, Edit};
use crate::store::{label_id, refresh_threads, Store, MAX_FAILURES, SNOOZED};
use crate::timers::{unanswered_since, REMINDER, SNOOZE};
use crate::Result;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::{HashMap, HashSet};

pub(crate) const SCHEMA: &str = "
-- Whether its label was seen on the conversation. Only then does losing the label mean that another Mac ended it.
ALTER TABLE timers ADD COLUMN marked INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 13;
";

const NEW: &str = "new:";
const FORMAT: &str = "%Y-%m-%d %H:%M UTC";
const PLACES: [(&str, &str); 2] = [(SNOOZE, "Kite/Snoozed/"), (REMINDER, "Kite/Reminder/")];
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// Labels go this long after their time. Changes to them stop a day earlier, so none meets a label that is gone.
const KEEP: i64 = 7 * DAY;
/// Google's clock and this one can differ, in milliseconds.
const CLOCKS: i64 = 5 * MINUTE;

/// The kind of timer a label is for, and when it is due.
pub(crate) type Mark = (&'static str, i64);

/// `None` for a time no label can say.
fn name(kind: &str, due: i64) -> Option<String> {
    let (_, place) = PLACES.iter().find(|(k, _)| *k == kind)?;
    Some(format!("{place}{}", Timestamp::from_millisecond(due).ok()?.strftime(FORMAT))).filter(|n| read(n).is_some())
}

/// Only names exactly as Kite writes them count, so a label of yours is never mistaken for one.
fn read(name: &str) -> Option<Mark> {
    let (kind, time) = PLACES.iter().find_map(|(kind, place)| Some((*kind, name.strip_prefix(place)?)))?;
    let at = DateTime::strptime(FORMAT, time).ok()?.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp();
    (at.strftime(FORMAT).to_string() == time).then(|| (kind, at.as_millisecond()))
}

/// The name of a label that Gmail doesn't have yet.
pub(crate) fn unmade(label: &str) -> Option<&str> {
    label.strip_prefix(NEW)
}

/// Every such label of an account, by ID.
pub(crate) fn all(tx: &Transaction, account: i64) -> Result<HashMap<String, Mark>> {
    let mut query = tx.prepare_cached("SELECT id, name FROM labels WHERE account_id=? AND name LIKE 'Kite/%'")?;
    let rows = query.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter_map(|(id, name)| Some((id, read(&name)?))).collect())
}

/// The ID to use now for a label that may have been new when it was written down.
pub(crate) fn current(tx: &Transaction, account: i64, label: &str) -> Result<String> {
    let Some(name) = unmade(label) else { return Ok(label.into()) };
    if let Some(id) = label_id(tx, account, name)? {
        return Ok(id);
    }
    tx.prepare_cached("INSERT INTO labels(account_id, id, name, kind) VALUES(?,?,?,'user')")?.execute(params![account, label, name])?;
    Ok(label.into())
}

/// Puts a time on one message of a conversation, or none at all. Returns what to add, and what to remove after that.
pub(crate) fn set(tx: &Transaction, account: i64, thread: &str, kind: &str, at: Option<(i64, &str)>) -> Result<(Vec<Edit>, Vec<Edit>)> {
    let wanted = match at.and_then(|(due, message)| Some((name(kind, due)?, message))) {
        Some((name, message)) => Some((message.to_string(), current(tx, account, &format!("{NEW}{name}"))?)),
        None => None,
    };
    let marks = all(tx, account)?;
    let on: Vec<(String, String)> = tx
        .prepare_cached("SELECT m.gmail_id, l.label FROM messages m JOIN message_labels l ON l.message_id=m.id WHERE m.account_id=? AND m.thread_id=?")?
        .query_map(params![account, thread], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let on: Vec<_> = on.into_iter().filter(|(_, label)| marks.get(label).is_some_and(|(k, _)| *k == kind)).collect();
    let edit = |(message, label): &(String, String), add: bool| {
        let (label, none) = (vec![label.clone()], vec![]);
        let (add, remove) = if add { (label, none) } else { (none, label) };
        Edit { account, ids: vec![message.clone()], add, remove }
    };
    let add = wanted.iter().filter(|w| !on.contains(w)).map(|w| edit(w, true)).collect();
    let remove = on.iter().filter(|o| Some(*o) != wanted.as_ref()).map(|o| edit(o, false)).collect();
    Ok((add, remove))
}

/// Makes the timers of a conversation match the times on it. `labels` are all of its labels.
pub(crate) fn follow(tx: &Transaction, account: i64, thread: &str, labels: &HashSet<String>, marks: &HashMap<String, Mark>) -> Result<()> {
    let timers: Vec<(String, i64, bool)> = tx
        .prepare_cached("SELECT kind, due, marked FROM timers WHERE account_id=? AND thread_id=? AND fired IS NULL")?
        .query_map(params![account, thread], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let on: Vec<_> = labels.iter().filter_map(|l| marks.get(l).map(|(kind, due)| (*kind, *due, l))).collect();
    if timers.is_empty() && on.is_empty() {
        return Ok(());
    }
    let forget = |kind| -> Result<()> {
        tx.prepare_cached("DELETE FROM timers WHERE account_id=? AND thread_id=? AND kind=? AND fired IS NULL")?.execute(params![account, thread, kind])?;
        Ok(())
    };
    let snoozed = label_id(tx, account, SNOOZED)?.is_some_and(|l| labels.contains(&l));
    for (kind, _) in PLACES {
        let timer = timers.iter().find(|(k, ..)| k == kind);
        // Two Macs may set one at the same moment. All of them then choose the later.
        let Some((_, due, label)) = on.iter().filter(|(k, ..)| *k == kind).max_by_key(|(_, due, _)| due) else {
            if timer.is_some_and(|(.., marked)| *marked) {
                forget(kind)?;
            }
            continue;
        };
        if let Some((_, known, marked)) = timer.filter(|(_, known, _)| known.div_euclid(MINUTE) == due.div_euclid(MINUTE)) {
            debug_assert!(known >= due);
            if !marked {
                tx.prepare_cached("UPDATE timers SET marked=1 WHERE account_id=? AND thread_id=? AND kind=?")?.execute(params![account, thread, kind])?;
            }
            continue;
        }
        if kind == SNOOZE && !snoozed {
            continue;
        }
        let after: i64 = tx
            .prepare_cached("SELECT max(m.id) FROM messages m JOIN message_labels l ON l.message_id=m.id WHERE m.account_id=? AND m.thread_id=? AND l.label=?")?
            .query_row(params![account, thread, label], |r| r.get(0))?;
        // Someone wrote since. A snooze without a timer returns; whether it answers a reminder is up to the Mac that set it.
        if unanswered_since(tx, account, thread, after)? {
            tx.prepare_cached("INSERT OR REPLACE INTO timers(account_id, thread_id, kind, due, after, marked) VALUES(?,?,?,?,?,1)")?
                .execute(params![account, thread, kind, due, after])?;
        } else {
            forget(kind)?;
        }
    }
    Ok(())
}

/// Gmail has made labels that were in use already. Uses their real IDs from now on.
pub(crate) fn use_made(tx: &Transaction, account: i64) -> Result<()> {
    let made: Vec<(String, String)> = tx
        .prepare_cached(
            "SELECT n.id, g.id FROM labels n JOIN labels g ON g.account_id=n.account_id AND g.name=n.name COLLATE NOCASE AND g.id<>n.id
             WHERE n.account_id=? AND n.id LIKE 'new:%'")?
        .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (new, id) in made {
        for message in messages_with(tx, account, &new)? {
            tx.prepare_cached("UPDATE OR REPLACE message_labels SET label=? WHERE message_id=? AND label=?")?.execute(params![id, message, new])?;
        }
        tx.prepare_cached("UPDATE OR REPLACE thread_labels SET label=? WHERE account_id=? AND label=?")?.execute(params![id, account, new])?;
        // The queue holds JSON lists.
        let quoted = |s: &str| serde_json::json!(s).to_string();
        tx.prepare_cached("UPDATE changes SET add_labels=replace(add_labels,?1,?2), remove_labels=replace(remove_labels,?1,?2) WHERE account_id=?3")?
            .execute(params![quoted(&new), quoted(&id), account])?;
        tx.prepare_cached("DELETE FROM labels WHERE account_id=? AND id=?")?.execute(params![account, new])?;
    }
    Ok(())
}

fn messages_with(tx: &Transaction, account: i64, label: &str) -> Result<Vec<i64>> {
    let mut query = tx.prepare_cached(
        "SELECT m.id FROM thread_labels l JOIN threads t ON t.id=l.thread_id JOIN messages m ON m.account_id=t.account_id AND m.thread_id=t.gmail_id
         WHERE l.account_id=? AND l.label=?")?;
    let rows = query.query_map(params![account, label], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Store {
    /// Leaves out labels whose time is so long ago that Gmail may not have them any more.
    pub(crate) fn without_old_marks(&self, account: i64, labels: &[String], now: i64) -> Result<Vec<String>> {
        let mut db = self.read();
        let marks = all(&db.transaction()?, account)?;
        Ok(labels.iter().filter(|l| marks.get(*l).is_none_or(|(_, due)| now - due < KEEP - DAY)).cloned().collect())
    }

    /// Puts the times of timers in Gmail that aren't there yet: from before Kite did this, from a backup, or for an email just sent.
    /// Returns whether there were any.
    pub fn share_timers(&self, account: i64, now: i64) -> Result<bool> {
        const WAITING: &str = "SELECT r.thread_id, r.kind, r.due, r.after FROM timers r WHERE r.account_id=?1 AND r.fired IS NULL AND NOT r.marked AND r.due>?2
             AND EXISTS(SELECT 1 FROM accounts a WHERE a.id=?1 AND a.listed)
             AND EXISTS(SELECT 1 FROM threads t WHERE t.account_id=?1 AND t.gmail_id=r.thread_id)
             AND NOT EXISTS(SELECT 1 FROM queue q WHERE q.account_id=?1 AND q.thread_id=r.thread_id AND q.failed<?3)";
        if !self.read().prepare_cached(WAITING)?.exists(params![account, now, MAX_FAILURES])? {
            return Ok(false);
        }
        self.write(|tx| {
            let waiting: Vec<(String, String, i64, i64)> = tx
                .prepare_cached(WAITING)?
                .query_map(params![account, now, MAX_FAILURES], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut any = false;
            for (thread, kind, due, after) in waiting {
                // A reminder goes on the email you sent, and a snooze on the last one there was.
                let (label, from, to) = match kind.as_str() {
                    REMINDER => (Some("SENT".into()), after.saturating_sub(CLOCKS * 1000), i64::MAX),
                    _ => (label_id(tx, account, SNOOZED)?, 0, after),
                };
                let message: Option<String> = tx
                    .prepare_cached(
                        "SELECT m.gmail_id FROM messages m WHERE m.account_id=?1 AND m.thread_id=?2 AND m.id BETWEEN ?4 AND ?5
                         AND EXISTS(SELECT 1 FROM messages o JOIN message_labels l ON l.message_id=o.id
                           WHERE o.account_id=?1 AND o.thread_id=?2 AND l.label=?3 AND (o.id=m.id OR ?3<>'SENT'))
                         AND NOT EXISTS(SELECT 1 FROM message_labels d WHERE d.message_id=m.id AND d.label='DRAFT') ORDER BY m.id DESC LIMIT 1")?
                    .query_row(params![account, thread, label, from, to], |r| r.get(0))
                    .optional()?;
                let Some(message) = message else { continue };
                let (add, remove) = set(tx, account, &thread, &kind, Some((due, &message)))?;
                any |= !add.is_empty();
                apply(tx, &[add, remove].concat(), Some("kite"))?;
            }
            Ok(any)
        })
    }

    /// Labels that have done their work, to delete in Gmail. Those it never had are forgotten here.
    pub fn old_marks(&self, account: i64, now: i64) -> Result<Vec<String>> {
        let mut db = self.read();
        let old: Vec<_> = all(&db.transaction()?, account)?.into_iter().filter(|(_, (_, due))| now - due > KEEP).map(|(id, _)| id).collect();
        drop(db);
        let (new, made): (Vec<_>, Vec<_>) = old.into_iter().partition(|id| unmade(id).is_some());
        for id in new {
            self.forget_mark(account, &id)?;
        }
        Ok(made)
    }

    pub fn forget_mark(&self, account: i64, label: &str) -> Result<()> {
        self.write(|tx| {
            let threads: HashSet<String> = tx
                .prepare_cached("SELECT t.gmail_id FROM thread_labels l JOIN threads t ON t.id=l.thread_id WHERE l.account_id=? AND l.label=?")?
                .query_map(params![account, label], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for message in messages_with(tx, account, label)? {
                tx.prepare_cached("DELETE FROM message_labels WHERE message_id=? AND label=?")?.execute(params![message, label])?;
            }
            tx.prepare_cached("DELETE FROM labels WHERE account_id=? AND id=?")?.execute(params![account, label])?;
            refresh_threads(tx, account, threads)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_the_minute_and_only_kites_own_names_count() {
        let due = 1_800_003_612_345;
        let snoozed = name(SNOOZE, due).unwrap();
        assert_eq!(snoozed, "Kite/Snoozed/2027-01-15 09:00 UTC");
        assert_eq!(read(&snoozed), Some((SNOOZE, 1_800_003_600_000)));
        assert_eq!(read(&name(REMINDER, due).unwrap()), Some((REMINDER, 1_800_003_600_000)));
        assert_eq!(name(SNOOZE, i64::MAX / 2), None);
        for yours in ["Kite/Snoozed", "Kite/Snoozed/", "Kite/Snoozed/Later", "Kite/Snoozed/2027-1-15 9:00 UTC", "Kite/Snoozed/2027-02-30 09:00 UTC", "Kite/Snoozed/2027-01-15 09:00 UTC!", "2027-01-15 09:00 UTC"] {
            assert_eq!(read(yours), None, "{yours}");
        }
    }
}
