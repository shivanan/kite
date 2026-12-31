//! The inbox in parts. Each conversation belongs to the first part that matches, or to "Other".
//!
//! The answer is stored next to the conversation's labels as it changes, so opening a part costs
//! the same as opening a label.

use crate::store::{labels_of, Query, Store, PRIMARY};
use crate::{Error, Result};
use rusqlite::{params, Transaction};
use serde::Serialize;
use std::collections::HashSet;

/// Kite's own labels for the parts. `SPLIT:0` is everything that no part claimed.
const PREFIX: &str = "SPLIT:";
const IMPORTANT: &str = "is:important";
/// What Gmail sorts by itself, in the order shown. You choose which ones Kite has; it starts with Primary.
const GMAIL: [(&str, &str); 6] = [("Important", IMPORTANT), ("Primary", "category:primary"), ("Promotions", "category:promotions"), ("Social", "category:social"), ("Updates", "category:updates"), ("Forums", "category:forums")];

const CATEGORIES: [&str; 5] = [PRIMARY, "CATEGORY_PROMOTIONS", "CATEGORY_SOCIAL", "CATEGORY_UPDATES", "CATEGORY_FORUMS"];

pub(crate) const SCHEMA: &str = "
-- Kite used to start with Important. Whoever left it at that gets Primary; whoever chose their own parts keeps them.
UPDATE splits SET name='Primary', query='category:primary' WHERE query='is:important' AND (SELECT count(*) FROM splits)=1;
UPDATE splits SET position=0 WHERE query='is:important';
PRAGMA user_version = 15;
";

/// One of Gmail's tabs, and whether your inbox has it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GmailTab {
    pub name: &'static str,
    pub on: bool,
}

fn is_category(query: &str) -> bool {
    query != IMPORTANT && GMAIL.iter().any(|(_, q)| *q == query)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Split {
    pub id: i64,
    pub name: String,
    pub query: String,
    /// The label to list.
    pub label: String,
    pub unread: i64,
    pub count: i64,
}

pub(crate) struct Rule {
    id: i64,
    query: Query,
}

/// Your own parts are tried before "Important", which would otherwise claim most mail. Gmail's tabs come last,
/// because every email has a category: nothing important ends up under Promotions.
pub(crate) fn rules(tx: &Transaction) -> Result<Vec<Rule>> {
    let mut query = tx.prepare_cached("SELECT id, query FROM splits ORDER BY position")?;
    let mut rows: Vec<(i64, String)> = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    rows.sort_by_key(|(_, text)| if is_category(text) { 2 } else { i32::from(text == IMPORTANT) });
    let mut rules = vec![];
    for (id, text) in rows {
        // Checked when it was added.
        rules.extend(Query::parse(&text).map(|query| Rule { id, query }));
    }
    Ok(rules)
}

/// The label for a conversation in the inbox. `messages` holds each message's ID and labels.
pub(crate) fn label_for(tx: &Transaction, account: i64, rules: &[Rule], messages: &[(i64, &HashSet<String>)]) -> Result<Option<String>> {
    if rules.is_empty() {
        return Ok(None);
    }
    for rule in rules {
        if matches(tx, account, &rule.query, messages)? {
            return Ok(Some(format!("{PREFIX}{}", rule.id)));
        }
    }
    Ok(Some(format!("{PREFIX}0")))
}

/// A conversation is where its newest email is. Without a category, such as when all of it is yours, Gmail shows it under Primary.
/// So does Kite with a category it doesn't know, or the email would be in no part at all.
fn category(messages: &[(i64, &HashSet<String>)]) -> &'static str {
    let of = |on: &HashSet<String>| CATEGORIES.into_iter().find(|c| on.contains(*c));
    messages.iter().filter_map(|(id, on)| Some((id, of(on)?))).max_by_key(|(id, _)| **id).map_or(PRIMARY, |(_, category)| category)
}

