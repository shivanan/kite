//! Emails you write: drafts, replies, forwards, and turning them into something Gmail can send.
//!
//! ```text
//!  editing --send------> queued (undo window) ---------------+--> sending --> sent (row removed)
//!     ^  \--schedule--> scheduled (also in Gmail's drafts) --+       |
//!     +----undo or edit-----+                                        +--> failed: it wasn't sent
//!     +--------------------------------------------------------------+--> unconfirmed: it may have been, so ask
//! ```

use crate::email_html::{clean_outgoing, is_embedded};
use crate::dates::when;
use crate::mail::{addresses, html_to_lines, Headers};
use crate::send::{PendingSend, SEND_ID_HEADER};
use crate::store::{format_address, Sender, Store, StoredMail};
use crate::{Error, Result};
use mail_builder::headers::{content_type::ContentType, message_id::MessageId, raw::Raw};
use mail_builder::mime::MimePart;
use mail_builder::MessageBuilder;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Gmail refuses emails above 25 MB. Attachments grow by a third when encoded.
pub const MAX_FILES: i64 = 18_000_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Content {
    pub from: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    /// What you typed.
    pub html: String,
    /// The signature, and the email being answered or forwarded. Added below what you typed.
    pub below: String,
    pub files: Vec<Attached>,
    /// Gmail's conversation and the local message being answered.
    pub thread: Option<String>,
    pub answers: Option<i64>,
    /// The local message this began from. Unlike `answers`, forwards have it too.
    pub about: Option<i64>,
    /// Bring the conversation back at this time if nobody has answered.
    pub remind: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub content_id: Option<String>,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "from")]
