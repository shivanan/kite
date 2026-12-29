//! Making an event from an email, and finding the email again from the event.
//! Which email it was stays on this Mac: Google and the guests are never told.

use crate::people::is_mine;
use crate::mail::addresses;
use crate::store::{Store, Thread};
use crate::Result;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::Serialize;

pub(crate) const SCHEMA: &str = "
CREATE TABLE event_emails(
  -- The event, or the series, and the account whose calendar it is on.
  account_id INTEGER NOT NULL, event TEXT NOT NULL,
  -- The conversation, by Gmail's name, so that it survives downloading everything again.
  mail_account INTEGER NOT NULL, thread TEXT NOT NULL, PRIMARY KEY(account_id, event));
PRAGMA user_version = 12;
";

/// Most people to suggest.
const MOST: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Suggested {
    pub account: i64,
    pub title: String,
    /// Everyone in the conversation but you. Nobody is invited until you choose them.
    pub people: Vec<String>,
}

/// The conversation an event was made from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Email {
    pub id: i64,
    pub subject: String,
}

/// `me` are your addresses, in lower case.
pub fn suggest(thread: &Thread, me: &[String]) -> Suggested {
    let mut title = thread.messages.first().map(|m| m.mail.subject.trim()).unwrap_or_default();
    while let Some(rest) = ["re:", "fw:", "fwd:"].iter().find_map(|p| title.get(..p.len()).filter(|t| t.eq_ignore_ascii_case(p)).map(|_| &title[p.len()..])) {
        title = rest.trim_start();
    }
    let mut people: Vec<(String, String)> = vec![];
    // Whoever wrote comes before whoever only received it.
    let writers = thread.messages.iter().filter(|m| !is_mine(&m.mail, me)).map(|m| (m.mail.from_name.clone(), m.mail.from_addr.clone()));
    let readers = thread.messages.iter().flat_map(|m| addresses(&m.mail.to));
    for (name, address) in writers.chain(readers) {
        let address = address.to_lowercase();
        let robot = address.split('@').next().is_some_and(|a| ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon"].iter().any(|r| a.contains(r)));
        if !robot && address.contains('@') && !me.contains(&address) && !people.iter().any(|(_, known)| *known == address) {
            people.push((name, address));
        }
    }
    let written = |(name, address): (String, String)| {
        let name = name.replace(['"', '<', '>'], "");
        if name.trim().is_empty() || name.eq_ignore_ascii_case(&address) { address } else { format!("\"{}\" <{address}>", name.trim()) }
    };
    Suggested { account: thread.account_id, title: title.chars().take(300).collect(), people: people.into_iter().take(MOST).map(written).collect() }
}

/// The new half of a series that was split came from the same email.
pub(crate) fn copy_email(tx: &Transaction, account: i64, from: &str, to: &str) -> Result<()> {
    tx.execute("INSERT OR REPLACE INTO event_emails SELECT account_id, ?, mail_account, thread FROM event_emails WHERE account_id=? AND event=?", params![to, account, from])?;
    Ok(())
}

impl Store {
    pub fn link_email(&self, account: i64, event: &str, thread: i64) -> Result<()> {
        self.write(|tx| Ok(tx.execute("INSERT OR REPLACE INTO event_emails SELECT ?, ?, account_id, gmail_id FROM threads WHERE id=?", params![account, event, thread]).map(|_| ())?))
    }

    /// `None` if it wasn't made from one, or that is gone.
    pub(crate) fn event_email(&self, account: i64, event: &str) -> Result<Option<Email>> {
        Ok(self.read().prepare_cached("SELECT t.id, t.subject FROM event_emails e JOIN threads t ON t.account_id=e.mail_account AND t.gmail_id=e.thread WHERE e.account_id=? AND e.event=?")?
            .query_row(params![account, event], |r| Ok(Email { id: r.get(0)?, subject: r.get::<_, Option<String>>(1)?.unwrap_or_default() })).optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::Mail;
    use crate::store::StoredMail;

    #[test]
    fn suggests_the_subject_and_everyone_but_you() {
        let email = |from: (&str, &str), to: &str| StoredMail { id: 0, unread: false, file_ids: vec![], mail: Mail { subject: "RE: Fwd: Résumé of re: it".into(), from_name: from.0.into(), from_addr: from.1.into(), to: to.into(), ..Mail::default() } };
        let thread = Thread { account_id: 7, gmail_id: "t".into(), messages: vec![
            email(("Bo \"B\" Lee", "bo@x.test"), "Me <ME@x.test>, cy@x.test"),
            email(("Tickets", "no-reply@shop.test"), "me@x.test, Bo <BO@x.test>, \"Day, Ann\" <ann@x.test>"),
        ] };
        let found = suggest(&thread, &["me@x.test".into()]);
        assert_eq!((found.account, found.title.as_str()), (7, "Résumé of re: it"));
        assert_eq!(found.people, ["\"Bo B Lee\" <bo@x.test>", "cy@x.test", "\"Day, Ann\" <ann@x.test>"]);
        assert_eq!(suggest(&Thread { account_id: 7, gmail_id: "t".into(), messages: vec![] }, &[]).title, "");
    }
}