fn matches(tx: &Transaction, account: i64, query: &Query, messages: &[(i64, &HashSet<String>)]) -> Result<bool> {
    for label in &query.labels {
        if label.starts_with("CATEGORY_") {
            if category(messages) != *label {
                return Ok(false);
            }
        } else if !messages.iter().any(|(_, on)| on.contains(*label)) {
            return Ok(false);
        }
    }
    for name in &query.named {
        // As in Gmail, "label:my-label" also means the label "My label".
        let mut find = tx.prepare_cached("SELECT id FROM labels WHERE account_id=? AND lower(replace(replace(name,' ','-'),'/','-'))=?")?;
        let ids: Vec<String> = find
            .query_map(params![account, name.replace([' ', '/'], "-")], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if !messages.iter().any(|(_, on)| ids.iter().any(|id| on.contains(id))) {
            return Ok(false);
        }
    }
    let any = |sql: &str, words: &str| -> Result<bool> {
        let mut find = tx.prepare_cached(sql)?;
        for (id, _) in messages {
            if find.exists(params![id, words])? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if query.has_file && !any("SELECT 1 FROM files WHERE message_id=?1 AND content_id IS NULL AND ?2=?2", "")? {
        return Ok(false);
    }
    Ok(query.words.is_empty() || any("SELECT 1 FROM search WHERE rowid=?1 AND search MATCH ?2", &query.words)?)
}

/// Works out every inbox conversation again, after the parts themselves changed.
pub(crate) fn sort_inbox(tx: &Transaction) -> Result<()> {
    let rules = rules(tx)?;
    tx.execute("DELETE FROM thread_labels WHERE label LIKE 'SPLIT:%'", [])?;
    if rules.is_empty() {
        return Ok(());
    }
    let threads: Vec<(i64, i64, String, i64)> = tx
        .prepare("SELECT t.id, t.account_id, t.gmail_id, l.date FROM thread_labels l JOIN threads t ON t.id=l.thread_id WHERE l.label='INBOX'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (thread, account, gmail_id, date) in threads {
        let ids: Vec<i64> = tx
            .prepare_cached("SELECT id FROM messages WHERE account_id=? AND thread_id=?")?
            .query_map(params![account, gmail_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let labels = ids.iter().map(|id| labels_of(tx, *id)).collect::<Result<Vec<_>>>()?;
        let mut messages: Vec<_> = ids.into_iter().zip(&labels).collect();
        messages.retain(|(_, on)| !on.contains("TRASH") && !on.contains("SPAM"));
        if let Some(label) = label_for(tx, account, &rules, &messages)? {
            tx.prepare_cached("INSERT INTO thread_labels VALUES(?,?,?,?)")?.execute(params![thread, label, account, date])?;
        }
    }
    Ok(())
}

impl Store {
    /// The parts in the order shown, ending with "Other". Empty when the inbox isn't split.
    pub fn splits(&self, account: Option<i64>) -> Result<Vec<Split>> {
        let db = self.count();
        let mut all: Vec<Split> = db
            .prepare_cached("SELECT id, name, query FROM splits ORDER BY position")?
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                Ok(Split { id, name: r.get(1)?, query: r.get(2)?, label: format!("{PREFIX}{id}"), unread: 0, count: 0 })
            })?
            .collect::<rusqlite::Result<_>>()?;
        // With all five categories, nothing is ever left over.
        if !all.is_empty() && all.iter().filter(|s| is_category(&s.query)).count() < CATEGORIES.len() {
            all.push(Split { id: 0, name: "Other".into(), query: String::new(), label: format!("{PREFIX}0"), unread: 0, count: 0 });
        }
        let mut count = db.prepare_cached(
            "SELECT count(*), coalesce(sum(t.unread),0) FROM thread_labels l JOIN threads t ON t.id=l.thread_id
             WHERE l.label=?1 AND (?2 IS NULL OR l.account_id=?2)")?;
        for split in &mut all {
            (split.count, split.unread) = count.query_row(params![split.label, account], |r| Ok((r.get(0)?, r.get(1)?)))?;
        }
        Ok(all)
    }

    /// Adds a part for conversations matching a search.
    pub fn add_split(&self, name: &str, query: &str) -> Result<i64> {
        let usable = Query::parse(query).is_some_and(|q| q != Query::default());
        if !usable || name.trim().is_empty() {
            return Err(Error::Unusable("Kite can't sort by that. Use words, from:, to:, subject:, label:, is:unread, is:starred, is:important or has:attachment."));
        }
        self.write(|tx| {
            tx.execute("INSERT INTO splits(name, query, position) SELECT ?, ?, coalesce(max(position),0)+1 FROM splits", [name.trim(), query.trim()])?;
            let id = tx.last_insert_rowid();
            sort_inbox(tx)?;
            Ok(id)
        })
    }

    pub fn gmail_tabs(&self) -> Result<Vec<GmailTab>> {
        let known: Vec<String> = self.read().prepare_cached("SELECT query FROM splits")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(GMAIL.iter().map(|(name, query)| GmailTab { name, on: known.iter().any(|k| k == query) }).collect())
    }

    /// Shows these of Gmail's tabs and no others: Important first, then the parts you added, then the categories.
    pub fn set_gmail_tabs(&self, names: &[String]) -> Result<()> {
        self.write(|tx| {
            let last: i64 = tx.query_row("SELECT coalesce(max(position),0) FROM splits", [], |r| r.get(0))?;
            for (i, (name, query)) in GMAIL.iter().enumerate() {
                if !names.iter().any(|n| n == name) {
                    tx.execute("DELETE FROM splits WHERE query=?", [query])?;
                    continue;
                }
                let place = if *query == IMPORTANT { 0 } else { last + 1 + i as i64 };
                if tx.execute("UPDATE splits SET position=? WHERE query=?", params![place, query])? == 0 {
                    tx.execute("INSERT INTO splits(name, query, position) VALUES(?,?,?)", params![name, query, place])?;
                }
            }
            sort_inbox(tx)
        })
    }

    pub fn remove_split(&self, id: i64) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM splits WHERE id=?", [id])?;
            sort_inbox(tx)
        })
    }
}