pub enum Source {
    /// A copy in Kite's own folder, removed once the email is sent or discarded.
    Copy { path: String },
    /// Still in Gmail, on the email being answered.
    Gmail { message: String, attachment: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Editing,
    Queued,
    /// Waiting for the time you chose.
    Scheduled,
    Sending,
    Failed,
    Unconfirmed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Editing => "editing",
            State::Queued => "queued",
            State::Scheduled => "scheduled",
            State::Sending => "sending",
            State::Failed => "failed",
            State::Unconfirmed => "unconfirmed",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "queued" => State::Queued,
            "scheduled" => State::Scheduled,
            "sending" => State::Sending,
            "failed" => State::Failed,
            "unconfirmed" => State::Unconfirmed,
            _ => State::Editing,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDraft {
    pub id: i64,
    pub account_id: i64,
    pub state: State,
    pub content: Content,
    /// Why it needs attention.
    pub note: String,
    pub send_at: Option<i64>,
    pub updated: i64,
    #[serde(skip)]
    pub send_id: Option<String>,
    #[serde(skip)]
    pub pending: Option<PendingSend>,
}

/// How the content IDs of pictures you put in the text end. The rest is the name of their copy.
pub const PICTURE: &str = "@kite.invalid";

pub fn picture_id(copy: &str) -> String {
    format!("{copy}{PICTURE}")
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Reply,
    ReplyAll,
    Forward,
}

/// A blank email with your signature.
pub fn blank(sender: &Sender) -> Content {
    Content { from: sender.email.clone(), below: signature(sender), ..Content::default() }
}

const QUOTE: &str = "margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex";

/// Words you selected in an email, above the line your answer to them goes on. Empty if nothing in them can be sent.
pub fn quoted(html: &str) -> String {
    let html = clean_outgoing(html);
    if html_to_lines(&html).trim().is_empty() {
        return String::new();
    }
    format!("<blockquote style=\"{QUOTE}\">{html}</blockquote><div><br></div>")
}

fn signature(sender: &Sender) -> String {
    if sender.signature.is_empty() { String::new() } else { format!("<br><div class=\"gmail_signature\">{}</div>", sender.signature) }
}

/// Starts an answer to `original`. `senders` are your addresses in that account, default first.
pub fn answer(kind: Kind, original: &StoredMail, headers: Option<&Headers>, senders: &[Sender]) -> Content {
    let mail = &original.mail;
    let is_me = |addr: &str| senders.iter().any(|s| s.email.eq_ignore_ascii_case(addr));
    let everyone = addresses(&mail.to);
    // Answer from the address the email was sent to.
    let written_by_me = is_me(&mail.from_addr);
    let mine = everyone.iter().map(|(_, a)| a).chain(written_by_me.then_some(&mail.from_addr));
    let sender = mine.filter_map(|a| senders.iter().find(|s| s.email.eq_ignore_ascii_case(a))).next();
    let sender = sender.or(senders.first()).cloned().unwrap_or_default();

    let join = |people: &[(String, String)]| people.iter().map(|(n, a)| format_address(n, a)).collect::<Vec<_>>().join(", ");
    let reply_to = headers.map(|h| addresses(&h.reply_to)).filter(|r| !r.is_empty());
    let to = match (kind, written_by_me) {
        (Kind::Forward, _) => vec![],
        // A follow-up to your own email goes to the people it went to.
        (_, true) => everyone.clone(),
        _ => reply_to.unwrap_or_else(|| vec![(mail.from_name.clone(), mail.from_addr.clone())]),
    };
    let mut cc: Vec<(String, String)> = vec![];
    if kind == Kind::ReplyAll && !written_by_me {
        for person in everyone {
            if !is_me(&person.1) && !to.iter().chain(&cc).any(|(_, a)| *a == person.1) {
                cc.push(person);
            }
        }
    }

    let text = |s: &str| ammonia::clean_text(s);
    let body = match &mail.html {
        Some(html) => clean_outgoing(html),
        None => format!("<div style=\"white-space:pre-wrap\">{}</div>", text(&mail.text).replace("&#32;", " ").replace("&#10;", "\n")),
    };
    let from = text(&format_address(&mail.from_name, &mail.from_addr));
    let quote = if kind == Kind::Forward {
        format!("<br><div class=\"gmail_quote\">---------- Forwarded message ---------<br>From: {from}<br>Date: {}<br>Subject: {}<br>To: {}<br><br>{body}</div>",
            when(mail.date), text(&mail.subject), text(&mail.to))
    } else {
        format!("<br><div class=\"gmail_quote\">On {}, {from} wrote:<blockquote style=\"{QUOTE}\">{body}</blockquote></div>", when(mail.date))
    };
    let files = mail.files.iter()
        // Replies carry only the images their quote shows. Forwards carry everything.
        .filter(|f| kind == Kind::Forward || is_embedded(mail, f))
        .map(|f| Attached {
            name: f.name.clone(),
            mime: f.mime.clone(),
            size: f.size,
            content_id: f.content_id.clone().filter(|_| is_embedded(mail, f)),
            source: Source::Gmail { message: mail.gmail_id.clone(), attachment: f.attachment_id.clone() },
        })
        .collect();
    Content {
        from: sender.email.clone(),
        to: join(&to),
        cc: join(&cc),
        subject: subject(kind, &mail.subject),
        below: signature(&sender) + &quote,
        files,
        // Gmail starts a new conversation for forwards.
        thread: (kind != Kind::Forward).then(|| mail.thread_id.clone()),
        answers: (kind != Kind::Forward).then_some(original.id),
        about: Some(original.id),
        ..Content::default()
    }
}

fn subject(kind: Kind, original: &str) -> String {
    let prefix = if kind == Kind::Forward { "Fwd:" } else { "Re:" };
    let start = original.get(..prefix.len()).unwrap_or_default();
    if start.eq_ignore_ascii_case(prefix) { original.into() } else { format!("{prefix} {original}") }
}

/// Why this can't be sent as it is, or `None` if it can.
pub fn problem(content: &Content) -> Option<String> {
    let mut count = 0;
    for list in [&content.to, &content.cc, &content.bcc] {
        for part in list.split([',', ';']).filter(|p| !p.trim().is_empty()) {
            // A comma inside a quoted name splits oddly here; `addresses` below has the final say.
            if part.contains('"') {
                continue;
            }
            let ok = addresses(part).first().is_some_and(|(_, a)| {
                a.split_once('@').is_some_and(|(name, host)| !name.is_empty() && host.contains('.') && !host.ends_with('.'))
                    && !a.contains(char::is_whitespace)
                    && a.matches('@').count() == 1
            });
            if !ok {
                return Some(format!("\"{}\" isn't an email address.", part.trim()));
            }
        }
        count += addresses(list).len();
    }
    if count == 0 {
        return Some("Add at least one recipient.".into());
    }
    if content.files.iter().map(|f| f.size).sum::<i64>() > MAX_FILES {
        return Some("The attachments are too big. Gmail allows about 18 MB in total.".into());
    }
    None
}

/// The finished email. `files` holds the bytes for `content.files`, in the same order.
pub fn build(content: &Content, sender_name: &str, send_id: &str, original: Option<&Headers>, files: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    // Line breaks in a header could smuggle in more headers.
    let line = |s: &str| s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string();
    let people = |list: &str| addresses(&line(list)).into_iter().map(|(n, a)| (if n == a { String::new() } else { n }, a)).collect::<Vec<_>>();
    let html = format!("<div>{}</div>{}", clean_outgoing(&content.html), clean_outgoing(&content.below));
    let mut email = MessageBuilder::new()
        // Gmail replaces this with its own. Without it, the library would make one up.
        .message_id(format!("{send_id}@kite.invalid"))
        .header(SEND_ID_HEADER, Raw::new(send_id.to_string()))
        .from((line(sender_name), line(&content.from)))
        .subject(line(&content.subject));
    for (list, add) in [(&content.to, 0), (&content.cc, 1), (&content.bcc, 2)] {
        let list = people(list);
        if !list.is_empty() {
            email = match add {
                0 => email.to(list),
                1 => email.cc(list),
                _ => email.bcc(list),
            };
        }
    }
    if let Some(h) = original.filter(|h| !h.message_id.is_empty()) {
        let ids = |s: &str| s.split_whitespace().map(|id| line(id).trim_matches(['<', '>']).to_string()).filter(|id| !id.is_empty()).collect::<Vec<_>>();
        let answered = ids(&h.message_id);
        let mut chain = ids(&h.references);
        chain.extend(answered.clone());
        email = email.in_reply_to(MessageId::new_list(answered.into_iter())).references(MessageId::new_list(chain.into_iter()));
    }
    let words = MimePart::new("multipart/alternative", vec![MimePart::new("text/plain", html_to_lines(&html)), MimePart::new("text/html", html)]);
    // Pictures sit next to the text that shows them. Otherwise some mail programs list them as attachments too.
    let (mut shown, mut attached) = (vec![words], vec![]);
    for (file, bytes) in content.files.iter().zip(files) {
        let mime = if file.mime.contains('/') { line(&file.mime) } else { "application/octet-stream".into() };
        let part = MimePart::new(mime, bytes);
        match &file.content_id {
            Some(id) => {
                let place = ContentType::new("inline").attribute("filename", line(&file.name));
                shown.push(part.header("Content-Disposition", place).cid(line(id)));
            }
            None => attached.push(part.attachment(line(&file.name))),
        }
    }
    let mut body = if shown.len() > 1 { MimePart::new("multipart/related", shown) } else { shown.remove(0) };
    if !attached.is_empty() {
        attached.insert(0, body);
        body = MimePart::new("multipart/mixed", attached);
    }
    Ok(email.body(body).write_to_vec()?)
}

const DRAFT: &str = "id, account_id, state, content, note, send_at, updated, send_id, pending";

fn draft_row(r: &rusqlite::Row) -> rusqlite::Result<LocalDraft> {
    let json = |i: usize, text: &str| {
        serde_json::from_str(text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e)))
    };
    let pending: Option<String> = r.get(8)?;
    Ok(LocalDraft {
        id: r.get(0)?,
        account_id: r.get(1)?,
        state: State::from_name(&r.get::<_, String>(2)?),
        content: json(3, &r.get::<_, String>(3)?)?,
        note: r.get(4)?,
        send_at: r.get(5)?,
        updated: r.get(6)?,
        send_id: r.get(7)?,
        pending: pending.and_then(|p| serde_json::from_str(&p).ok()),
    })
}

