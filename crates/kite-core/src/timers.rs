//! Conversations that come back later.
//!
//! ```text
//!  snooze:    inbox --> Kite/Snoozed label + timer --> due, or someone writes --> inbox
//!  reminder:  sent + timer --> someone answers: forgotten
//!                          --> due: inbox
//! ```
//! The label lives in Gmail and the timer lives here. A label whose timer was lost returns to the
//! inbox at once; a timer whose label was removed does nothing. So neither can lose an email.

use crate::actions::{apply, parts, Edit, Target};
use crate::mail::Mail;
use crate::store::{label_id, labels_of, refresh_threads, thread_row, Store, ThreadRow, MAX_FAILURES, ROW, SNOOZED};
use crate::{Error, Result};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::HashSet;

const SNOOZE: &str = "snooze";
const REMINDER: &str = "reminder";

/// How a conversation's timer was before a change, for undo.
#[derive(Clone, Debug, PartialEq)]
pub struct TimerBefore {
    account: i64,
    thread: String,
    kind: &'static str,
    /// Due, the last message seen, and when it went off.
    was: Option<(i64, i64, Option<i64>)>,
}

/// What a change did: labels, and timers.
pub type Changed = (Vec<Edit>, Vec<TimerBefore>);

fn list(label: &str) -> Vec<String> {
    vec![label.to_string()]
}

