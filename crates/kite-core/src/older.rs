//! Which mail stays in Gmail until you ask for it.
//!
//! Kite downloads the inbox, the last year, and whatever has a star, a draft or a timer. The rest waits in the
//! queue, by ID only, until you search for it, scroll to it or open it. When any email of a conversation is here,
//! the others follow, since snoozes, reminders and mutes are about whole conversations.

use crate::store::{Filter, Store, MAX_FAILURES, RANK_RECENT, RANK_REST};
use crate::Result;
use rusqlite::{params, OptionalExtension, Transaction};

/// How far back mail is kept here.
pub const KEEP: i64 = 365 * 86_400_000;
const ALL: &str = "all_mail";

/// Per account: everything from here on is downloaded, in milliseconds. Missing until Gmail was asked for the list.
fn since_key(account: i64) -> String {
    format!("mail_since:{account}")
}

/// Asks Gmail for a place in the app, together with `before:`. `None` for those that are always here completely.
pub(crate) fn question(place: &str, filter: Option<Filter>) -> Option<(Option<&str>, String)> {
    let (label, mut words) = match place {
        "INBOX" | "DRAFT" | "STARRED" | "MUTED" | "REMINDERS" => return None,
        _ if place.starts_with("SPLIT:") => return None,
        crate::store::ALL_MAIL => (None, String::new()),
        "DONE" => (None, "-in:inbox".to_string()),
        label => (Some(label), String::new()),
    };
    words += match filter {
        None => "",
        Some(Filter::Unread) => " is:unread",
        Some(Filter::Important) => " is:important",
        Some(Filter::Starred | Filter::NoReply) => return None,
    };
    Some((label, words.trim().to_string()))
}

/// Emails of these conversations no longer wait to be asked for.
pub(crate) fn want_thread(tx: &Transaction, account: i64, thread: &str) -> Result<()> {
    tx.prepare_cached("UPDATE queue SET rank=?1 WHERE account_id=?2 AND thread_id=?3 AND rank>=?4")?
        .execute(params![RANK_RECENT, account, thread, RANK_REST])?;
    Ok(())
}

/// Whether a changed label makes an old email worth having: it is in a place that Kite always has completely.
pub(crate) fn matters(tx: &Transaction, account: i64, added: &[String]) -> Result<bool> {
    let mut kites = tx.prepare_cached("SELECT 1 FROM labels WHERE account_id=? AND id=? AND name LIKE 'Kite/%'")?;
    for label in added {
        if matches!(label.as_str(), "INBOX" | "STARRED" | "DRAFT") || kites.exists(params![account, label])? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Gmail's list has to be read again.
pub(crate) fn forget(tx: &Transaction, account: Option<i64>) -> Result<()> {
    match account {
        Some(id) => tx.execute("DELETE FROM settings WHERE key=?", [since_key(id)])?,
        None => tx.execute("DELETE FROM settings WHERE key LIKE 'mail_since:%'", [])?,
    };
    Ok(())
}

impl Store {
    /// Whether to download everything, however old.
    pub fn all_mail(&self) -> Result<bool> {
        Ok(self.setting(ALL)?.is_some_and(|v| v == "1"))
    }

    pub fn set_all_mail(&self, on: bool) -> Result<()> {
        self.set_setting(ALL, if on { "1" } else { "0" })
    }

    /// Queued mail with a lower rank is downloaded without being asked for.
    pub(crate) fn wanted_below(&self) -> Result<i64> {
        Ok(if self.all_mail()? { i64::MAX } else { RANK_REST })
    }

    /// From when on an account's mail is here.
    pub(crate) fn mail_since(&self, account: i64) -> Result<Option<i64>> {
        Ok(self.setting(&since_key(account))?.and_then(|v| v.parse().ok()))
    }

    /// `messages` and whatever belongs to a conversation or timer that is here no longer wait to be asked for.
    pub(crate) fn want(&self, account: i64, messages: &[crate::gmail::MessageRef], since: i64) -> Result<()> {
        self.write(|tx| {
            crate::store::enqueue(tx, account, messages, RANK_RECENT)?;
            let threads: Vec<String> = tx
                .prepare("SELECT DISTINCT q.thread_id FROM queue q WHERE q.account_id=?1 AND q.rank>=?2
                    AND (EXISTS(SELECT 1 FROM threads t WHERE t.account_id=?1 AND t.gmail_id=q.thread_id)
                      OR EXISTS(SELECT 1 FROM timers r WHERE r.account_id=?1 AND r.thread_id=q.thread_id AND r.fired IS NULL))")?
                .query_map(params![account, RANK_REST], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for thread in threads.iter().map(String::as_str).chain(messages.iter().map(|m| m.thread_id.as_str())) {
                want_thread(tx, account, thread)?;
            }
            tx.execute("INSERT OR REPLACE INTO settings VALUES(?,?)", params![since_key(account), since.to_string()])?;
            Ok(())
        })
    }

    /// Kite's own labels, whose conversations it needs completely.
    pub(crate) fn kite_labels(&self, account: i64) -> Result<Vec<String>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id FROM labels WHERE account_id=? AND name LIKE 'Kite/%' AND id NOT LIKE 'new:%'")?;
        let rows = query.query_map([account], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// From when on a place is complete here. Older mail may have gaps. `None` means there are none.
    pub fn complete_since(&self, account: Option<i64>, place: &str, filter: Option<Filter>) -> Result<Option<i64>> {
        if self.all_mail()? || question(place, filter).is_none() {
            return Ok(None);
        }
        let mut latest = None;
        for a in self.accounts()?.iter().filter(|a| account.is_none_or(|id| id == a.id)) {
            // All of them are still waiting to be listed, or nothing older is left in Gmail.
            let older = self.read().prepare_cached("SELECT 1 FROM queue WHERE account_id=? AND rank>=? AND failed<? LIMIT 1")?.exists(params![a.id, RANK_REST, MAX_FAILURES])?;
            if older {
                latest = latest.max(self.mail_since(a.id)?);
            }
        }
        Ok(latest)
    }

    /// For the self-test: as if Gmail had more, from before `since`.
    pub fn pretend_older(&self, since: Option<i64>) -> Result<()> {
        self.write(|tx| {
            forget(tx, None)?;
            tx.execute("DELETE FROM queue", [])?;
            let accounts: Vec<i64> = tx.prepare("SELECT id FROM accounts")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for account in accounts.into_iter().filter(|_| since.is_some()) {
                tx.execute("INSERT INTO queue(account_id, gmail_id, thread_id, rank) VALUES(?,'older','older',?)", params![account, RANK_REST])?;
                tx.execute("INSERT INTO settings VALUES(?,?)", params![since_key(account), since.map(|s| s.to_string())])?;
            }
            Ok(())
        })
    }

    pub(crate) fn date_of(&self, account: i64, gmail_id: &str) -> Result<Option<i64>> {
        Ok(self.read().prepare_cached("SELECT date FROM messages WHERE account_id=? AND gmail_id=?")?.query_row(params![account, gmail_id], |r| r.get(0)).optional()?)
    }
}
