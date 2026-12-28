//! Made-up mail, for trying Kite without an account and for speed tests.

use crate::gmail::Label;
use crate::mail::{File, Headers, Mail};
use crate::store::Store;
use crate::Result;

const NAMES: [&str; 12] = ["Ana Silva", "Ben Okafor", "Chloe Martin", "Dev Patel", "Emma Berg", "Farid Khan",
    "Grace Liu", "Hugo Costa", "Isla Reid", "Jun Tanaka", "Kara Novak", "Leo Rossi"];
const TOPICS: [&str; 12] = ["Quarterly budget", "Launch checklist", "Invoice", "Lunch on Friday", "Design review", "Server alert",
    "Travel plans", "Contract draft", "Team offsite", "Weekly report", "Hiring update", "Customer feedback"];
const WORDS: [&str; 24] = ["please", "review", "the", "attached", "numbers", "before", "meeting", "tomorrow", "thanks", "for",
    "sending", "this", "we", "should", "discuss", "timeline", "with", "everyone", "and", "agree", "next", "steps", "soon", "project"];

/// Fills an empty store with two accounts and `count` messages.
pub fn fill(store: &Store, count: usize) -> Result<()> {
    let emails = ["you@home.example", "you@work.example"];
    let label = Label { id: "Label_1".into(), name: "Receipts".into(), kind: "user".into() };
    let accounts = [store.add_account(emails[0])?, store.add_account(emails[1])?];
    for account in accounts {
        store.set_labels(account, std::slice::from_ref(&label))?;
    }
    for start in (0..count).step_by(5000) {
        let mut batches = [vec![], vec![]];
        for i in start..count.min(start + 5000) {
            batches[i / 3 % 2].push(mail(i, emails[i / 3 % 2]));
        }
        for (account, batch) in accounts.into_iter().zip(batches) {
            store.save(account, &batch)?;
            store.set_listed(account)?;
        }
    }
    Ok(())
}

/// Number 0 is the newest. Every third message starts a thread; the two before it are replies.
fn mail(i: usize, me: &str) -> Mail {
    // A fixed scramble, so every run gets the same mail.
    let pick = |salt: usize, of: usize| (i.wrapping_mul(2_654_435_761).wrapping_add(salt * 40_503) >> 7) % of;
    let thread = i / 3;
    let name = NAMES[pick(1, NAMES.len())];
    let topic = TOPICS[thread % TOPICS.len()];
    let text = (0..60).map(|w| WORDS[pick(w + 2, WORDS.len())]).collect::<Vec<_>>().join(" ") + &format!(" ref{i:06}");
    let mut labels = vec![];
    if thread < 2000 {
        labels.push("INBOX".to_string());
    }
    if thread.is_multiple_of(5) && i.is_multiple_of(3) {
        labels.push("UNREAD".into());
    }
    if thread % 3 != 2 {
        labels.push("IMPORTANT".into());
    }
    if topic == "Invoice" {
        labels.push("Label_1".into());
    }
    let mut files = if topic == "Invoice" && i.is_multiple_of(3) {
        vec![File { attachment_id: format!("a{i}"), name: format!("invoice-{thread}.pdf"), mime: "application/pdf".into(), size: 48_213, content_id: None }]
    } else {
        vec![]
    };
    let logo = if topic == TOPICS[0] {
        files.push(File { attachment_id: format!("logo{i}"), name: "logo.svg".into(), mime: "image/svg+xml".into(), size: 100, content_id: Some("logo".into()) });
        "<p><img src=\"cid:logo\" alt=\"logo\"></p>"
    } else {
        ""
    };
    let headers = Headers {
        message_id: format!("<m{i}@team.example>"),
        unsubscribe: if topic == "Weekly report" { "<https://team.example/unsubscribe>".into() } else { String::new() },
        ..Headers::default()
    };
    Mail {
        headers,
        gmail_id: format!("m{i}"),
        thread_id: format!("t{thread}"),
        date: 1_798_000_000_000 - i as i64 * 1_140_000,
        labels,
        from_name: name.into(),
        from_addr: format!("{}@team.example", name.split(' ').next().unwrap_or("x").to_lowercase()),
        to: me.into(),
        subject: format!("{topic} {thread}"),
        snippet: text.chars().take(120).collect(),
        html: Some(format!(
            "<style>.box{{border-left:3px solid #69c;padding-left:12px}}</style><p>Hi,</p><p class=box>{text}</p>\
             <p><a href=\"https://example.com/kite\">A link that opens in your browser</a></p>\
             <img src=\"https://images.example/{i}.png\" alt=\"\">{logo}")),
        text,
        files,
        automatic: false,
    }
}