fn thread_of(tx: &Transaction, id: i64) -> Result<Option<(i64, String)>> {
    let mut query = tx.prepare_cached("SELECT account_id, gmail_id FROM threads WHERE id=?")?;
    Ok(query.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

fn before(tx: &Transaction, account: i64, thread: &str, kind: &'static str) -> Result<TimerBefore> {
    let was = tx
        .prepare_cached("SELECT due, after, fired FROM timers WHERE account_id=? AND thread_id=? AND kind=?")?
        .query_row(params![account, thread, kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(TimerBefore { account, thread: thread.into(), kind, was })
}

fn set(tx: &Transaction, account: i64, thread: &str, kind: &str, due: i64, after: i64, fired: Option<i64>) -> Result<()> {
    tx.prepare_cached("INSERT OR REPLACE INTO timers(account_id, thread_id, kind, due, after, fired) VALUES(?,?,?,?,?,?)")?
        .execute(params![account, thread, kind, due, after, fired])?;
    Ok(())
}

fn forget(tx: &Transaction, account: i64, thread: &str, kind: &str) -> Result<()> {
    tx.prepare_cached("DELETE FROM timers WHERE account_id=? AND thread_id=? AND kind=?")?.execute(params![account, thread, kind])?;
    Ok(())
}

/// Moves snoozed messages back to the inbox. `None` means nothing here was snoozed.
fn wake_edits(tx: &Transaction, account: i64, thread: &str) -> Result<Option<Vec<Edit>>> {
    let Some(snoozed) = label_id(tx, account, SNOOZED)? else { return Ok(None) };
    let messages: Vec<(i64, String)> = tx
        .prepare_cached("SELECT id, gmail_id FROM messages WHERE account_id=? AND thread_id=? ORDER BY id")?
        .query_map(params![account, thread], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut back, mut only_unlabel) = (vec![], vec![]);
    for (id, gmail_id) in messages {
        let labels = labels_of(tx, id)?;
        if labels.contains(&snoozed) {
            // Binned or marked done on another device since: leave it there.
            let gone = ["TRASH", "SPAM", "INBOX"].iter().any(|l| labels.contains(*l));
            if gone { only_unlabel.push(gmail_id) } else { back.push(gmail_id) }
        }
    }
    let mut edits = vec![];
    if !back.is_empty() {
        edits.push(Edit { account, ids: back, add: list("INBOX"), remove: list(&snoozed) });
    }
    if !only_unlabel.is_empty() {
        edits.push(Edit { account, ids: only_unlabel, add: vec![], remove: list(&snoozed) });
    }
    Ok((!edits.is_empty()).then_some(edits))
}

impl Store {
    /// Takes conversations out of the inbox until `due`. The label must already exist.
    pub fn snooze(&self, targets: &[Target], due: i64, requested_by: &str) -> Result<Changed> {
        self.write(|tx| {
            let (mut edits, mut timers) = (vec![], vec![]);
            for target in targets {
                let Some((account, thread)) = thread_of(tx, target.thread)? else { continue };
                let Some((_, parts)) = parts(tx, target)? else { continue };
                let label = label_id(tx, account, SNOOZED)?.ok_or(Error::NotFound)?;
                if parts.is_empty() {
                    continue;
                }
                let has = |l: &str| parts.iter().filter(|p| p.labels.contains(l)).map(|p| p.gmail_id.clone()).collect::<Vec<_>>();
                let inbox = has("INBOX");
                if !inbox.is_empty() {
                    edits.push(Edit { account, ids: inbox, add: list(&label), remove: list("INBOX") });
                } else if has(&label).is_empty() {
                    let last = parts.iter().rfind(|p| !p.labels.contains("SENT")).unwrap_or(&parts[parts.len() - 1]);
                    edits.push(Edit { account, ids: vec![last.gmail_id.clone()], add: list(&label), remove: vec![] });
                }
                timers.push(before(tx, account, &thread, SNOOZE)?);
                set(tx, account, &thread, SNOOZE, due, target.newest, None)?;
            }
            apply(tx, &edits, Some(requested_by))?;
            refresh_timed(tx, &timers)?;
            Ok((edits, timers))
        })
    }

    /// Brings snoozed conversations back now, and forgets reminders.
    pub fn cancel_timers(&self, targets: &[Target], requested_by: &str) -> Result<Changed> {
        self.write(|tx| {
            let (mut edits, mut timers) = (vec![], vec![]);
            for target in targets {
                let Some((account, thread)) = thread_of(tx, target.thread)? else { continue };
                edits.extend(wake_edits(tx, account, &thread)?.unwrap_or_default());
                for kind in [SNOOZE, REMINDER] {
                    let before = before(tx, account, &thread, kind)?;
                    if before.was.is_some_and(|(.., fired)| fired.is_none()) {
                        timers.push(before);
                        forget(tx, account, &thread, kind)?;
                    }
                }
            }
            apply(tx, &edits, Some(requested_by))?;
            refresh_timed(tx, &timers)?;
            Ok((edits, timers))
        })
    }

    pub fn undo_timers(&self, timers: &[TimerBefore]) -> Result<()> {
        self.write(|tx| {
            for t in timers.iter().rev() {
                match t.was {
                    Some((due, after, fired)) => set(tx, t.account, &t.thread, t.kind, due, after, fired)?,
                    None => forget(tx, t.account, &t.thread, t.kind)?,
                }
            }
            refresh_timed(tx, timers)
        })
    }

    /// Returns what is due to the inbox. Call it only after catching up with Gmail, so a reply that
    /// arrived meanwhile has been seen. Conversations still downloading wait. Returns how many came back.
    pub fn run_timers(&self, account: i64, now: i64) -> Result<usize> {
        // Nearly always nothing, so don't make other writers wait for that answer.
        if !self.timers_due(account, now)? {
            return Ok(0);
        }
        self.write(|tx| {
            let due: Vec<(String, String)> = tx
                .prepare_cached(
                    "SELECT thread_id, kind FROM timers r WHERE account_id=?1 AND fired IS NULL AND due<=?2
                     AND NOT EXISTS(SELECT 1 FROM queue q WHERE q.account_id=?1 AND q.thread_id=r.thread_id AND q.failed<?3)
                     -- After a restore, timers are here before the mail they are about.
                     AND (EXISTS(SELECT 1 FROM threads t WHERE t.account_id=?1 AND t.gmail_id=r.thread_id)
                       OR EXISTS(SELECT 1 FROM accounts a WHERE a.id=?1 AND a.listed))")?
                .query_map(params![account, now, MAX_FAILURES], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut count = 0;
            for (thread, kind) in due {
                let edits = if kind == SNOOZE { wake_edits(tx, account, &thread)? } else { remind_edits(tx, account, &thread)? };
                let Some(edits) = edits else {
                    forget(tx, account, &thread, &kind)?;
                    continue;
                };
                tx.execute("UPDATE timers SET fired=? WHERE account_id=? AND thread_id=? AND kind=?", params![now, account, thread, kind])?;
                apply(tx, &edits, Some(&kind))?;
                refresh_threads(tx, account, HashSet::from([thread]))?;
                count += 1;
            }
            for thread in lost(tx, account)? {
                let Some(edits) = wake_edits(tx, account, &thread)? else { continue };
                set(tx, account, &thread, SNOOZE, now, 0, Some(now))?;
                apply(tx, &edits, Some(SNOOZE))?;
                refresh_threads(tx, account, HashSet::from([thread]))?;
                count += 1;
            }
            Ok(count)
        })
    }

    fn timers_due(&self, account: i64, now: i64) -> Result<bool> {
        let db = self.read();
        let due = db.prepare_cached("SELECT 1 FROM timers WHERE account_id=? AND fired IS NULL AND due<=?")?.exists(params![account, now])?;
        Ok(due || !lost(&db, account)?.is_empty())
    }

    /// When the next one is due.
    pub fn next_timer(&self, account: i64) -> Result<Option<i64>> {
        Ok(self.read().query_row("SELECT min(due) FROM timers WHERE account_id=? AND fired IS NULL", [account], |r| r.get(0))?)
    }

    /// Everything that will come back, soonest first. `no_reply` leaves only emails waiting for an answer.
    pub fn reminders(&self, account: Option<i64>, no_reply: bool, limit: usize) -> Result<Vec<ThreadRow>> {
        let db = self.read();
        let kind = if no_reply { "r.kind='reminder'" } else { "1" };
        let mut query = db.prepare_cached(&format!(
            "SELECT * FROM (SELECT {ROW} AS due_at FROM threads t WHERE (?1 IS NULL OR t.account_id=?1)
               AND EXISTS(SELECT 1 FROM timers r WHERE r.account_id=t.account_id AND r.thread_id=t.gmail_id AND r.fired IS NULL AND {kind}))
             WHERE due_at IS NOT NULL ORDER BY due_at LIMIT ?2"))?;
        let rows = query.query_map(params![account, limit as i64], thread_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Brings a conversation nobody answered to the inbox.
fn remind_edits(tx: &Transaction, account: i64, thread: &str) -> Result<Option<Vec<Edit>>> {
    let id: Option<i64> = tx
        .prepare_cached("SELECT id FROM threads WHERE account_id=? AND gmail_id=?")?
        .query_row(params![account, thread], |r| r.get(0))
        .optional()?;
    let Some(id) = id else { return Ok(None) };
    let Some((_, mut parts)) = parts(tx, &Target { thread: id, newest: i64::MAX })? else { return Ok(None) };
    parts.retain(|p| !p.labels.contains("TRASH") && !p.labels.contains("SPAM"));
    if parts.iter().any(|p| p.labels.contains("INBOX")) {
        return Ok(Some(vec![]));
    }
    let Some(last) = parts.iter().rfind(|p| !p.labels.contains("SENT")).or(parts.last()) else { return Ok(None) };
    // If it is also snoozed, one return is enough.
    let mut edits = wake_edits(tx, account, thread)?.unwrap_or_default();
    if edits.is_empty() {
        edits.push(Edit { account, ids: vec![last.gmail_id.clone()], add: list("INBOX"), remove: vec![] });
    }
    Ok(Some(edits))
}

/// Snoozed conversations without a timer, as after moving to a new computer.
fn lost(db: &rusqlite::Connection, account: i64) -> Result<Vec<String>> {
    let Some(snoozed) = label_id(db, account, SNOOZED)? else { return Ok(vec![]) };
    let mut query = db.prepare_cached(
        "SELECT t.gmail_id FROM thread_labels l JOIN threads t ON t.id=l.thread_id WHERE l.account_id=?1 AND l.label=?2
         AND NOT EXISTS(SELECT 1 FROM timers r WHERE r.account_id=?1 AND r.thread_id=t.gmail_id AND r.kind='snooze' AND r.fired IS NULL)")?;
    let rows = query.query_map(params![account, snoozed], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn refresh_timed(tx: &Transaction, timers: &[TimerBefore]) -> Result<()> {
    for t in timers {
        refresh_threads(tx, t.account, HashSet::from([t.thread.clone()]))?;
    }
    Ok(())
}

/// Starts waiting for an answer to an email that was just sent.
pub(crate) fn remind(tx: &Transaction, account: i64, thread: &str, due: i64, now: i64) -> Result<()> {
    set(tx, account, thread, REMINDER, due, now * 1000, None)
}

/// Someone wrote: a snoozed conversation returns early, and an answered email needs no reminder.
/// Older mail arriving late, because Kite is still downloading, changes nothing.
pub(crate) fn heard_back(tx: &Transaction, account: i64, mail: &Mail, id: i64) -> Result<()> {
    if mail.labels.iter().any(|l| matches!(l.as_str(), "SENT" | "DRAFT" | "SPAM" | "TRASH")) {
        return Ok(());
    }
    let waiting = |kind| -> Result<bool> {
        let mut query = tx.prepare_cached("SELECT 1 FROM timers WHERE account_id=? AND thread_id=? AND kind=? AND fired IS NULL AND after<?")?;
        Ok(query.exists(params![account, mail.thread_id, kind, id])?)
    };
    if waiting(SNOOZE)? {
        if let Some(edits) = wake_edits(tx, account, &mail.thread_id)? {
            apply(tx, &edits, Some(SNOOZE))?;
        }
        forget(tx, account, &mail.thread_id, SNOOZE)?;
    }
    // An out-of-office message is not an answer.
    if !mail.automatic && waiting(REMINDER)? {
        forget(tx, account, &mail.thread_id, REMINDER)?;
    }
    Ok(())
}
