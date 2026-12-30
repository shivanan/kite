//! What you can do to conversations. Each action shows here at once and waits in a queue for Gmail.
//!
//! Every action records exactly which labels it changed on which message, so undoing it
//! puts back that and nothing else.

use crate::mail::Mail;
use crate::store::{add_label, find, label_id, labels_of, refresh_threads, Store, MUTED, SNOOZED};
use crate::{Error, Result};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A conversation as it was on screen.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Target {
    pub thread: i64,
    /// Messages after this one had not been seen, so they are left alone.
    pub newest: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Action {
    Archive,
    /// Back to the inbox, also from spam and bin.
    Unarchive,
    /// On or off.
    Star,
    Read,
    Unread,
    /// Read or unread.
    ToggleRead,
    Trash,
    Spam,
    /// On or off. The label must already exist.
    Mute,
    Labels { add: Vec<String>, remove: Vec<String> },
}

/// The same change to several messages in one account.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub account: i64,
    pub ids: Vec<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl Edit {
    pub fn reversed(&self) -> Self {
        Edit { add: self.remove.clone(), remove: self.add.clone(), ..self.clone() }
    }
}

/// An edit waiting to reach Gmail, made of one or more queued changes.
pub struct Waiting {
    pub changes: Vec<i64>,
    pub edit: Edit,
}

pub(crate) struct Part {
    pub id: i64,
    pub gmail_id: String,
    pub labels: HashSet<String>,
}

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

impl Store {
    /// Does something to conversations. Returns what changed, for undo; empty means nothing did.
    pub fn act(&self, targets: &[Target], action: &Action, requested_by: &str) -> Result<Vec<Edit>> {
        self.write(|tx| {
            let mut threads = vec![];
            for target in targets {
                threads.extend(parts(tx, target)?);
            }
            let has = |parts: &[Part], label: &str| parts.iter().any(|p| p.labels.contains(label));
            let any_unread = threads.iter().any(|(_, parts)| has(parts, "UNREAD"));
            let all_starred = threads.iter().all(|(_, parts)| has(parts, "STARRED"));
            let mut groups: BTreeMap<(i64, Vec<String>, Vec<String>), Vec<String>> = BTreeMap::new();
            for (account, parts) in &threads {
                let last = parts.iter().rposition(|p| !p.labels.contains("SENT")).unwrap_or(parts.len().saturating_sub(1));
                let muted = label_id(tx, *account, MUTED)?;
                // Deciding what happens to a conversation ends its snooze. The timer then finds no label and does nothing.
                let decides = matches!(action, Action::Archive | Action::Unarchive | Action::Trash | Action::Spam | Action::Mute);
                let snoozed = if decides { label_id(tx, *account, SNOOZED)? } else { None };
                for (i, part) in parts.iter().enumerate() {
                    let mine = part.labels.contains("SENT");
                    let (add, mut remove) = match action {
                        Action::Archive => (vec![], list(&["INBOX"])),
                        Action::Unarchive if mine => (vec![], list(&["TRASH"])),
                        Action::Unarchive => (list(&["INBOX"]), list(&["TRASH", "SPAM"])),
                        Action::Star if all_starred => (vec![], list(&["STARRED"])),
                        Action::Star if i == last && !has(parts, "STARRED") => (list(&["STARRED"]), vec![]),
                        Action::Read => (vec![], list(&["UNREAD"])),
                        Action::Unread if i == last => (list(&["UNREAD"]), vec![]),
                        Action::ToggleRead if any_unread => (vec![], list(&["UNREAD"])),
                        Action::ToggleRead if i == last => (list(&["UNREAD"]), vec![]),
                        Action::Trash => (list(&["TRASH"]), list(&["INBOX", "SPAM"])),
                        Action::Spam if !mine => (list(&["SPAM"]), list(&["INBOX", "TRASH"])),
                        Action::Mute => {
                            let label = muted.clone().ok_or(Error::NotFound)?;
                            match (has(parts, &label), i == last) {
                                (true, _) => (vec![], vec![label]),
                                (false, true) => (vec![label], list(&["INBOX"])),
                                (false, false) => (vec![], list(&["INBOX"])),
                            }
                        }
                        Action::Labels { add, remove } => (add.clone(), remove.clone()),
                        _ => continue,
                    };
                    remove.extend(snoozed.clone());
                    let add: Vec<_> = add.into_iter().filter(|l| !part.labels.contains(l)).collect();
                    let remove: Vec<_> = remove.into_iter().filter(|l| part.labels.contains(l)).collect();
                    if !add.is_empty() || !remove.is_empty() {
                        groups.entry((*account, add, remove)).or_default().push(part.gmail_id.clone());
                    }
                }
            }
            let edits: Vec<Edit> =
                groups.into_iter().map(|((account, add, remove), ids)| Edit { account, ids, add, remove }).collect();
            apply(tx, &edits, Some(requested_by))?;
            Ok(edits)
        })
    }

    /// Puts back what `act` changed.
    pub fn undo(&self, edits: &[Edit]) -> Result<()> {
        let back: Vec<Edit> = edits.iter().rev().map(Edit::reversed).collect();
        self.write(|tx| apply(tx, &back, Some("undo")))
    }

    /// The oldest waiting change, together with any identical ones right behind it.
    pub fn next_change(&self, account: i64) -> Result<Option<Waiting>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id, ids, add_labels, remove_labels FROM changes WHERE account_id=? ORDER BY id")?;
        let mut rows = query.query([account])?;
        let mut found: Option<Waiting> = None;
        while let Some(row) = rows.next()? {
            let edit = Edit { account, ids: unpack(row.get(1)?)?, add: unpack(row.get(2)?)?, remove: unpack(row.get(3)?)? };
            match &mut found {
                None => found = Some(Waiting { changes: vec![row.get(0)?], edit }),
                Some(w) if w.edit.add == edit.add && w.edit.remove == edit.remove && w.edit.ids.len() + edit.ids.len() <= 1000 => {
                    w.changes.push(row.get(0)?);
                    w.edit.ids.extend(edit.ids);
                }
                Some(_) => break,
            }
        }
        Ok(found)
    }

    /// Gmail has the change.
    pub fn change_done(&self, waiting: &Waiting) -> Result<()> {
        self.write(|tx| forget(tx, waiting))
    }

    /// Gmail refused the change, so take it back here too. Later changes to the same messages still count.
    pub fn change_refused(&self, waiting: &Waiting, why: &str) -> Result<()> {
        self.write(|tx| {
            for id in &waiting.changes {
                tx.execute("UPDATE log SET problem=? WHERE ? BETWEEN first_change AND last_change AND account_id=?",
                    params![format!("Undone, because Gmail refused it: {why}"), id, waiting.edit.account])?;
            }
            forget(tx, waiting)?;
            apply(tx, &[waiting.edit.reversed()], None)?;
            let ids: HashSet<_> = waiting.edit.ids.iter().cloned().collect();
            overlay(tx, waiting.edit.account, &ids)?;
            refresh(tx, waiting.edit.account, &waiting.edit.ids)
        })
    }

    pub fn changes_waiting(&self) -> Result<i64> {
        Ok(self.read().query_row("SELECT count(*) FROM changes", [], |r| r.get(0))?)
    }

    /// The account these conversations share, and each label on any of them, with whether it is on them all.
    pub fn labels_on(&self, targets: &[Target]) -> Result<Option<(i64, HashMap<String, bool>)>> {
        let mut db = self.read();
        let tx = db.transaction()?;
        let (mut account, mut labels, mut found) = (None, HashMap::<String, usize>::new(), 0);
        for target in targets {
            let Some((of, parts)) = parts(&tx, target)? else { continue };
            if account.is_some_and(|a| a != of) {
                return Ok(None);
            }
            account = Some(of);
            found += 1;
            for label in parts.into_iter().flat_map(|p| p.labels).collect::<HashSet<_>>() {
                *labels.entry(label).or_default() += 1;
            }
        }
        Ok(account.map(|a| (a, labels.into_iter().map(|(label, on)| (label, on == found)).collect())))
    }
}

