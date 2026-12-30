//! Copies of what Gmail doesn't have: emails you're writing, timers, snippets, inbox parts and settings.
//! Mail itself is left out, because it can be downloaded again.
//!
//! ```text
//!  every hour:       database --> backups/kite-<today>.sqlite3
//!  before upgrades:  database --> backups/before-version-<n>.sqlite3
//!  damaged:          set aside, never deleted --> new database + newest backup --> mail downloads again
//! ```
//! Emails come back from a backup as plain drafts. Nothing in it sends by itself.

use crate::dates::when;
use crate::store::Store;
use crate::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TABLES: [&str; 8] = ["accounts", "drafts", "timers", "splits", "snippets", "settings", "image_senders", "event_emails"];
/// Daily copies to keep.
const DAYS: usize = 14;
/// Exists while the database needs repair.
const MARKER: &str = "damaged";

pub fn database(folder: &Path) -> PathBuf {
    folder.join("kite.sqlite3")
}

fn backups(folder: &Path) -> PathBuf {
    folder.join("backups")
}

fn milliseconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Every backup with the time it was made, newest first.
pub fn list(folder: &Path) -> Vec<(PathBuf, i64)> {
    let files = std::fs::read_dir(backups(folder)).into_iter().flatten().flatten().map(|f| f.path());
    let mut all: Vec<_> = files
        .filter(|p| p.extension().is_some_and(|e| e == "sqlite3"))
        .filter_map(|p| Some((milliseconds(p.metadata().ok()?.modified().ok()?), p)))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|(at, path)| (path, at)).collect()
}

/// Bytes free for Kite on this disk.
pub fn free_space(folder: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).map_err(|_| Error::Unusable("That folder can't be used."))?;
    // SAFETY: the path ends in a zero byte, and an all-zero `statvfs` is a valid value to fill in.
    unsafe {
        let mut disk: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut disk) != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(disk.f_bavail as u64 * disk.f_frsize as u64)
    }
}

/// Copies the small tables that exist into a new file. It gets its name only when it is complete.
pub(crate) fn copy(folder: &Path, name: &str) -> Result<PathBuf> {
    let (target, unfinished) = (backups(folder).join(name), backups(folder).join("unfinished"));
    std::fs::create_dir_all(backups(folder))?;
    remove(&unfinished)?;
    let db = Connection::open(&unfinished)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute("ATTACH ? AS kite", [database(folder).to_string_lossy()])?;
    let mut sql = String::from("BEGIN;");
    for table in TABLES {
        if db.prepare("SELECT 1 FROM kite.sqlite_schema WHERE type='table' AND name=?")?.exists([table])? {
            // Mail is downloaded afresh after a restore, so the sync position must not come along.
            let columns = if table == "accounts" { "id, email" } else { "*" };
            sql += &format!("CREATE TABLE main.{table} AS SELECT {columns} FROM kite.{table};");
        }
    }
    db.execute_batch(&(sql + "COMMIT; DETACH kite;"))?;
    db.close().map_err(|(_, e)| e)?;
    std::fs::rename(&unfinished, &target)?;
    Ok(target)
}

fn remove(file: &Path) -> Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Opens Kite's database. A damaged one is set aside and replaced; then the text says what happened.
pub fn open(folder: &Path) -> Result<(Store, Option<String>)> {
    let marker = folder.join(MARKER);
    if !marker.exists() {
        match Store::open(&database(folder)) {
            Err(Error::Damaged) => std::fs::write(&marker, "")?,
            result => return result.map(|store| (store, None)),
        }
    }
    // The marker goes last, so stopping at any point here starts the repair again.
    let new = folder.join("new.sqlite3");
    let parts = |file: &Path| ["", "-wal", "-shm"].map(|end| PathBuf::from(format!("{}{end}", file.display())));
    parts(&new).iter().try_for_each(|f| remove(f))?;
    let store = Store::open(&new)?;
    let restored = list(folder).into_iter().find(|(file, at)| store.restore(file, *at).is_ok());
    // Closing it folds everything into the one file that gets renamed.
    drop(store);
    let aside = folder.join(format!("damaged-{}", milliseconds(SystemTime::now())));
    std::fs::create_dir(&aside)?;
    for file in parts(&database(folder)).iter().filter(|f| f.exists()) {
        std::fs::rename(file, aside.join(file.file_name().unwrap_or_default()))?;
    }
    std::fs::rename(&new, database(folder))?;
    let store = Store::open(&database(folder))?;
    std::fs::remove_file(&marker)?;
    let what = match restored {
        Some((_, at)) => format!(
            "Kite's mail file was damaged, so it was replaced. Drafts, snoozes and snippets are back from {}. Scheduled emails are drafts again, so check each one. Your mail is downloading again. If you use the calendar, connect it again. Changes to events that hadn't reached Google are gone.",
            when(at)),
        None => "Kite's mail file was damaged, so it was replaced. There was no backup. Connect your accounts to download your mail again.".into(),
    };
    store.log(None, "kite", "Repaired the mail file", None)?;
    Ok((store, Some(format!("{what} The damaged file is in {}", aside.display()))))
}

