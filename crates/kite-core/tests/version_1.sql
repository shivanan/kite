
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
INSERT INTO accounts VALUES(1,'me@x.test','77',1);
INSERT INTO messages VALUES(1700000000000000,1,'m1','t1',1700000000000,'Ann','ann@x.test','me@x.test','Old mail','hello');
INSERT INTO bodies VALUES(1700000000000000,NULL,'hello there');
INSERT INTO search(rowid,subject,sender,recipients,body) VALUES(1700000000000000,'Old mail','Ann ann@x.test','me@x.test','hello there');
INSERT INTO message_labels VALUES(1700000000000000,'INBOX');
INSERT INTO threads VALUES(1,1,'t1','Ann','Old mail','hello',1700000000000,0,1);
INSERT INTO thread_labels VALUES(1,'INBOX',1,1700000000000);
INSERT INTO thread_labels VALUES(1,'ALL',1,1700000000000);
