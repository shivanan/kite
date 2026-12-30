//! Shows which codes and links Kite finds in the mail on this Mac, to see where `codes.rs` can do better.
//! Reads Kite's mail without changing it, and sends nothing. Codes and secret addresses are left out of what it prints.
//!
//!   cargo run --release -p kite-core --example codes_check            the last 90 days
//!   cargo run --release -p kite-core --example codes_check -- 365     more of them

use kite_core::codes::{find, What};
use kite_core::mail::Mail;
use rusqlite::{Connection, OpenFlags};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let days: i64 = std::env::args().nth(1).map_or(Ok(90), |d| d.parse())?;
    let path = kite_core::logins::data_dir()?.join("kite.sqlite3");
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let since = (kite_core::logins::now() as i64 - days * 86_400) * 1000;
    let mut query = db.prepare("SELECT m.date, m.from_addr, m.subject, b.html, b.text FROM messages m JOIN bodies b ON b.message_id=m.id
        WHERE m.date>? AND NOT EXISTS(SELECT 1 FROM message_labels l WHERE l.message_id=m.id AND l.label='SENT') ORDER BY m.id DESC")?;
    let mails = query.query_map([since], |r| Ok(Mail { date: r.get(0)?, from_addr: r.get(1)?, subject: r.get(2)?, html: r.get(3)?, text: r.get(4)?, ..Mail::default() }))?;
    let (mut all, mut codes, mut links, mut missed) = (0, 0, 0, vec![]);
    for mail in mails {
        let mail = mail?;
        all += 1;
        let hide = |s: &str| s.chars().map(|c| if c.is_ascii_digit() { '•' } else { c }).collect::<String>();
        let line = format!("{:<34} {}", mail.from_addr, hide(&mail.subject));
        match find(&mail).map(|f| (f.what, f.name)) {
            Some((What::Code { value, .. }, _)) => {
                codes += 1;
                println!("code, {} long    {line}", value.len());
            }
            Some((What::Link { site, own, .. }, name)) => {
                links += 1;
                println!("{name} to {site}{}    {line}", if own { "" } else { " (not the sender's)" });
            }
            None => {
                let subject = mail.subject.to_lowercase();
                if ["code", "verif", "otp", "passcode", "sign in", "log in", "login", "confirm your"].iter().any(|w| subject.contains(w)) {
                    missed.push(line);
                }
            }
        }
    }
    println!("\nNothing found, though the subject sounds like it:");
    missed.iter().for_each(|m| println!("  {m}"));
    println!("\n{all} emails: {codes} codes, {links} links, {} to look at", missed.len());
    Ok(())
}