impl Store {
    /// Backs up, and once a day also checks the database and removes old copies. Call it about once an hour.
    pub fn tend(&self) -> Result<()> {
        let today: String = self.read().query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))?;
        let name = format!("kite-{today}.sqlite3");
        let first = !backups(self.folder()).join(&name).exists();
        if first {
            self.check()?;
        }
        self.usable()?;
        copy(self.folder(), &name)?;
        if first {
            self.trim_log()?;
            let daily = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("kite-"));
            for (file, _) in list(self.folder()).iter().filter(|(p, _)| daily(p)).skip(DAYS) {
                remove(file)?;
            }
        }
        Ok(())
    }

    /// Reads the whole database looking for damage. On its own connection, so nothing waits for it.
    pub fn check(&self) -> Result<()> {
        let look = || -> Result<String> {
            let db = Connection::open(database(self.folder()))?;
            db.busy_timeout(Duration::from_secs(5))?;
            Ok(db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?)
        };
        match look() {
            Ok(answer) if answer == "ok" => Ok(()),
            Ok(_) | Err(Error::Damaged) => {
                self.set_damaged();
                Err(Error::Damaged)
            }
            Err(e) => Err(e),
        }
    }

    /// Stops all writing. The next start repairs it.
    pub(crate) fn set_damaged(&self) {
        self.damaged.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Err(e) = std::fs::write(self.folder().join(MARKER), "") {
            eprintln!("could not mark the database as damaged: {e}");
        }
    }

    /// Fills this new database from a backup, completely or not at all. Backups of older versions work too.
    pub fn restore(&self, file: &Path, made: i64) -> Result<()> {
        let mut db = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        // Attaching a missing file would create it.
        std::fs::metadata(file)?;
        db.execute("ATTACH ? AS saved", [file.to_string_lossy()])?;
        let result = (|| -> Result<()> {
            let tx = db.transaction()?;
            for table in TABLES {
                let shared: Option<String> = tx.query_row(
                    "SELECT group_concat(name) FROM pragma_table_info(?1, 'saved') WHERE name IN (SELECT name FROM pragma_table_info(?1, 'main'))",
                    [table], |r| r.get(0))?;
                if let Some(columns) = shared {
                    tx.execute(&format!("DELETE FROM main.{table}"), [])?;
                    tx.execute(&format!("INSERT INTO main.{table}({columns}) SELECT {columns} FROM saved.{table}"), [])?;
                }
            }
            tx.execute("UPDATE drafts SET state='editing', send_at=NULL, send_id=NULL, pending=NULL, note=?",
                [format!("From a backup made {}. It may have been sent since, so check Sent and Gmail's drafts first.", when(made))])?;
            // Their labels in Gmail may be newer, or missing. Kite looks once the mail is here.
            tx.execute("UPDATE timers SET marked=0", [])?;
            // None of the mail is here yet.
            crate::older::forget(&tx, None)?;
            Ok(tx.commit()?)
        })();
        db.execute_batch("DETACH saved")?;
        result
    }

    /// Deletes everything about an account from this computer, also from the backups. Gmail isn't touched.
    /// Stop its sync first.
    pub fn remove_account(&self, account: i64) -> Result<()> {
        let email = self.write(|tx| {
            let email: String = tx.query_row("SELECT email FROM accounts WHERE id=?", [account], |r| r.get(0))?;
            const OF: &str = "(SELECT id FROM messages WHERE account_id=?)";
            for sql in [
                format!("DELETE FROM bodies WHERE message_id IN {OF}"),
                format!("DELETE FROM files WHERE message_id IN {OF}"),
                format!("DELETE FROM message_labels WHERE message_id IN {OF}"),
                format!("DELETE FROM search WHERE rowid IN {OF}"),
                "DELETE FROM event_emails WHERE ?1 IN (account_id, mail_account)".into(),
                "DELETE FROM events WHERE calendar_id IN (SELECT id FROM calendars WHERE account_id=?)".into(),
            ] {
                tx.execute(&sql, [account])?;
            }
            for table in ["messages", "thread_labels", "threads", "queue", "labels", "changes", "drafts", "aliases", "timers", "leftovers", "log", "calendars", "event_changes"] {
                tx.execute(&format!("DELETE FROM {table} WHERE account_id=?"), [account])?;
            }
            tx.execute("DELETE FROM accounts WHERE id=?", [account])?;
            crate::older::forget(tx, Some(account))?;
            crate::store::recount_people(tx)?;
            Ok(email)
        })?;
        for (file, _) in list(self.folder()) {
            forget_in_backup(&file, &email)?;
        }
        Ok(())
    }

    /// Gives the space of deleted mail back to the disk, and overwrites what it held. Can take a while.
    pub fn compact(&self) -> Result<()> {
        let size = std::fs::metadata(database(self.folder()))?.len();
        if free_space(self.folder())? < size * 2 {
            return Err(Error::DiskFull);
        }
        let db = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        Ok(db.execute_batch("INSERT INTO search(search) VALUES('optimize'); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?)
    }
}

fn forget_in_backup(file: &Path, email: &str) -> Result<()> {
    let db = Connection::open(file)?;
    let made = file.metadata()?.modified()?;
    let id: Option<i64> = db.query_row("SELECT id FROM accounts WHERE email=?", [email], |r| r.get(0)).optional()?;
    let Some(id) = id else { return Ok(()) };
    for (table, column) in [("drafts", "account_id"), ("timers", "account_id"), ("accounts", "id")] {
        if db.prepare("SELECT 1 FROM sqlite_schema WHERE name=?")?.exists([table])? {
            db.execute(&format!("DELETE FROM {table} WHERE {column}=?"), params![id])?;
        }
    }
    db.execute_batch("VACUUM")?;
    db.close().map_err(|(_, e)| e)?;
    // Its age decides which backup is newest.
    Ok(std::fs::File::options().write(true).open(file)?.set_modified(made)?)
}