fn pack(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| Error::BadResponse(e.to_string()))
}

impl Store {
    pub fn new_draft(&self, account: i64, content: &Content, now: i64) -> Result<i64> {
        self.write(|tx| {
            tx.execute("INSERT INTO drafts(account_id, state, content, updated) VALUES(?,'editing',?,?)", params![account, pack(content)?, now])?;
            Ok(tx.last_insert_rowid())
        })
    }

    /// Saves an edit. Returns `false` if the email is already on its way, so it can't change any more.
    pub fn save_draft(&self, id: i64, account: i64, content: &Content, now: i64) -> Result<bool> {
        self.write(|tx| {
            Ok(tx.execute("UPDATE drafts SET account_id=?, content=?, updated=? WHERE id=? AND state IN ('editing','failed','unconfirmed')",
                params![account, pack(content)?, now, id])? == 1)
        })
    }

    pub fn draft(&self, id: i64) -> Result<Option<LocalDraft>> {
        Ok(self.read().query_row(&format!("SELECT {DRAFT} FROM drafts WHERE id=?"), [id], draft_row).optional()?)
    }

    /// Everything not sent yet, newest first.
    pub fn drafts(&self, account: Option<i64>) -> Result<Vec<LocalDraft>> {
        let db = self.read();
        let mut query = db.prepare_cached(&format!("SELECT {DRAFT} FROM drafts WHERE ?1 IS NULL OR account_id=?1 ORDER BY updated DESC"))?;
        let rows = query.query_map([account], draft_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Starts the undo window.
    pub fn queue_draft(&self, id: i64, send_at: i64, requested_by: &str) -> Result<bool> {
        self.promise(id, State::Queued, send_at, requested_by)
    }

    /// Sends it at a time you chose, even if Kite restarts before then.
    pub fn schedule_draft(&self, id: i64, send_at: i64, requested_by: &str) -> Result<bool> {
        self.promise(id, State::Scheduled, send_at, requested_by)
    }

    /// A new ID each time keeps an earlier attempt from being mistaken for this one.
    fn promise(&self, id: i64, state: State, send_at: i64, requested_by: &str) -> Result<bool> {
        self.write(|tx| {
            let promised = tx.execute(
                "UPDATE drafts SET state=?, note='', pending=NULL, send_id=?, send_at=?, requested_by=?
                 WHERE id=? AND state IN ('editing','failed','unconfirmed')",
                params![state.name(), crate::send::new_send_id(), send_at, requested_by, id])? == 1;
            if promised && state == State::Scheduled {
                note_draft(tx, id, requested_by, &format!("Scheduled an email for {}", when(send_at)), None)?;
            }
            Ok(promised)
        })
    }

    /// Ends the undo window of the email you sent last. `None` means nothing was waiting.
    pub fn send_now(&self, now: i64) -> Result<Option<i64>> {
        self.write(|tx| {
            Ok(tx.query_row(
                "UPDATE drafts SET send_at=?1 WHERE id=(SELECT id FROM drafts WHERE state='queued' AND send_at>?1 ORDER BY send_at DESC, id DESC LIMIT 1) RETURNING id",
                [now], |r| r.get(0)).optional()?)
        })
    }

    /// Ends every undo window, for quitting. Returns the emails that are still to go out, scheduled ones aside.
    pub fn send_all_now(&self, now: i64) -> Result<Vec<i64>> {
        self.write(|tx| {
            tx.execute("UPDATE drafts SET send_at=?1 WHERE state='queued' AND send_at>?1", [now])?;
            let mut query = tx.prepare("SELECT id FROM drafts WHERE state IN ('queued','sending')")?;
            let ids = query.query_map([], |r| r.get(0))?;
            Ok(ids.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Undoes a send, or takes back a scheduled one. `false` means it was too late.
    pub fn unqueue_draft(&self, id: i64) -> Result<bool> {
        self.write(|tx| {
            // The copy waiting in Gmail's drafts has to go.
            tx.execute("INSERT OR REPLACE INTO leftovers SELECT account_id, json_extract(pending,'$.draft_id'), json_extract(pending,'$.draft_message_id')
                FROM drafts WHERE id=? AND state='scheduled' AND pending IS NOT NULL", [id])?;
            if tx.prepare("SELECT 1 FROM drafts WHERE id=? AND state='scheduled'")?.exists([id])? {
                note_draft(tx, id, "user", "Took back a scheduled email", None)?;
            }
            Ok(tx.execute("UPDATE drafts SET state='editing', send_at=NULL, pending=NULL WHERE id=? AND state IN ('queued','scheduled')", [id])? == 1)
        })
    }

    /// The next scheduled email that isn't in Gmail's drafts yet.
    pub(crate) fn next_to_upload(&self, account: i64) -> Result<Option<LocalDraft>> {
        let db = self.read();
        let mut query = db.prepare_cached(&format!("SELECT {DRAFT} FROM drafts WHERE account_id=? AND state='scheduled' AND pending IS NULL ORDER BY send_at LIMIT 1"))?;
        Ok(query.query_row([account], draft_row).optional()?)
    }

    /// Emails that will be sent later, for the warning when quitting.
    pub fn scheduled(&self) -> Result<i64> {
        Ok(self.read().query_row("SELECT count(*) FROM drafts WHERE state='scheduled'", [], |r| r.get(0))?)
    }

    pub(crate) fn leftovers(&self, account: i64) -> Result<Vec<(String, String)>> {
        let db = self.read();
        let mut query = db.prepare_cached("SELECT draft_id, message_id FROM leftovers WHERE account_id=?")?;
        let rows = query.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn forget_leftover(&self, account: i64, draft_id: &str) -> Result<()> {
        self.write(|tx| Ok(tx.execute("DELETE FROM leftovers WHERE account_id=? AND draft_id=?", params![account, draft_id]).map(|_| ())?))
    }

    /// After a restart, emails still in their undo window are drafts again. Nothing sends by surprise.
    pub fn reopen_queued(&self) -> Result<usize> {
        self.write(|tx| {
            Ok(tx.execute("UPDATE drafts SET state='editing', send_at=NULL, note='Kite closed before this was sent.' WHERE state='queued'", [])?)
        })
    }

    /// Claims the next email whose undo window has passed. From here it can't be undone.
    pub(crate) fn claim_due(&self, account: i64, now: i64) -> Result<Option<LocalDraft>> {
        self.write(|tx| {
            // One left in "sending" by a crash or lost connection comes first.
            let found = tx
                .query_row(&format!("SELECT {DRAFT} FROM drafts WHERE account_id=?1 AND (state='sending' OR (state IN ('queued','scheduled') AND send_at<=?2)) ORDER BY state='sending' DESC, send_at LIMIT 1"),
                    params![account, now], draft_row)
                .optional()?;
            if let Some(draft) = &found {
                tx.execute("UPDATE drafts SET state='sending' WHERE id=?", [draft.id])?;
            }
            Ok(found)
        })
    }

    /// For sample mode: emails and changes disappear as if delivered.
    pub fn pretend_to_deliver(&self, now: i64) -> Result<usize> {
        self.write(|tx| {
            tx.execute("DELETE FROM changes", [])?;
            let due: Vec<LocalDraft> = tx
                .prepare_cached(&format!("SELECT {DRAFT} FROM drafts WHERE state IN ('queued','scheduled') AND send_at<=?"))?
                .query_map([now], draft_row)?
                .collect::<rusqlite::Result<_>>()?;
            for draft in &due {
                sent(tx, draft, draft.content.thread.as_deref(), now)?;
            }
            Ok(due.len())
        })
    }

    pub fn next_send_at(&self, account: i64) -> Result<Option<i64>> {
        Ok(self.read().query_row("SELECT min(send_at) FROM drafts WHERE account_id=? AND state IN ('queued','scheduled')", [account], |r| r.get(0))?)
    }

    /// Records the copy in Gmail's drafts. `false` means you took the email back meanwhile, so the copy will be removed.
    pub(crate) fn set_pending(&self, draft: &LocalDraft, pending: &PendingSend) -> Result<bool> {
        self.write(|tx| {
            let kept = tx.execute("UPDATE drafts SET pending=? WHERE id=? AND send_id IS ? AND state IN ('sending','scheduled')",
                params![pack(pending)?, draft.id, draft.send_id])? == 1;
            if !kept {
                tx.execute("INSERT OR REPLACE INTO leftovers VALUES(?,?,?)", params![draft.account_id, pending.draft_id, pending.draft_message_id])?;
            }
            Ok(kept)
        })
    }

    pub(crate) fn stop_draft(&self, id: i64, state: State, note: &str) -> Result<()> {
        self.write(|tx| {
            note_draft(tx, id, "kite", "Held back an email", Some(note))?;
            tx.execute("UPDATE drafts SET state=?, note=?, send_at=NULL, pending=NULL WHERE id=?", params![state.name(), note, id])?;
            Ok(())
        })
    }

    /// Discards a draft but leaves the copies of its attachments, so it can come back.
    pub fn forget_draft(&self, id: i64) -> Result<()> {
        self.write(|tx| Ok(tx.execute("DELETE FROM drafts WHERE id=?", [id]).map(|_| ())?))
    }

    /// Removes a sent draft and the copies of its attachments, and starts its reminder.
    pub(crate) fn draft_sent(&self, draft: &LocalDraft, thread: &str, now: i64) -> Result<()> {
        self.write(|tx| sent(tx, draft, Some(thread), now))?;
        for file in &draft.content.files {
            if let Source::Copy { path } = &file.source {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }
}

fn note_draft(tx: &rusqlite::Transaction, id: i64, who: &str, what: &str, problem: Option<&str>) -> Result<()> {
    let of = tx.query_row("SELECT account_id, json_extract(content, '$.thread') FROM drafts WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((account, thread)): Option<(i64, Option<String>)> = of else { return Ok(()) };
    crate::log::note(tx, Some(account), who, what, thread.as_deref(), problem)
}

fn sent(tx: &rusqlite::Transaction, draft: &LocalDraft, thread: Option<&str>, now: i64) -> Result<()> {
    let who: Option<String> = tx.query_row("SELECT requested_by FROM drafts WHERE id=?", [draft.id], |r| r.get(0)).optional()?.flatten();
    crate::log::note(tx, Some(draft.account_id), who.as_deref().unwrap_or("user"), "Sent an email", thread, None)?;
    tx.execute("DELETE FROM drafts WHERE id=?", [draft.id])?;
    if let (Some(due), Some(thread)) = (draft.content.remind, thread) {
        crate::timers::remind(tx, draft.account_id, thread, due, now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::{File, Mail};

    fn senders() -> Vec<Sender> {
        let s = |e: &str| Sender { email: e.into(), name: "Me".into(), signature: "<b>Me</b>".into() };
        vec![s("me@x.test"), s("alias@x.test")]
    }

    fn original(from: &str, to: &str) -> StoredMail {
        let mail = Mail {
            gmail_id: "m1".into(),
            thread_id: "t1".into(),
            from_name: "Ann".into(),
            from_addr: from.into(),
            to: to.into(),
            subject: "Plan".into(),
            html: Some("<p>hello<img src=\"cid:logo\"><script>x()</script></p>".into()),
            files: vec![
                File { name: "logo.png".into(), mime: "image/png".into(), content_id: Some("logo".into()), ..File::default() },
                File { name: "plan.pdf".into(), mime: "application/pdf".into(), ..File::default() },
            ],
            ..Mail::default()
        };
        StoredMail { id: 7, unread: false, mail, file_ids: vec![1, 2] }
    }

    #[test]
    fn selected_words_are_quoted_above_the_answer() {
        let html = quoted("<p onclick=\"x()\">Is <b>Friday</b> fine?</p><script>evil()</script>");
        assert!(html.starts_with("<blockquote style=") && html.ends_with("<p>Is <b>Friday</b> fine?</p></blockquote><div><br></div>"), "{html}");
        assert_eq!(quoted("<div> <br></div>"), "");
    }

    #[test]
    fn replies_go_to_the_right_people() {
        let o = original("ann@x.test", "Alias <alias@x.test>, Bo <bo@x.test>, ann@x.test");
        let reply = answer(Kind::Reply, &o, None, &senders());
        assert_eq!((reply.to.as_str(), reply.cc.as_str(), reply.from.as_str()), ("Ann <ann@x.test>", "", "alias@x.test"));
        let all = answer(Kind::ReplyAll, &o, None, &senders());
        assert_eq!((all.to.as_str(), all.cc.as_str()), ("Ann <ann@x.test>", "Bo <bo@x.test>"));
        let list = Headers { reply_to: "list@x.test".into(), ..Headers::default() };
        assert_eq!(answer(Kind::Reply, &o, Some(&list), &senders()).to, "list@x.test");
        let own = original("me@x.test", "Bo <bo@x.test>");
        assert_eq!(answer(Kind::Reply, &own, None, &senders()).to, "Bo <bo@x.test>");
    }

    #[test]
    fn forwards_carry_files_and_replies_only_embedded_images() {
        let o = original("ann@x.test", "me@x.test");
        let forward = answer(Kind::Forward, &o, None, &senders());
        assert_eq!((forward.files.len(), forward.to.as_str(), forward.thread.as_deref()), (2, "", None));
        assert_eq!((forward.subject.as_str(), forward.answers, forward.about), ("Fwd: Plan", None, Some(7)));
        let reply = answer(Kind::Reply, &o, None, &senders());
        assert_eq!(reply.files.len(), 1);
        assert_eq!(reply.thread.as_deref(), Some("t1"));
        assert!(reply.below.contains("cid:logo") && !reply.below.contains("script"));
        assert_eq!(subject(Kind::Reply, "RE: x"), "RE: x");
    }

    #[test]
    fn mistakes_are_caught_before_sending() {
        let to = |to: &str| problem(&Content { to: to.into(), ..Content::default() });
        assert!(to("").is_some() && to("bob").is_some() && to("a@x.test, bob@").is_some() && to("a b@x.test").is_some());
        assert!(to("a@x.test, Bo <b@x.test>,").is_none());
        assert!(to("\"Lee, Ann\" <ann@x.test>").is_none());
    }

    #[test]
    fn the_email_has_what_gmail_needs() {
        let content = Content {
            from: "me@x.test".into(),
            to: "\"Lee, Ann\" <ann@x.test>".into(),
            bcc: "secret@x.test".into(),
            subject: "Olá\r\nBcc: evil@x.test".into(),
            html: "Hi <b>there</b><script>x()</script>".into(),
            files: vec![Attached { name: "ação.txt".into(), mime: "text/plain".into(), size: 3, content_id: None, source: Source::Copy { path: String::new() } }],
            ..Content::default()
        };
        let h = Headers { message_id: "<b@x>".into(), references: "<a@x>".into(), ..Headers::default() };
        let raw = String::from_utf8(build(&content, "Me", "id123", Some(&h), vec![b"abc".to_vec()]).unwrap()).unwrap();
        let head = raw.split("\r\n\r\n").next().unwrap();
        for part in ["X-Kite-Send-Id: id123", "In-Reply-To: <b@x>", "<a@x>", "ann@x.test", "secret@x.test", "id123@kite.invalid"] {
            assert!(head.contains(part), "{part} missing from {head}");
        }
        assert!(!head.lines().any(|l| l.starts_with("Bcc: evil")), "{head}");
        assert!(raw.contains("text/plain") && raw.contains("text/html") && !raw.contains("x()"));
    }

    #[test]
    fn pictures_sit_beside_the_text_and_files_after_it() {
        let file = |name: &str, id: Option<String>| Attached { name: name.into(), mime: "image/png".into(), size: 3, content_id: id, source: Source::Copy { path: String::new() } };
        let content = Content {
            from: "me@x.test".into(), to: "ann@x.test".into(), html: format!("<p>See <img src=\"cid:{}\" width=\"600\"></p>", picture_id("a1")),
            files: vec![file("plan.png", None), file("Skärm.png", Some(picture_id("a1")))], ..Content::default()
        };
        let raw = String::from_utf8(build(&content, "Me", "id1", None, vec![b"abc".to_vec(), b"def".to_vec()]).unwrap()).unwrap();
        let at = |what: &str| raw.find(what).unwrap_or_else(|| panic!("no {what} in {raw}"));
        let order = ["multipart/mixed", "multipart/related", "multipart/alternative", "text/plain", "text/html", "Content-ID: <a1@kite.invalid>", "plan.png"];
        assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{raw}");
        assert!(raw.contains("inline") && raw.contains("src=\"cid:a1@kite.invalid\""), "{raw}");
        let plain = build(&Content { files: vec![], ..content.clone() }, "Me", "id1", None, vec![]).unwrap();
        assert!(!String::from_utf8(plain).unwrap().contains("multipart/related"));
        let page = crate::email_html::preview_page(&(content.html + "<img src=\"cid:logo\">"));
        assert!(page.contains("src=\"kite-image://localhost/outgoing/a1\"") && page.contains("src=\"cid:logo\""), "{page}");
    }
}