fn unpack(json: String) -> Result<Vec<String>> {
    serde_json::from_str(&json).map_err(|e| Error::BadResponse(e.to_string()))
}

fn pack(items: &[String]) -> String {
    serde_json::json!(items).to_string()
}

fn forget(tx: &Transaction, waiting: &Waiting) -> Result<()> {
    for id in &waiting.changes {
        tx.execute("DELETE FROM changes WHERE id=?", [id])?;
    }
    Ok(())
}

/// The messages a target covers, oldest first. Drafts are left out: Gmail manages their labels.
pub(crate) fn parts(tx: &Transaction, target: &Target) -> Result<Option<(i64, Vec<Part>)>> {
    let found: Option<(i64, String)> = tx
        .prepare_cached("SELECT account_id, gmail_id FROM threads WHERE id=?")?
        .query_row([target.thread], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((account, thread)) = found else { return Ok(None) };
    let rows: Vec<(i64, String)> = tx
        .prepare_cached("SELECT id, gmail_id FROM messages WHERE account_id=? AND thread_id=? AND id<=? ORDER BY id")?
        .query_map(params![account, thread, target.newest], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut parts = vec![];
    for (id, gmail_id) in rows {
        let labels = labels_of(tx, id)?;
        if !labels.contains("DRAFT") {
            parts.push(Part { id, gmail_id, labels });
        }
    }
    // As in the reader: binned messages count only when there is nothing else.
    let hidden = |p: &Part| p.labels.contains("TRASH") || p.labels.contains("SPAM");
    if parts.iter().any(|p| !hidden(p)) {
        parts.retain(|p| !hidden(p));
    }
    debug_assert!(parts.iter().all(|p| p.id <= target.newest));
    Ok(Some((account, parts)))
}

/// Changes labels here and, when someone requested it, queues the change for Gmail.
pub(crate) fn apply(tx: &Transaction, edits: &[Edit], requested_by: Option<&str>) -> Result<()> {
    let mut touched: HashMap<i64, Vec<String>> = HashMap::new();
    let mut queued = vec![];
    let mut current = edits.to_vec();
    for edit in &mut current {
        for label in edit.add.iter_mut().chain(&mut edit.remove) {
            *label = crate::marks::current(tx, edit.account, label)?;
        }
    }
    for edit in &current {
        if let Some(by) = requested_by {
            tx.prepare_cached("INSERT INTO changes(account_id, ids, add_labels, remove_labels, requested_by) VALUES(?,?,?,?,?)")?
                .execute(params![edit.account, pack(&edit.ids), pack(&edit.add), pack(&edit.remove), by])?;
            queued.push((tx.last_insert_rowid(), edit));
        }
        for id in &edit.ids {
            relabel(tx, edit.account, id, &edit.add, &edit.remove)?;
        }
        touched.entry(edit.account).or_default().extend(edit.ids.iter().cloned());
    }
    if let Some(by) = requested_by {
        crate::log::note_edits(tx, &queued, by)?;
    }
    for (account, ids) in touched {
        refresh(tx, account, &ids)?;
    }
    Ok(())
}

fn relabel(tx: &Transaction, account: i64, gmail_id: &str, add: &[String], remove: &[String]) -> Result<()> {
    let Some(id) = find(tx, account, gmail_id)? else { return Ok(()) };
    for label in remove {
        tx.prepare_cached("DELETE FROM message_labels WHERE message_id=? AND label=?")?.execute(params![id, label])?;
    }
    for label in add {
        add_label(tx, id, label)?;
    }
    Ok(())
}

fn refresh(tx: &Transaction, account: i64, ids: &[String]) -> Result<()> {
    let mut threads = HashSet::new();
    for id in ids {
        let mut query = tx.prepare_cached("SELECT thread_id FROM messages WHERE account_id=? AND gmail_id=?")?;
        threads.extend(query.query_row(params![account, id], |r| r.get::<_, String>(0)).optional()?);
    }
    refresh_threads(tx, account, threads)
}

/// Repeats waiting changes on messages Gmail has just reported on, because Gmail hasn't heard of them yet.
pub(crate) fn overlay(tx: &Transaction, account: i64, updated: &HashSet<String>) -> Result<()> {
    if updated.is_empty() {
        return Ok(());
    }
    let waiting: Vec<(String, String, String)> = tx
        .prepare_cached("SELECT ids, add_labels, remove_labels FROM changes WHERE account_id=? ORDER BY id")?
        .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (ids, add, remove) in waiting {
        let (add, remove) = (unpack(add)?, unpack(remove)?);
        for id in unpack(ids)?.iter().filter(|id| updated.contains(*id)) {
            relabel(tx, account, id, &add, &remove)?;
        }
    }
    Ok(())
}

/// Archives a new message straight away if its conversation is muted.
pub(crate) fn keep_muted(tx: &Transaction, account: i64, mail: &Mail, id: i64, muted: &str) -> Result<()> {
    let in_muted_thread = tx
        .prepare_cached(
            "SELECT 1 FROM messages m JOIN message_labels l ON l.message_id=m.id
             WHERE m.account_id=? AND m.thread_id=? AND l.label=? AND m.id<>?")?
        .exists(params![account, mail.thread_id, muted, id])?;
    if in_muted_thread && mail.labels.iter().any(|l| l == "INBOX") {
        let edit = Edit { account, ids: vec![mail.gmail_id.clone()], add: vec![], remove: list(&["INBOX"]) };
        apply(tx, &[edit], Some("mute"))?;
    }
    Ok(())
}
