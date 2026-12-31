//! All mail on this computer. One SQLite file for every account.
//!
//! Lists come from `threads` and `thread_labels`, which are kept up to date as messages change,
//! so opening a view reads only the rows it shows.

use crate::attachments;
use crate::gmail::{Alias, Label, MessageRef};
use crate::mail::{addresses, File, Headers, Mail};
use crate::{people, Error, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Kite's own label for everything outside spam and bin.
pub const ALL_MAIL: &str = "ALL";

const SCHEMA: &str = "
CREATE TABLE accounts(id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, history_id TEXT, listed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE labels(account_id INTEGER, id TEXT, name TEXT, kind TEXT, PRIMARY KEY(account_id, id)) WITHOUT ROWID;
-- id is the date in milliseconds times 1000 plus a tie-breaker, so id order is date order.
-- Search relies on this to find the newest matches without sorting them all.
CREATE TABLE messages(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, gmail_id TEXT NOT NULL, thread_id TEXT NOT NULL,
  date INTEGER NOT NULL, from_name TEXT, from_addr TEXT, recipients TEXT, subject TEXT, snippet TEXT,
  UNIQUE(account_id, gmail_id));
CREATE INDEX messages_by_thread ON messages(account_id, thread_id);
CREATE TABLE bodies(message_id INTEGER PRIMARY KEY, html TEXT, text TEXT);
CREATE TABLE files(id INTEGER PRIMARY KEY, message_id INTEGER NOT NULL, attachment_id TEXT, name TEXT, mime TEXT, size INTEGER, content_id TEXT);
CREATE INDEX files_by_message ON files(message_id);
CREATE TABLE message_labels(message_id INTEGER, label TEXT, PRIMARY KEY(message_id, label)) WITHOUT ROWID;
CREATE TABLE threads(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, gmail_id TEXT NOT NULL, senders TEXT, subject TEXT,
  snippet TEXT, date INTEGER, unread INTEGER, count INTEGER, UNIQUE(account_id, gmail_id));
CREATE TABLE thread_labels(thread_id INTEGER, label TEXT, account_id INTEGER, date INTEGER, PRIMARY KEY(thread_id, label)) WITHOUT ROWID;
CREATE INDEX unified_view ON thread_labels(label, date DESC, thread_id);
CREATE INDEX account_view ON thread_labels(account_id, label, date DESC, thread_id);
-- Messages known to exist in Gmail but not downloaded yet. Lowest rank first.
CREATE TABLE queue(account_id INTEGER, gmail_id TEXT, thread_id TEXT, rank INTEGER, delayed INTEGER NOT NULL DEFAULT 0,
  failed INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(account_id, gmail_id)) WITHOUT ROWID;
CREATE INDEX queue_order ON queue(account_id, delayed, rank);
CREATE INDEX queue_by_thread ON queue(account_id, thread_id);
CREATE TABLE image_senders(addr TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE VIRTUAL TABLE search USING fts5(subject, sender, recipients, body, content='', contentless_delete=1, prefix='2 3');
PRAGMA user_version = 1;
";

const SCHEMA_2: &str = "
ALTER TABLE messages ADD COLUMN reply_to TEXT;
-- NULL on mail downloaded before Kite kept these; fetched again when needed.
ALTER TABLE messages ADD COLUMN message_id TEXT;
ALTER TABLE messages ADD COLUMN refs TEXT;
ALTER TABLE messages ADD COLUMN unsubscribe TEXT;
ALTER TABLE messages ADD COLUMN one_click INTEGER NOT NULL DEFAULT 0;
-- Label changes already shown here but not yet confirmed by Gmail, oldest first. Lists are JSON.
CREATE TABLE changes(id INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL, ids TEXT NOT NULL,
  add_labels TEXT NOT NULL, remove_labels TEXT NOT NULL, requested_by TEXT NOT NULL);
CREATE TABLE drafts(id INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL, state TEXT NOT NULL, content TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '', send_id TEXT, pending TEXT, send_at INTEGER, requested_by TEXT, updated INTEGER NOT NULL);
CREATE TABLE aliases(account_id INTEGER, email TEXT, name TEXT, signature TEXT, is_default INTEGER, PRIMARY KEY(account_id, email)) WITHOUT ROWID;
CREATE TABLE people(addr TEXT PRIMARY KEY, name TEXT, received INTEGER NOT NULL DEFAULT 0, written INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
INSERT INTO people(addr, name, received) SELECT from_addr, max(from_name), count(*) FROM messages WHERE from_addr LIKE '%@%' GROUP BY from_addr;
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT) WITHOUT ROWID;
PRAGMA user_version = 2;
";

const SCHEMA_3: &str = "
-- What comes back later. `after` is the newest message known when it was set; `fired` is when it came back.
CREATE TABLE timers(account_id INTEGER, thread_id TEXT, kind TEXT, due INTEGER NOT NULL, after INTEGER NOT NULL, fired INTEGER,
  PRIMARY KEY(account_id, thread_id, kind)) WITHOUT ROWID;
CREATE TABLE splits(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, query TEXT NOT NULL, position INTEGER NOT NULL);
INSERT INTO splits(name, query, position) VALUES('Important', 'is:important', 1);
CREATE TABLE snippets(id INTEGER PRIMARY KEY, name TEXT NOT NULL, html TEXT NOT NULL);
-- Copies in Gmail's drafts of scheduled emails you took back.
CREATE TABLE leftovers(account_id INTEGER, draft_id TEXT, message_id TEXT, PRIMARY KEY(account_id, draft_id)) WITHOUT ROWID;
CREATE VIEW scheduled_copies AS SELECT json_extract(pending, '$.draft_message_id') AS copy FROM drafts WHERE pending IS NOT NULL;
PRAGMA user_version = 3;
";

const SCHEMA_4: &str = "
-- What Kite did, without subjects or text. `first_change` to `last_change` are its rows in `changes` until Gmail has them.
CREATE TABLE log(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, account_id INTEGER, who TEXT NOT NULL, what TEXT NOT NULL, thread_id TEXT,
  count INTEGER NOT NULL DEFAULT 1, first_change INTEGER, last_change INTEGER, problem TEXT);
PRAGMA user_version = 4;
";

const SCHEMA_5: &str = "
-- Whether the sender placed it inside the text. NULL on mail from before Kite kept this; asked for when it matters.
ALTER TABLE files ADD COLUMN inline INTEGER;
-- Only filled in for files that share their name and size with another in the conversation.
ALTER TABLE files ADD COLUMN hash TEXT;
PRAGMA user_version = 5;
";
/// For the full-page list.
const SCHEMA_6: &str = "
-- Attachments without signature images. NULL on mail from before Kite counted them, until `count_files` gets there.
ALTER TABLE messages ADD COLUMN files INTEGER;
-- Google Drive files it links to, separated by spaces. Replies repeat them, so they are only counted per conversation.
ALTER TABLE messages ADD COLUMN links TEXT;
CREATE INDEX uncounted ON messages(id) WHERE files IS NULL;
ALTER TABLE threads ADD COLUMN files INTEGER NOT NULL DEFAULT 0;
-- One of the six label colours. NULL until Gmail was asked.
ALTER TABLE labels ADD COLUMN tone TEXT;
PRAGMA user_version = 6;
";
/// Attachments in the list itself.
const SCHEMA_7: &str = "
-- The attachments and shared files to show, as JSON. NULL on mail from before Kite kept this, until `count_files` gets there.
ALTER TABLE messages ADD COLUMN shown TEXT;
DROP INDEX uncounted;
CREATE INDEX unshown ON messages(id) WHERE shown IS NULL;
-- The same for the conversation, newest first: how many were left out, and the rest.
ALTER TABLE threads ADD COLUMN shown TEXT NOT NULL DEFAULT '[0,[]]';
PRAGMA user_version = 7;
";
const UPGRADES: [&str; 15] = [SCHEMA, SCHEMA_2, SCHEMA_3, SCHEMA_4, SCHEMA_5, SCHEMA_6, SCHEMA_7, crate::agenda::SCHEMA, crate::event_changes::SCHEMA, crate::invitations::SCHEMA, crate::reminders::SCHEMA, crate::event_emails::SCHEMA, crate::marks::SCHEMA, crate::codes::SCHEMA, crate::splits::SCHEMA];

/// Sync stops when less than this is free, in bytes, so the Mac itself doesn't run out.
const KEEP_FREE: u64 = 1_000_000_000;

/// Kite's own label for muted conversations, kept in Gmail so every device agrees.
pub const MUTED: &str = "Kite/Muted";
/// The same, for conversations that will come back.
pub const SNOOZED: &str = "Kite/Snoozed";

/// Ranks: new mail, the inbox, recent mail, and everything else.
pub const RANK_NEW: i64 = -1;
pub const RANK_INBOX: i64 = 0;
/// The last year, and older mail that belongs to something here.
pub(crate) const RANK_RECENT: i64 = 500_000_000;
/// Waits until you ask for it, see `older.rs`.
pub const RANK_REST: i64 = 1_000_000_000;
/// After this many refusals Kite stops asking for a message and says so in the status.
pub(crate) const MAX_FAILURES: i64 = 3;

pub struct Store {
    path: PathBuf,
    pub(crate) damaged: AtomicBool,
    keep_free: AtomicU64,
    pub(crate) writer: Mutex<Connection>,
    /// Separate, so reading never waits for sync to finish writing.
    reader: Mutex<Connection>,
    counter: Mutex<Connection>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Account {
    pub id: i64,
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRow {
    pub id: i64,
    pub account_id: i64,
    pub senders: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub unread: bool,
    pub count: i64,
    pub starred: bool,
    /// The last message this row knew about. Actions leave anything newer alone.
    pub newest: i64,
    /// When it came back to the inbox by itself.
    pub returned: Option<i64>,
    /// When it will come back.
    pub due: Option<i64>,
    /// The latest person to write, other than you.
    pub initials: String,
    pub tone: &'static str,
    /// Attachments, without signature images.
    pub files: i64,
    /// The newest of them first, each file once.
    pub shown: Vec<attachments::Chip>,
    /// How many more there are than `shown`.
    pub more: usize,
    pub labels: Vec<Chip>,
}

/// One of your labels on a conversation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Chip {
    pub id: String,
    pub name: String,
    pub tone: String,
}

/// Narrows a list.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Filter {
    Unread,
    Starred,
    Important,
    /// Sent with a reminder, and nobody has answered.
    NoReply,
}

pub struct Thread {
    pub account_id: i64,
    pub gmail_id: String,
    pub messages: Vec<StoredMail>,
}

pub struct StoredMail {
    pub id: i64,
    pub unread: bool,
    pub mail: Mail,
    /// Same order as `mail.files`.
    pub file_ids: Vec<i64>,
}

pub struct StoredFile {
    pub account_id: i64,
    pub message_gmail_id: String,
    pub file: File,
}

/// An address you can send from.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sender {
    pub email: String,
    pub name: String,
    pub signature: String,
}

/// One change reported by Gmail, in the order it happened.
pub enum Change {
    Added(MessageRef),
    Deleted(MessageRef),
    Labels { message: MessageRef, add: Vec<String>, remove: Vec<String> },
}

/// What a full comparison with Gmail found.
pub struct Snapshot {
    pub messages: Vec<MessageRef>,
    pub labels: HashMap<String, HashSet<String>>,
}

/// What one account has on this computer.
#[derive(Debug, PartialEq, Serialize)]
pub struct Counts {
    pub messages: i64,
    pub downloading: i64,
    /// Stay in Gmail until you ask for them.
    pub older: i64,
    /// Gmail refused to hand these over.
    pub failed: i64,
    /// Actions Gmail hasn't confirmed.
    pub changes: i64,
    /// Unsent emails, including the scheduled ones.
    pub drafts: i64,
    pub scheduled: i64,
    pub snoozed: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Queue {
    pub waiting: i64,
    pub failed: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let connect = || -> Result<Connection> {
            let db = Connection::open(path)?;
            db.busy_timeout(std::time::Duration::from_secs(5))?;
            db.pragma_update(None, "journal_mode", "WAL")?;
            db.pragma_update(None, "synchronous", "NORMAL")?;
            db.pragma_update(None, "cache_size", -32_000)?;
            db.pragma_update(None, "mmap_size", 1_i64 << 30)?;
            db.set_prepared_statement_cache_capacity(64);
            Ok(db)
        };
        let mut writer = connect()?;
        let version: i64 = writer.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > UPGRADES.len() as i64 {
            return Err(Error::Unusable("Your mail was last opened by a newer version of Kite. Use that one."));
        }
        if version > 0 && version < UPGRADES.len() as i64 {
            crate::backup::copy(path.parent().unwrap_or(Path::new(".")), &format!("before-version-{}.sqlite3", UPGRADES.len()))?;
        }
        for upgrade in UPGRADES.iter().skip(version as usize) {
            // Each upgrade happens completely or not at all.
            let tx = writer.transaction()?;
            tx.execute_batch(upgrade)?;
            if [SCHEMA_3, crate::splits::SCHEMA].contains(upgrade) {
                crate::splits::sort_inbox(&tx)?;
            }
            tx.commit()?;
        }
        Ok(Self {
            path: path.into(),
            damaged: AtomicBool::new(false),
            keep_free: AtomicU64::new(KEEP_FREE),
            reader: Mutex::new(connect()?),
            counter: Mutex::new(connect()?),
            writer: Mutex::new(writer),
        })
    }

    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    pub fn keep_free(&self, bytes: u64) {
        self.keep_free.store(bytes, Ordering::Relaxed);
    }

    /// An error once the disk is almost full.
    pub fn room(&self) -> Result<()> {
        if crate::backup::free_space(self.folder())? < self.keep_free.load(Ordering::Relaxed) {
            return Err(Error::DiskFull);
        }
        Ok(())
    }

    /// An error once damage was found. Writing more could make it worse.
    pub(crate) fn usable(&self) -> Result<()> {
        if self.damaged.load(Ordering::Relaxed) { Err(Error::Damaged) } else { Ok(()) }
    }

    pub(crate) fn read(&self) -> MutexGuard<'_, Connection> {
        self.reader.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// For counting whole places, which takes a while in a big inbox. Lists don't wait for it.
    pub(crate) fn count(&self) -> MutexGuard<'_, Connection> {
        self.counter.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        self.usable()?;
        let mut db = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let result = (|| {
            let tx = db.transaction()?;
            let result = work(&tx)?;
            tx.commit()?;
            Ok(result)
        })();
        if matches!(result, Err(Error::Damaged)) {
            self.set_damaged();
        }
        result
    }

    // Accounts and labels

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id, email FROM accounts ORDER BY id")?;
        let rows = query.query_map([], |r| Ok(Account { id: r.get(0)?, email: r.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_account(&self, email: &str) -> Result<i64> {
        self.write(|tx| {
            tx.execute("INSERT OR IGNORE INTO accounts(email) VALUES(?)", [email])?;
            Ok(tx.query_row("SELECT id FROM accounts WHERE email=?", [email], |r| r.get(0))?)
        })
    }

    pub fn counts(&self, account: i64) -> Result<Counts> {
        let wanted = self.wanted_below()?;
        Ok(self.read().query_row(
            "SELECT (SELECT count(*) FROM messages WHERE account_id=?1),
               (SELECT count(*) FROM queue WHERE account_id=?1 AND failed<?2 AND rank<?3),
               (SELECT count(*) FROM queue WHERE account_id=?1 AND failed>=?2),
               (SELECT count(*) FROM changes WHERE account_id=?1),
               (SELECT count(*) FROM drafts WHERE account_id=?1),
               (SELECT count(*) FROM drafts WHERE account_id=?1 AND state='scheduled'),
               (SELECT count(*) FROM timers WHERE account_id=?1 AND kind='snooze' AND fired IS NULL),
               (SELECT count(*) FROM queue WHERE account_id=?1 AND failed<?2 AND rank>=?3)",
            params![account, MAX_FAILURES, wanted],
            |r| Ok(Counts { messages: r.get(0)?, downloading: r.get(1)?, failed: r.get(2)?, changes: r.get(3)?, drafts: r.get(4)?, scheduled: r.get(5)?, snoozed: r.get(6)?, older: r.get(7)? }),
        )?)
    }

    /// Asks again for messages Gmail refused.
    pub fn retry_failed(&self) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE queue SET failed=0, delayed=0 WHERE failed>0", []).map(|_| ())?))
    }

    pub fn labels(&self, account: i64) -> Result<Vec<(String, String)>> {
        let db = self.read();
        let mut query = db.prepare_cached(&format!(
            "SELECT id, name FROM labels WHERE account_id=? AND kind='user' AND name NOT IN ('{MUTED}','{SNOOZED}') AND name NOT LIKE 'Kite/Snoozed/%' AND name NOT LIKE 'Kite/Reminder/%' ORDER BY name COLLATE NOCASE"))?;
        let rows = query.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_labels(&self, account: i64, labels: &[Label]) -> Result<()> {
        self.write(|tx| {
            let tones: HashMap<String, Option<String>> = tx
                .prepare("SELECT id, tone FROM labels WHERE account_id=?")?
                .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute("DELETE FROM labels WHERE account_id=? AND id NOT LIKE 'new:%'", [account])?;
            for l in labels {
                tx.execute("INSERT INTO labels(account_id, id, name, kind, tone) VALUES(?,?,?,?,?)", params![account, l.id, l.name, l.kind, tones.get(&l.id)])?;
            }
            crate::marks::use_made(tx, account)
        })
    }

    /// Your labels whose colour Gmail hasn't been asked about.
    pub fn labels_without_tone(&self, account: i64) -> Result<Vec<String>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT id FROM labels WHERE account_id=? AND kind='user' AND tone IS NULL AND name NOT LIKE 'Kite/Snoozed/%' AND name NOT LIKE 'Kite/Reminder/%'")?;
        let rows = query.query_map([account], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_label_tone(&self, account: i64, label: &str, tone: &str) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE labels SET tone=? WHERE account_id=? AND id=?", params![tone, account, label]).map(drop)?))
    }

    /// Unread conversations in each account's inbox.
    pub fn inbox_unread(&self) -> Result<Vec<(i64, i64)>> {
        let db = self.count();
        let mut query = db.prepare_cached(
            "SELECT a.id, (SELECT count(*) FROM thread_labels u JOIN threads t ON t.id=u.thread_id
               WHERE u.account_id=a.id AND u.label='UNREAD' AND t.unread
                 AND EXISTS(SELECT 1 FROM thread_labels i WHERE i.thread_id=u.thread_id AND i.label='INBOX')) FROM accounts a ORDER BY a.id")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn message_count(&self, account: i64) -> Result<i64> {
        Ok(self.read().prepare_cached("SELECT count(*) FROM messages WHERE account_id=?")?.query_row([account], |r| r.get(0))?)
    }

    // Sync position and download queue

    /// Gmail's history position, or `None` before the first sync.
    pub fn cursor(&self, account: i64) -> Result<Option<String>> {
        Ok(self.read().query_row("SELECT history_id FROM accounts WHERE id=?", [account], |r| r.get(0))?)
    }

    /// Records the first sync: where to resume from, and the inbox to download.
    pub fn begin(&self, account: i64, cursor: &str, inbox: &[MessageRef]) -> Result<()> {
        self.write(|tx| {
            enqueue(tx, account, inbox, RANK_INBOX)?;
            set_cursor(tx, account, cursor)
        })
    }

    /// Whether every message in the mailbox has been queued.
    pub fn listed(&self, account: i64) -> Result<bool> {
        Ok(self.read().query_row("SELECT listed FROM accounts WHERE id=?", [account], |r| r.get(0))?)
    }

    pub fn set_listed(&self, account: i64) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE accounts SET listed=1 WHERE id=?", [account]).map(|_| ())?))
    }

    pub fn enqueue(&self, account: i64, messages: &[MessageRef], rank: i64) -> Result<()> {
        self.write(|tx| enqueue(tx, account, messages, rank))
    }

    pub fn next_queued(&self, account: i64, limit: usize) -> Result<Vec<String>> {
        let wanted = self.wanted_below()?;
        let db = self.read();
        // One step per value of `delayed`, so that it never walks past the older mail, which can be hundreds of thousands.
        let mut step = db.prepare_cached("SELECT min(delayed) FROM queue WHERE account_id=? AND delayed>=?")?;
        let mut query = db.prepare_cached("SELECT gmail_id FROM queue WHERE account_id=? AND delayed=? AND rank<? AND failed<? ORDER BY rank LIMIT ?")?;
        let (mut ids, mut delayed) = (vec![], 0_i64);
        while ids.len() < limit {
            let Some(next) = step.query_row(params![account, delayed], |r| r.get::<_, Option<i64>>(0))? else { break };
            let rows = query.query_map(params![account, next, wanted, MAX_FAILURES, (limit - ids.len()) as i64], |r| r.get(0))?;
            for id in rows {
                ids.push(id?);
            }
            delayed = next + 1;
        }
        Ok(ids)
    }

    pub fn queued_in_thread(&self, account: i64, thread: &str) -> Result<Vec<String>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT gmail_id FROM queue WHERE account_id=? AND thread_id=? AND failed<?")?;
        let rows = query.query_map(params![account, thread, MAX_FAILURES], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn queue(&self, account: i64) -> Result<Queue> {
        let wanted = self.wanted_below()?;
        Ok(self.read().query_row(
            "SELECT COUNT(*) FILTER (WHERE failed<?2 AND rank<?3), COUNT(*) FILTER (WHERE failed>=?2) FROM queue WHERE account_id=?1",
            params![account, MAX_FAILURES, wanted],
            |r| Ok(Queue { waiting: r.get(0)?, failed: r.get(1)? }),
        )?)
    }

    pub fn unqueue(&self, account: i64, gmail_id: &str) -> Result<()> {
        self.write(|tx| unqueue(tx, account, gmail_id))
    }

    /// Lets other messages go first. `refused` also counts towards giving up on it.
    pub fn delay(&self, account: i64, gmail_id: &str, refused: bool) -> Result<()> {
        self.write(|tx| {
            tx.execute("UPDATE queue SET delayed=delayed+1, failed=failed+? WHERE account_id=? AND gmail_id=?",
                params![refused as i64, account, gmail_id])?;
            Ok(())
        })
    }

    pub fn has(&self, account: i64, gmail_id: &str) -> Result<bool> {
        Ok(find(&self.read(), account, gmail_id)?.is_some())
    }

    // Changes to mail

    pub fn save(&self, account: i64, mails: &[Mail]) -> Result<()> {
        self.write(|tx| {
            // A download can finish just after its account was removed.
            if !tx.prepare_cached("SELECT 1 FROM accounts WHERE id=?")?.exists([account])? {
                return Ok(());
            }
            let mut touched = HashSet::new();
            let muted = label_id(tx, account, MUTED)?;
            for mail in mails {
                let is_new = find(tx, account, &mail.gmail_id)?.is_none();
                let id = insert(tx, account, mail)?;
                unqueue(tx, account, &mail.gmail_id)?;
                if let Some(muted) = muted.as_ref().filter(|_| is_new) {
                    crate::actions::keep_muted(tx, account, mail, id, muted)?;
                }
                if is_new {
                    crate::timers::heard_back(tx, account, mail, id)?;
                }
                crate::older::want_thread(tx, account, &mail.thread_id)?;
                touched.insert(mail.thread_id.clone());
            }
            let ids = mails.iter().map(|m| m.gmail_id.clone()).collect();
            crate::actions::overlay(tx, account, &ids)?;
            refresh_threads(tx, account, touched)
        })
    }

    /// Applies Gmail's changes and moves the sync position together, so a crash can't separate them.
    pub fn apply(&self, account: i64, changes: &[Change], cursor: &str) -> Result<()> {
        self.write(|tx| {
            let (mut touched, mut ids) = (HashSet::new(), HashSet::new());
            for change in changes {
                let (Change::Added(message) | Change::Deleted(message) | Change::Labels { message, .. }) = change;
                let known = find(tx, account, &message.id)?;
                match (change, known) {
                    (Change::Deleted(_), Some(id)) => delete(tx, id)?,
                    (Change::Deleted(_), None) => unqueue(tx, account, &message.id)?,
                    (Change::Labels { add, remove, .. }, Some(id)) => {
                        for label in remove {
                            tx.prepare_cached("DELETE FROM message_labels WHERE message_id=? AND label=?")?.execute(params![id, label])?;
                        }
                        for label in add {
                            add_label(tx, id, label)?;
                        }
                    }
                    // An old email that stays in Gmail gets its labels when you ask for it.
                    (Change::Labels { add, .. }, None) if waits(tx, account, &message.id)? && !crate::older::matters(tx, account, add)? => {}
                    // The download brings the current labels with it.
                    (_, None) => enqueue(tx, account, std::slice::from_ref(message), RANK_NEW)?,
                    (Change::Added(_), Some(_)) => {}
                }
                if known.is_some() {
                    touched.insert(message.thread_id.clone());
                    ids.insert(message.id.clone());
                }
            }
            crate::actions::overlay(tx, account, &ids)?;
            refresh_threads(tx, account, touched)?;
            set_cursor(tx, account, cursor)
        })
    }

    /// Makes local mail match `snapshot`, after Gmail has forgotten the old sync position.
    pub fn rebuild(&self, account: i64, snapshot: &Snapshot, cursor: &str) -> Result<()> {
        self.write(|tx| {
            let exists: HashSet<&str> = snapshot.messages.iter().map(|m| m.id.as_str()).collect();
            let local: Vec<(i64, String, String)> = tx
                .prepare("SELECT id, gmail_id, thread_id FROM messages WHERE account_id=?")?
                .query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let (mut touched, mut ids) = (HashSet::new(), HashSet::new());
            for (id, gmail_id, thread) in local {
                if !exists.contains(gmail_id.as_str()) {
                    delete(tx, id)?;
                    touched.insert(thread);
                    continue;
                }
                let now: HashSet<String> =
                    snapshot.labels.iter().filter(|(_, ids)| ids.contains(&gmail_id)).map(|(l, _)| l.clone()).collect();
                if now != labels_of(tx, id)? {
                    set_message_labels(tx, id, now.iter())?;
                    touched.insert(thread);
                    ids.insert(gmail_id);
                }
            }
            crate::actions::overlay(tx, account, &ids)?;
            tx.execute("DELETE FROM queue WHERE account_id=?", [account])?;
            crate::older::forget(tx, Some(account))?;
            enqueue(tx, account, &snapshot.messages, RANK_REST)?;
            if let Some(inbox) = snapshot.labels.get("INBOX") {
                let inbox: Vec<_> = snapshot.messages.iter().filter(|m| inbox.contains(&m.id)).cloned().collect();
                enqueue(tx, account, &inbox, RANK_INBOX)?;
            }
            refresh_threads(tx, account, touched)?;
            tx.execute("UPDATE accounts SET listed=1 WHERE id=?", [account])?;
            set_cursor(tx, account, cursor)
        })
    }

    // Reading

    /// Newest threads with a label, for one account or all of them.
    pub fn threads(&self, account: Option<i64>, label: &str, limit: usize) -> Result<Vec<ThreadRow>> {
        self.threads_since(account, label, limit, i64::MIN)
    }

    fn threads_since(&self, account: Option<i64>, label: &str, limit: usize, since: i64) -> Result<Vec<ThreadRow>> {
        let db = self.read();
        let filter = if account.is_some() { "l.account_id=?3 AND" } else { "?3 IS NULL AND" };
        let mut query = db.prepare_cached(&format!(
            "SELECT {ROW} FROM thread_labels l JOIN threads t ON t.id=l.thread_id
             WHERE {filter} l.label=?1 AND l.date>=?4 ORDER BY l.date DESC, l.thread_id LIMIT ?2"))?;
        let rows = query.query_map(params![label, limit as i64, account, since], thread_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Lists a place in the app: a label, or one of Kite's own views.
    /// `keep` stays listed even if it no longer passes the filter, so reading an email doesn't make it vanish.
    pub fn place(&self, account: Option<i64>, label: &str, filter: Option<Filter>, keep: Option<i64>, limit: usize) -> Result<Vec<ThreadRow>> {
        self.place_since(account, label, filter, keep, limit, None)
    }

    /// The same, without mail from before `since`.
    pub fn place_since(&self, account: Option<i64>, label: &str, filter: Option<Filter>, keep: Option<i64>, limit: usize, since: Option<i64>) -> Result<Vec<ThreadRow>> {
        let since = since.unwrap_or(i64::MIN);
        if label == "REMINDERS" {
            return self.reminders(account, filter == Some(Filter::NoReply), limit);
        }
        if filter.is_none() && !matches!(label, "DONE" | "MUTED" | "DRAFT") {
            return self.threads_since(account, label, limit, since);
        }
        let has = |l: &str| format!("EXISTS(SELECT 1 FROM thread_labels f WHERE f.thread_id=t.id AND f.label='{l}')");
        let mut conditions = vec!["(?1 IS NULL OR l.account_id=?1)".to_string()];
        let mut wanted = "?2".to_string();
        match label {
            // Archived: everything that isn't in the inbox and isn't only your own writing.
            "DONE" => conditions.extend([format!("NOT {}", has("INBOX")),
                "EXISTS(SELECT 1 FROM messages m WHERE m.account_id=t.account_id AND m.thread_id=t.gmail_id
                 AND NOT EXISTS(SELECT 1 FROM message_labels o WHERE o.message_id=m.id AND o.label IN ('SENT','DRAFT','TRASH','SPAM')))".into()]),
            "MUTED" => wanted = format!("(SELECT id FROM labels WHERE account_id=a.id AND name='{MUTED}')"),
            // An email waiting for its time is also in Gmail's drafts. Kite lists its own copy.
            "DRAFT" => conditions.push("EXISTS(SELECT 1 FROM messages m JOIN message_labels o ON o.message_id=m.id AND o.label='DRAFT'
                 WHERE m.account_id=t.account_id AND m.thread_id=t.gmail_id AND m.gmail_id NOT IN (SELECT copy FROM scheduled_copies))".into()),
            _ => {}
        }
        if let Some(filter) = filter {
            let label = match filter {
                Filter::Unread => "UNREAD",
                Filter::Starred => "STARRED",
                Filter::Important => "IMPORTANT",
                Filter::NoReply => return self.reminders(account, true, limit),
            };
            conditions.push(format!("({} OR t.id IS ?3)", has(label)));
        } else {
            conditions.push("(1 OR ?3)".into());
        }
        let source = if label == "MUTED" { "accounts a CROSS JOIN thread_labels l ON l.account_id=a.id" } else { "thread_labels l" };
        let sql = format!("SELECT {ROW} FROM {source} CROSS JOIN threads t ON t.id=l.thread_id
            WHERE l.label={wanted} AND {} AND ?2=?2 AND l.date>=?5 ORDER BY l.date DESC, l.thread_id LIMIT ?4", conditions.join(" AND "));
        let label = if label == "DONE" { ALL_MAIL } else { label };
        let db = self.read();
        let mut query = db.prepare_cached(&sql)?;
        let rows = query.query_map(params![account, label, keep, limit as i64, since], thread_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // People, addresses and settings

    pub fn set_aliases(&self, account: i64, aliases: &[Alias]) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM aliases WHERE account_id=?", [account])?;
            // Gmail refuses to send from an address that isn't verified.
            for a in aliases.iter().filter(|a| a.is_primary || a.verification_status == "accepted") {
                let signature = crate::email_html::clean_outgoing(&a.signature);
                tx.execute("INSERT OR REPLACE INTO aliases VALUES(?,?,?,?,?)",
                    params![account, a.send_as_email.to_lowercase(), a.display_name, signature, a.is_default])?;
            }
            Ok(())
        })
    }

    /// Default first. Falls back to the account's own address before Gmail has been asked.
    pub fn aliases(&self, account: i64) -> Result<Vec<Sender>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT email, name, signature FROM aliases WHERE account_id=? ORDER BY is_default DESC, email")?;
        let rows = query.query_map([account], |r| Ok(Sender { email: r.get(0)?, name: r.get(1)?, signature: r.get(2)? }))?;
        let mut all: Vec<Sender> = rows.collect::<rusqlite::Result<_>>()?;
        if all.is_empty() {
            let email = db.query_row("SELECT email FROM accounts WHERE id=?", [account], |r| r.get(0))?;
            all.push(Sender { email, ..Sender::default() });
        }
        Ok(all)
    }

    /// People matching what was typed, those you write to first.
    pub fn people(&self, typed: &str) -> Result<Vec<String>> {
        let db = self.read();
        let pattern = format!("%{}%", typed.replace(['%', '_'], ""));
        let mut query = db.prepare_cached(
            "SELECT addr, name FROM people WHERE addr LIKE ?1 OR name LIKE ?1 ORDER BY written DESC, received DESC, addr LIMIT 8")?;
        let rows = query.query_map([pattern], |r| {
            let (addr, name): (String, String) = (r.get(0)?, r.get(1)?);
            Ok(format_address(&name, &addr))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self.read().query_row("SELECT value FROM settings WHERE key=?", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.write(|tx| Ok(tx.execute("INSERT OR REPLACE INTO settings VALUES(?,?)", [key, value]).map(|_| ())?))
    }

    pub fn label_named(&self, account: i64, name: &str) -> Result<Option<String>> {
        label_id(&self.read(), account, name)
    }

    pub fn add_label(&self, account: i64, label: &Label) -> Result<()> {
        self.write(|tx| {
            tx.execute("INSERT OR REPLACE INTO labels(account_id, id, name, kind) VALUES(?,?,?,'user')", params![account, label.id, label.name])?;
            crate::marks::use_made(tx, account)
        })
    }

    pub fn gmail_id(&self, message: i64) -> Result<Option<String>> {
        Ok(self.read().query_row("SELECT gmail_id FROM messages WHERE id=?", [message], |r| r.get(0)).optional()?)
    }

    /// `None` for mail downloaded before Kite kept these.
    pub fn headers(&self, message: i64) -> Result<Option<Headers>> {
        Ok(self
            .read()
            .query_row("SELECT reply_to, message_id, refs, unsubscribe, one_click FROM messages WHERE id=? AND message_id IS NOT NULL", [message], |r| {
                Ok(Headers { reply_to: r.get(0)?, message_id: r.get(1)?, references: r.get(2)?, unsubscribe: r.get(3)?, one_click: r.get(4)? })
            })
            .optional()?)
    }

    /// Puts a message back to how the previous version stored it, for tests.
    #[doc(hidden)]
    pub fn write_headers_unknown(&self, message: i64) {
        let _ = self.write(|tx| Ok(tx.execute("UPDATE messages SET message_id=NULL WHERE id=?", [message])?));
    }

    pub fn set_headers(&self, message: i64, h: &Headers) -> Result<()> {
        self.write(|tx| {
            tx.execute("UPDATE messages SET reply_to=?, message_id=?, refs=?, unsubscribe=?, one_click=? WHERE id=?",
                params![h.reply_to, h.message_id, h.references, h.unsubscribe, h.one_click, message])?;
            Ok(())
        })
    }

    /// The conversation a message is in.
    pub fn thread_of(&self, message: i64) -> Result<Option<i64>> {
        Ok(self.read().query_row("SELECT t.id FROM messages m JOIN threads t ON t.account_id=m.account_id AND t.gmail_id=m.thread_id WHERE m.id=?", [message], |r| r.get(0)).optional()?)
    }

    pub fn thread(&self, id: i64) -> Result<Option<Thread>> {
        let db = self.read();
        let Some((account_id, gmail_id)) = db
            .query_row("SELECT account_id, gmail_id FROM threads WHERE id=?", [id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
            .optional()?
        else {
            return Ok(None);
        };
        let mut messages: Vec<StoredMail> = db
            .prepare_cached(
                "SELECT m.id, m.gmail_id, m.date, m.from_name, m.from_addr, m.recipients, m.subject, m.snippet, b.html, b.text, m.verified
                 FROM messages m JOIN bodies b ON b.message_id=m.id WHERE m.account_id=? AND m.thread_id=? ORDER BY m.id")?
            .query_map(params![account_id, gmail_id], |r| {
                Ok(StoredMail {
                    id: r.get(0)?,
                    unread: false,
                    file_ids: vec![],
                    mail: Mail {
                        gmail_id: r.get(1)?,
                        thread_id: gmail_id.clone(),
                        date: r.get(2)?,
                        from_name: r.get(3)?,
                        from_addr: r.get(4)?,
                        to: r.get(5)?,
                        subject: r.get(6)?,
                        snippet: r.get(7)?,
                        html: r.get(8)?,
                        text: r.get(9)?,
                        verified: r.get(10)?,
                        ..Mail::default()
                    },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for m in &mut messages {
            m.mail.labels = labels_of(&db, m.id)?.into_iter().collect();
            m.unread = m.mail.labels.iter().any(|l| l == "UNREAD");
            let mut query = db.prepare_cached("SELECT id, attachment_id, name, mime, size, content_id, inline, hash FROM files WHERE message_id=? ORDER BY id")?;
            for file in query.query_map([m.id], |r| Ok((r.get(0)?, file_at(r, 1)?)))? {
                let (id, file) = file?;
                m.file_ids.push(id);
                m.mail.files.push(file);
            }
        }
        // Binned and spam replies stay out of sight unless there is nothing else.
        if messages.iter().any(|m| !hidden(&m.mail.labels)) {
            messages.retain(|m| !hidden(&m.mail.labels));
        }
        let copies: Vec<String> = db
            .prepare_cached("SELECT copy FROM scheduled_copies")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if messages.iter().any(|m| !copies.contains(&m.mail.gmail_id)) {
            messages.retain(|m| !copies.contains(&m.mail.gmail_id));
        }
        Ok(Some(Thread { account_id, gmail_id, messages }))
    }

    pub fn thread_rows(&self, account: i64, gmail_ids: &[String]) -> Result<Vec<ThreadRow>> {
        let db = self.read();
        let mut query = db.prepare_cached(&format!("SELECT {ROW} FROM threads t WHERE t.account_id=? AND t.gmail_id=?"))?;
        let mut rows = vec![];
        for id in gmail_ids {
            rows.extend(query.query_row(params![account, id], thread_row).optional()?);
        }
        Ok(rows)
    }

    pub fn set_file_inline(&self, id: i64, inline: bool) -> Result<()> {
        self.write(|tx| {
            tx.execute("UPDATE files SET inline=? WHERE id=?", params![inline, id])?;
            let message = tx.query_row("SELECT message_id FROM files WHERE id=?", [id], |r| r.get(0)).optional()?;
            count_files(tx, &message.into_iter().collect::<Vec<i64>>())
        })
    }

    /// Lists the attachments of up to `limit` older emails, newest first. Returns how many there were to do.
    pub fn count_files(&self, limit: usize) -> Result<usize> {
        let messages: Vec<i64> = {
            let db = self.read();
            let mut query = db.prepare_cached("SELECT id FROM messages WHERE shown IS NULL ORDER BY id DESC LIMIT ?")?;
            let rows = query.query_map([limit as i64], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if !messages.is_empty() {
            self.write(|tx| count_files(tx, &messages))?;
        }
        Ok(messages.len())
    }

    pub fn set_file_hash(&self, id: i64, hash: &str) -> Result<()> {
        self.write(|tx| Ok(tx.execute("UPDATE files SET hash=? WHERE id=?", params![hash, id]).map(drop)?))
    }

    /// How many conversations a place lists, without its filter.
    pub fn place_size(&self, account: Option<i64>, label: &str) -> Result<i64> {
        if matches!(label, "REMINDERS" | "DONE" | "MUTED" | "DRAFT") {
            return Ok(self.place(account, label, None, None, 100_000)?.len() as i64);
        }
        Ok(self.count().prepare_cached("SELECT count(*) FROM thread_labels WHERE label=?1 AND (?2 IS NULL OR account_id=?2)")?
            .query_row(params![label, account], |r| r.get(0))?)
    }

    pub fn file(&self, id: i64) -> Result<Option<StoredFile>> {
        Ok(self
            .read()
            .query_row(
                "SELECT m.account_id, m.gmail_id, f.attachment_id, f.name, f.mime, f.size, f.content_id, f.inline, f.hash
                 FROM files f JOIN messages m ON m.id=f.message_id WHERE f.id=?",
                [id],
                |r| Ok(StoredFile { account_id: r.get(0)?, message_gmail_id: r.get(1)?, file: file_at(r, 2)? }),
            )
            .optional()?)
    }

    /// Newest matching threads. `None` means the query uses an operator only Gmail understands.
    pub fn search(&self, account: Option<i64>, query: &str, limit: usize) -> Result<Option<Vec<ThreadRow>>> {
        let Some(query) = Query::parse(query).filter(|q| q.named.is_empty()) else { return Ok(None) };
        let mut filters = String::new();
        for label in &query.labels {
            // Labels come from a fixed list in `Query::parse`, never from typed text.
            filters += &format!(" AND EXISTS(SELECT 1 FROM message_labels WHERE message_id=m.id AND label='{label}')");
        }
        if query.has_file {
            filters += " AND EXISTS(SELECT 1 FROM files WHERE message_id=m.id AND content_id IS NULL)";
        }
        // CROSS JOIN keeps this order, so rows arrive newest first and reading can stop early.
        let from = if query.words.is_empty() {
            "messages m CROSS JOIN threads t WHERE ?1=''"
        } else {
            "search CROSS JOIN messages m ON m.id=search.rowid CROSS JOIN threads t WHERE search MATCH ?1"
        };
        let order = if query.words.is_empty() { "m.id" } else { "search.rowid" };
        let sql = format!(
            "SELECT {ROW} FROM {from} AND t.account_id=m.account_id AND t.gmail_id=m.thread_id
             AND (?2 IS NULL OR m.account_id=?2){filters}
             AND NOT EXISTS(SELECT 1 FROM message_labels WHERE message_id=m.id AND label IN ('TRASH','SPAM'))
             ORDER BY {order} DESC");
        let db = self.read();
        let mut statement = db.prepare_cached(&sql)?;
        let (mut seen, mut found) = (HashSet::new(), vec![]);
        for row in statement.query_map(params![query.words, account], thread_row)? {
            let row = row?;
            if seen.insert(row.id) {
                found.push(row);
                if found.len() == limit {
                    break;
                }
            }
        }
        Ok(Some(found))
    }

    pub fn allow_images(&self, sender: &str) -> Result<()> {
        self.write(|tx| Ok(tx.execute("INSERT OR IGNORE INTO image_senders VALUES(?)", [sender]).map(|_| ())?))
    }

    pub fn images_allowed(&self, sender: &str) -> Result<bool> {
        Ok(self.read().prepare_cached("SELECT 1 FROM image_senders WHERE addr=?")?.exists([sender])?)
    }
}

/// What `thread_row` reads.
pub(crate) const ROW: &str = "t.id, t.account_id, t.senders, t.subject, t.snippet, t.date, t.unread, t.count,
    EXISTS(SELECT 1 FROM thread_labels s WHERE s.thread_id=t.id AND s.label='STARRED'),
    (SELECT max(n.id) FROM messages n WHERE n.account_id=t.account_id AND n.thread_id=t.gmail_id),
    (SELECT max(r.fired) FROM timers r WHERE r.account_id=t.account_id AND r.thread_id=t.gmail_id),
    (SELECT min(r.due) FROM timers r WHERE r.account_id=t.account_id AND r.thread_id=t.gmail_id AND r.fired IS NULL
       AND (r.kind='reminder' OR EXISTS(SELECT 1 FROM thread_labels s JOIN labels n ON n.account_id=t.account_id AND n.id=s.label
         WHERE s.thread_id=t.id AND n.name='Kite/Snoozed'))) AS due_at,
    (SELECT n.from_name FROM messages n WHERE n.account_id=t.account_id AND n.thread_id=t.gmail_id
       AND n.from_addr NOT IN (SELECT email FROM accounts WHERE id=t.account_id UNION ALL SELECT lower(email) FROM aliases WHERE account_id=t.account_id)
       ORDER BY n.id DESC LIMIT 1),
    (SELECT n.from_name FROM messages n WHERE n.account_id=t.account_id AND n.thread_id=t.gmail_id ORDER BY n.id DESC LIMIT 1),
    t.files,
    (SELECT json_group_array(json_array(n.id, n.name, coalesce(n.tone,'lilac')) ORDER BY n.name COLLATE NOCASE) FROM thread_labels s
       JOIN labels n ON n.account_id=t.account_id AND n.id=s.label
       WHERE s.thread_id=t.id AND n.kind='user' AND n.name NOT IN ('Kite/Muted','Kite/Snoozed') AND n.name NOT LIKE 'Kite/Snoozed/%' AND n.name NOT LIKE 'Kite/Reminder/%'),
    t.shown";

pub(crate) fn thread_row(r: &rusqlite::Row) -> rusqlite::Result<ThreadRow> {
    let (other, own): (Option<String>, Option<String>) = (r.get(12)?, r.get(13)?);
    let (more, shown) = serde_json::from_str(&r.get::<_, String>(16)?).unwrap_or_default();
    let labels: Vec<(String, String, String)> = serde_json::from_str(&r.get::<_, String>(15)?).unwrap_or_default();
    Ok(ThreadRow {
        initials: people::initials(other.as_ref().or(own.as_ref()).map_or("", String::as_str)),
        tone: other.as_ref().map_or(people::MINE, |name| people::tone(name)),
        files: r.get(14)?,
        shown,
        more,
        labels: labels.into_iter().map(|(id, name, tone)| Chip { id, name, tone }).collect(),
        id: r.get(0)?,
        account_id: r.get(1)?,
        senders: r.get(2)?,
        subject: r.get(3)?,
        snippet: r.get(4)?,
        date: r.get(5)?,
        unread: r.get(6)?,
        count: r.get(7)?,
        starred: r.get(8)?,
        newest: r.get::<_, Option<i64>>(9)?.unwrap_or(0),
        returned: r.get(10)?,
        due: r.get(11)?,
    })
}

fn file_at(r: &rusqlite::Row, at: usize) -> rusqlite::Result<File> {
    Ok(File {
        attachment_id: r.get(at)?, name: r.get(at + 1)?, mime: r.get(at + 2)?, size: r.get(at + 3)?, content_id: r.get(at + 4)?,
        inline: r.get(at + 5)?, hash: r.get(at + 6)?,
    })
}

fn hidden(labels: &[String]) -> bool {
    labels.iter().any(|l| l == "TRASH" || l == "SPAM")
}

pub(crate) fn label_id(db: &Connection, account: i64, name: &str) -> Result<Option<String>> {
    let mut query = db.prepare_cached("SELECT id FROM labels WHERE account_id=? AND name=? COLLATE NOCASE")?;
    Ok(query.query_row(params![account, name], |r| r.get(0)).optional()?)
}

/// `Ann Lee <ann@x.test>`, with quotes when the name needs them.
pub fn format_address(name: &str, addr: &str) -> String {
    if name.is_empty() || name == addr {
        addr.into()
    } else if name.chars().all(|c| c.is_alphanumeric() || " -'.".contains(c)) {
        format!("{name} <{addr}>")
    } else {
        format!("\"{}\" <{addr}>", name.replace(['"', '\\'], ""))
    }
}

/// Remembers who writes to you and whom you write to.
/// Counts everyone again from the mail that is left.
pub(crate) fn recount_people(tx: &Transaction) -> Result<()> {
    tx.execute("DELETE FROM people", [])?;
    let mut query = tx.prepare(
        "SELECT from_name, from_addr, recipients, (SELECT group_concat(label) FROM message_labels l WHERE l.message_id=m.id) FROM messages m")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let labels = r.get::<_, Option<String>>(3)?.unwrap_or_default().split(',').map(String::from).collect();
        remember_people(tx, &Mail { from_name: r.get(0)?, from_addr: r.get(1)?, to: r.get(2)?, labels, ..Mail::default() })?;
    }
    Ok(())
}

fn remember_people(tx: &Transaction, mail: &Mail) -> Result<()> {
    let sent = mail.labels.iter().any(|l| l == "SENT");
    if mail.labels.iter().any(|l| l == "SPAM" || l == "DRAFT") {
        return Ok(());
    }
    let people = if sent { addresses(&mail.to) } else { vec![(mail.from_name.clone(), mail.from_addr.clone())] };
    for (name, addr) in people.iter().filter(|(_, addr)| addr.contains('@')) {
        tx.prepare_cached(
            "INSERT INTO people VALUES(?1,?2,?3,?4) ON CONFLICT DO UPDATE SET received=received+?3, written=written+?4,
             name=CASE WHEN name='' OR name=addr THEN excluded.name ELSE name END")?
            .execute(params![addr, name, !sent as i64, sent as i64])?;
    }
    Ok(())
}

pub(crate) fn find(db: &Connection, account: i64, gmail_id: &str) -> Result<Option<i64>> {
    let mut query = db.prepare_cached("SELECT id FROM messages WHERE account_id=? AND gmail_id=?")?;
    Ok(query.query_row(params![account, gmail_id], |r| r.get(0)).optional()?)
}

fn set_cursor(tx: &Transaction, account: i64, cursor: &str) -> Result<()> {
    tx.execute("UPDATE accounts SET history_id=? WHERE id=?", params![cursor, account])?;
    Ok(())
}

/// Skips messages already here, and never makes a queued one wait longer.
pub(crate) fn enqueue(tx: &Transaction, account: i64, messages: &[MessageRef], rank: i64) -> Result<()> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO queue(account_id, gmail_id, thread_id, rank) VALUES(?1,?2,?3,?4)
         ON CONFLICT DO UPDATE SET rank=min(rank, excluded.rank)")?;
    for (i, m) in messages.iter().enumerate() {
        if find(tx, account, &m.id)?.is_none() {
            let rank = if rank < 0 { rank } else { rank + i as i64 };
            insert.execute(params![account, m.id, m.thread_id, rank])?;
        }
    }
    Ok(())
}

/// Whether it is queued, but only for when you ask for it.
fn waits(tx: &Transaction, account: i64, gmail_id: &str) -> Result<bool> {
    Ok(tx.prepare_cached("SELECT 1 FROM queue WHERE account_id=? AND gmail_id=? AND rank>=?")?.exists(params![account, gmail_id, RANK_REST])?)
}

fn unqueue(tx: &Transaction, account: i64, gmail_id: &str) -> Result<()> {
    tx.prepare_cached("DELETE FROM queue WHERE account_id=? AND gmail_id=?")?.execute(params![account, gmail_id])?;
    Ok(())
}

pub(crate) fn labels_of(db: &Connection, message: i64) -> Result<HashSet<String>> {
    let mut query = db.prepare_cached("SELECT label FROM message_labels WHERE message_id=?")?;
    let rows = query.query_map([message], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn add_label(tx: &Transaction, message: i64, label: &str) -> Result<()> {
    tx.prepare_cached("INSERT OR IGNORE INTO message_labels VALUES(?,?)")?.execute(params![message, label])?;
    Ok(())
}

fn set_message_labels<'a>(tx: &Transaction, message: i64, labels: impl Iterator<Item = &'a String>) -> Result<()> {
    tx.prepare_cached("DELETE FROM message_labels WHERE message_id=?")?.execute([message])?;
    for label in labels {
        add_label(tx, message, label)?;
    }
    Ok(())
}

fn insert(tx: &Transaction, account: i64, mail: &Mail) -> Result<i64> {
    if let Some(id) = find(tx, account, &mail.gmail_id)? {
        // Gmail never changes a message's content, only its labels.
        set_message_labels(tx, id, mail.labels.iter())?;
        return Ok(id);
    }
    let mut id = mail.date.clamp(0, 9_000_000_000_000) * 1000;
    while tx.prepare_cached("SELECT 1 FROM messages WHERE id=?")?.exists([id])? {
        id += 1;
    }
    let mut ids = vec![];
    for f in &mail.files {
        tx.prepare_cached("INSERT INTO files(message_id, attachment_id, name, mime, size, content_id, inline) VALUES(?,?,?,?,?,?,?)")?
            .execute(params![id, f.attachment_id, f.name, f.mime, f.size, f.content_id, f.inline])?;
        ids.push(tx.last_insert_rowid());
    }
    let (files, links, shown) = shown(mail, &ids)?;
    tx.prepare_cached("INSERT INTO messages VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")?.execute(params![
        id, account, mail.gmail_id, mail.thread_id, mail.date, mail.from_name, mail.from_addr, mail.to, mail.subject, mail.snippet,
        mail.headers.reply_to, mail.headers.message_id, mail.headers.references, mail.headers.unsubscribe, mail.headers.one_click,
        files, links, shown, mail.verified
    ])?;
    tx.prepare_cached("INSERT INTO bodies VALUES(?,?,?)")?.execute(params![id, mail.html, mail.text])?;
    tx.prepare_cached("INSERT INTO search(rowid, subject, sender, recipients, body) VALUES(?,?,?,?,?)")?.execute(params![
        id, mail.subject, format!("{} {}", mail.from_name, mail.from_addr), mail.to, mail.text
    ])?;
    set_message_labels(tx, id, mail.labels.iter())?;
    remember_people(tx, mail)?;
    Ok(id)
}

fn delete(tx: &Transaction, id: i64) -> Result<()> {
    for sql in [
        "DELETE FROM messages WHERE id=?",
        "DELETE FROM bodies WHERE message_id=?",
        "DELETE FROM files WHERE message_id=?",
        "DELETE FROM message_labels WHERE message_id=?",
        "DELETE FROM search WHERE rowid=?",
    ] {
        tx.prepare_cached(sql)?.execute([id])?;
    }
    Ok(())
}

/// What a message's row keeps about its attachments: how many files, which links, and how to show them.
fn shown(mail: &Mail, ids: &[i64]) -> Result<(i64, String, String)> {
    let chips = attachments::chips(mail, ids);
    let links: Vec<&str> = chips.iter().filter(|c| c.id.is_none()).map(|c| c.key.as_str()).collect();
    Ok(((chips.len() - links.len()) as i64, links.join(" "), serde_json::to_string(&chips).unwrap_or_default()))
}

/// Works out again which attachments these messages have.
fn count_files(tx: &Transaction, messages: &[i64]) -> Result<()> {
    let mut touched: HashMap<i64, HashSet<String>> = HashMap::new();
    for id in messages {
        let found = tx
            .prepare_cached("SELECT m.account_id, m.thread_id, b.html, b.text, coalesce(m.files,0) FROM messages m JOIN bodies b ON b.message_id=m.id WHERE m.id=?")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, Mail { html: r.get(2)?, text: r.get(3)?, ..Mail::default() }, r.get::<_, i64>(4)?)))
            .optional()?;
        let Some((account, thread, mut mail, before)) = found else {
            // Or it would be tried forever.
            tx.prepare_cached("UPDATE messages SET files=0, shown='[]' WHERE id=?")?.execute([id])?;
            continue;
        };
        let mut query = tx.prepare_cached("SELECT id, attachment_id, name, mime, size, content_id, inline, hash FROM files WHERE message_id=? ORDER BY id")?;
        let ids: Vec<i64>;
        (ids, mail.files) = query.query_map([id], |r| Ok((r.get::<_, i64>(0)?, file_at(r, 1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().unzip();
        let (files, links, shown) = shown(&mail, &ids)?;
        tx.prepare_cached("UPDATE messages SET files=?, links=?, shown=? WHERE id=?")?.execute(params![files, links, shown, id])?;
        // Most mail has nothing attached, so its row is right already.
        if files != before || files > 0 || !links.is_empty() {
            touched.entry(account).or_default().insert(thread);
        }
    }
    for (account, threads) in touched {
        refresh_threads(tx, account, threads)?;
    }
    Ok(())
}

/// Recomputes what the lists show for these threads.
pub(crate) fn refresh_threads(tx: &Transaction, account: i64, threads: HashSet<String>) -> Result<()> {
    let me: String = tx.prepare_cached("SELECT email FROM accounts WHERE id=?")?.query_row([account], |r| r.get(0))?;
    let rules = crate::splits::rules(tx)?;
    let marks = crate::marks::all(tx, account)?;
    for thread in threads {
        refresh_thread(tx, account, &me, &rules, &marks, &thread)?;
    }
    Ok(())
}

fn refresh_thread(tx: &Transaction, account: i64, me: &str, rules: &[crate::splits::Rule], marks: &HashMap<String, crate::marks::Mark>, gmail_id: &str) -> Result<()> {
    struct Part {
        id: i64,
        date: i64,
        name: String,
        subject: String,
        snippet: String,
        labels: HashSet<String>,
        hidden: bool,
        files: i64,
        links: String,
        shown: String,
    }
    let existing: Option<i64> = tx
        .prepare_cached("SELECT id FROM threads WHERE account_id=? AND gmail_id=?")?
        .query_row(params![account, gmail_id], |r| r.get(0))
        .optional()?;
    if let Some(id) = existing {
        tx.prepare_cached("DELETE FROM thread_labels WHERE thread_id=?")?.execute([id])?;
    }
    let mut parts: Vec<Part> = vec![];
    let mut query = tx.prepare_cached(
        "SELECT id, date, from_name, from_addr, subject, snippet, coalesce(files,0), coalesce(links,''), coalesce(shown,'[]') FROM messages WHERE account_id=? AND thread_id=? ORDER BY id")?;
    let mut rows = query.query(params![account, gmail_id])?;
    while let Some(r) = rows.next()? {
        let id = r.get(0)?;
        let labels = labels_of(tx, id)?;
        let from: String = r.get(3)?;
        parts.push(Part {
            id,
            date: r.get(1)?,
            name: if from == me { "me".into() } else { r.get(2)? },
            subject: r.get(4)?,
            snippet: r.get(5)?,
            hidden: labels.contains("TRASH") || labels.contains("SPAM"),
            labels,
            files: r.get(6)?,
            links: r.get(7)?,
            shown: r.get(8)?,
        });
    }
    let mut labels: HashSet<String> = parts
        .iter()
        .flat_map(|p| p.labels.iter().cloned().chain((!p.hidden).then(|| ALL_MAIL.to_string())))
        .collect();
    if parts.iter().any(|p| !p.hidden) {
        parts.retain(|p| !p.hidden);
    }
    if labels.contains("INBOX") {
        let messages: Vec<_> = parts.iter().map(|p| (p.id, &p.labels)).collect();
        labels.extend(crate::splits::label_for(tx, account, rules, &messages)?);
    }
    let links: HashSet<&str> = parts.iter().flat_map(|p| p.links.split_whitespace()).collect();
    let files = parts.iter().map(|p| p.files).sum::<i64>() + links.len() as i64;
    let chips = parts.iter().flat_map(|p| serde_json::from_str::<Vec<attachments::Chip>>(&p.shown).unwrap_or_default()).collect::<Vec<_>>();
    let shown = serde_json::to_string(&attachments::newest(chips.into_iter())).unwrap_or_default();
    // An answer you haven't sent doesn't make a conversation newer.
    if parts.iter().any(|p| !p.labels.contains("DRAFT")) {
        parts.retain(|p| !p.labels.contains("DRAFT"));
    }
    let Some(last) = parts.last() else {
        if let Some(id) = existing {
            tx.prepare_cached("DELETE FROM threads WHERE id=?")?.execute([id])?;
        }
        return Ok(());
    };
    let unread = parts.iter().any(|p| p.labels.contains("UNREAD"));
    let id: i64 = tx
        .prepare_cached(
            "INSERT INTO threads(account_id, gmail_id, senders, subject, snippet, date, unread, count, files, shown) VALUES(?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT DO UPDATE SET senders=excluded.senders, subject=excluded.subject, snippet=excluded.snippet,
               date=excluded.date, unread=excluded.unread, count=excluded.count, files=excluded.files, shown=excluded.shown RETURNING id")?
        .query_row(
            params![account, gmail_id, senders(parts.iter().map(|p| p.name.as_str())), parts[0].subject, last.snippet,
                last.date, unread, parts.len() as i64, files, shown],
            |r| r.get(0),
        )?;
    // What came back goes on top, until you deal with it.
    let timers = params![account, gmail_id];
    if !labels.contains("INBOX") {
        tx.prepare_cached("DELETE FROM timers WHERE account_id=? AND thread_id=? AND fired IS NOT NULL")?.execute(timers)?;
    }
    crate::marks::follow(tx, account, gmail_id, &labels, marks)?;
    let returned: Option<i64> =
        tx.prepare_cached("SELECT max(fired) FROM timers WHERE account_id=? AND thread_id=?")?.query_row(timers, |r| r.get(0))?;
    for label in labels {
        let in_inbox = label == "INBOX" || label.starts_with("SPLIT:");
        let date = if in_inbox { last.date.max(returned.unwrap_or(0)) } else { last.date };
        tx.prepare_cached("INSERT INTO thread_labels VALUES(?,?,?,?)")?.execute(params![id, label, account, date])?;
    }
    Ok(())
}

/// Full name for one sender; first names, oldest first, for several.
fn senders<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut unique: Vec<&str> = vec![];
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    match unique[..] {
        [one] => one.into(),
        _ => unique.iter().map(|n| n.split_whitespace().next().unwrap_or(n)).collect::<Vec<_>>().join(", "),
    }
}

/// The part of Gmail's search language that works offline.
/// Gmail's name for the category it shows as Primary.
pub(crate) const PRIMARY: &str = "CATEGORY_PERSONAL";

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Query {
    /// In FTS5's own syntax, with every typed word quoted.
    pub words: String,
    pub labels: Vec<&'static str>,
    /// Your own labels, by name.
    pub named: Vec<String>,
    pub has_file: bool,
}

impl Query {
    pub fn parse(typed: &str) -> Option<Self> {
        let mut query = Query::default();
        let mut words = vec![];
        for token in tokens(typed) {
            let lower = token.to_lowercase();
            let (operator, value) = lower.split_once(':').unwrap_or(("", &lower));
            let column = match (operator, value) {
                ("", _) => "",
                ("from", _) => "sender : ",
                ("to" | "cc", _) => "recipients : ",
                ("subject", _) => "subject : ",
                ("is", "unread") | ("is", "starred") | ("is", "important") | ("in", "inbox") | ("in", "sent") => {
                    query.labels.push(match value {
                        "unread" => "UNREAD",
                        "starred" => "STARRED",
                        "important" => "IMPORTANT",
                        "inbox" => "INBOX",
                        _ => "SENT",
                    });
                    continue;
                }
                ("category", "primary" | "personal" | "promotions" | "social" | "updates" | "forums") => {
                    query.labels.push(match value {
                        "promotions" => "CATEGORY_PROMOTIONS",
                        "social" => "CATEGORY_SOCIAL",
                        "updates" => "CATEGORY_UPDATES",
                        "forums" => "CATEGORY_FORUMS",
                        _ => PRIMARY,
                    });
                    continue;
                }
                ("label", name) if !name.is_empty() => {
                    query.named.push(name.into());
                    continue;
                }
                ("has", "attachment") => {
                    query.has_file = true;
                    continue;
                }
                ("is" | "in" | "has" | "before" | "after" | "older" | "newer" | "older_than" | "newer_than" | "label"
                    | "category" | "filename" | "larger" | "smaller" | "size" | "bcc" | "list" | "deliveredto" | "rfc822msgid", _) => {
                    return None
                }
                // Something like "10:30" or "re:plan" is just text.
                _ => {
                    words.push(quoted(&lower));
                    continue;
                }
            };
            if value.starts_with('-') || value == "or" || value.starts_with(['{', '(']) {
                return None;
            }
            if value.chars().any(char::is_alphanumeric) {
                words.push(format!("{column}{}", quoted(value)));
            }
        }
        query.words = words.join(" AND ");
        Some(query)
    }
}

/// Matches words starting with the text, so results appear while typing.
fn quoted(text: &str) -> String {
    format!("\"{}\"*", text.replace('"', ""))
}

/// Splits on spaces, except inside double quotes.
fn tokens(typed: &str) -> Vec<String> {
    let (mut all, mut current, mut in_quotes) = (vec![], String::new(), false);
    for c in typed.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => all.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    all.push(current);
    all.retain(|t| !t.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_older_version_upgrades_and_is_backed_up_first() {
        for version in 1..UPGRADES.len() {
            let dir = tempfile::tempdir().unwrap();
            let path = crate::backup::database(dir.path());
            let db = Connection::open(&path).unwrap();
            db.execute_batch(&UPGRADES[..version].concat()).unwrap();
            db.execute("INSERT INTO accounts(email, history_id) VALUES('me@x.test', '7')", []).unwrap();
            if version >= 2 {
                db.execute("INSERT INTO drafts(account_id, state, content, updated) VALUES(1, 'editing', '{}', 0)", []).unwrap();
            }
            drop(db);
            let store = Store::open(&path).unwrap();
            assert_eq!(store.cursor(1).unwrap().as_deref(), Some("7"));
            assert_eq!(store.drafts(None).unwrap().len(), (version >= 2) as usize);
            assert!(store.activity(5).unwrap().is_empty());
            let (saved, made) = crate::backup::list(dir.path()).remove(0);
            assert!(saved.ends_with(format!("before-version-{}.sqlite3", UPGRADES.len())));
            let fresh = tempfile::tempdir().unwrap();
            let restored = Store::open(&crate::backup::database(fresh.path())).unwrap();
            restored.restore(&saved, made).unwrap();
            assert_eq!(restored.drafts(None).unwrap().len(), (version >= 2) as usize);
            assert_eq!(restored.cursor(1).unwrap(), None, "mail starts afresh");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = crate::backup::database(dir.path());
        drop(Store::open(&path).unwrap());
        Connection::open(&path).unwrap().pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(Store::open(&path), Err(Error::Unusable(_))), "never guess at a newer version");
    }

    #[test]
    fn lists_do_not_wait_for_counting() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&crate::backup::database(dir.path())).unwrap();
        let _counting = store.count();
        assert!(store.reader.try_lock().is_ok());
        assert!(store.place(None, "SPLIT:0", None, None, 200).unwrap().is_empty());
    }

    #[test]
    fn important_becomes_primary_unless_you_chose_your_own_parts() {
        let after = |changes: &str| {
            let dir = tempfile::tempdir().unwrap();
            let path = crate::backup::database(dir.path());
            Connection::open(&path).unwrap().execute_batch(&(UPGRADES[..14].concat() + changes)).unwrap();
            Store::open(&path).unwrap().splits(None).unwrap().into_iter().map(|s| s.name).collect::<Vec<_>>()
        };
        assert_eq!(after(""), ["Primary", "Other"]);
        assert_eq!(after("INSERT INTO splits(name, query, position) VALUES('Boss', 'from:boss', 2);"), ["Important", "Boss", "Other"]);
        assert_eq!(after("UPDATE splits SET name='Boss', query='from:boss';"), ["Boss", "Other"]);
        assert!(after("DELETE FROM splits;").is_empty());
    }

    #[test]
    fn search_text_is_never_treated_as_syntax() {
        let words = |q| Query::parse(q).map(|q| q.words);
        assert_eq!(words("from:Ann \"two words\"").unwrap(), "sender : \"ann\"* AND \"two words\"*");
        assert_eq!(words("NEAR( * ^x").unwrap(), "\"near(\"* AND \"^x\"*");
        assert_eq!(words("before:2020"), None);
        assert_eq!(words("-spam"), None);
        assert_eq!(Query::parse("is:unread").unwrap().labels, ["UNREAD"]);
        assert_eq!(Query::parse("category:Promotions").unwrap().labels, ["CATEGORY_PROMOTIONS"]);
        assert_eq!(Query::parse("category:purchases"), None, "only Gmail knows those");
    }
}
