//! Made-up mail, for trying Kite without an account and for speed tests.

use crate::gmail::{Header, Message, Payload};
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
        vec![File { attachment_id: format!("a{i}"), name: format!("invoice-{thread}.pdf"), mime: "application/pdf".into(), size: 48_213, ..File::default() }]
    } else {
        vec![]
    };
    let logo = if topic == TOPICS[0] {
        files.push(File { attachment_id: format!("logo{i}"), name: "logo.svg".into(), mime: "image/svg+xml".into(), size: 100, content_id: Some("logo".into()), ..File::default() });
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

/// Adds three conversations to the first account: one with everything the conversation view can show, a very long one,
/// and one with an invitation, meetings and shared files.
pub fn showcase(store: &Store, now: i64) -> Result<()> {
    const HOUR: i64 = 3_600_000;
    let me = "Alex Morgan <you@home.example>";
    let picture = |id: String, content_id: &str| File { attachment_id: id, name: "image001.png".into(), mime: "image/png".into(), size: 4_100, content_id: Some(content_id.into()), ..File::default() };
    let file = |name: &str, mime: &str, size: i64| File { attachment_id: name.into(), name: name.into(), mime: mime.into(), size, inline: Some(false), ..File::default() };
    let (pdf, scan) = ("application/pdf", "3f1d2a68-7b5c-4e19-9a02-5c8e7d41b6f0");
    let po = || file("Purchase order 7730.pdf", pdf, 1_400_000);
    let scope = "<p>Hey Alex,</p><p>It is a small job: 12 displays and 40 sensors on two floors.</p><p>What we agreed:</p>\
        <ul><li>Entrance display: opening hours, events and how busy each reading room is right now.</li>\
        <li>Meeting rooms: lights and heating follow the room bookings, and switch off when nobody turns up.</li>\
        <li>Reporting a problem: visitors scan a code, and the front desk gets a task with the exact place.</li>\
        <li>Sensors: a warning when a room is too warm, too stuffy or left open after closing time.</li></ul>\
        <p>Drawings are in <a href=\"https://docs.google.com/spreadsheets/d/plan/edit\">Sensor plan</a>.</p><p>Best regards,<br>Maya Lindqvist · Project lead</p>";
    // Sender, hours ago, text, files.
    let emails: Vec<(&str, i64, &str, Vec<File>)> = vec![
        ("Alex Morgan", 24 * 400, "<p>Hi,</p><p>Could you share the context around this?</p><p>Alex</p>", vec![]),
        ("Maya Lindqvist", 24 * 399, scope, vec![]),
        ("Tom Becker", 24 * 55, "<p>Sharing the PO for the Harbour Library displays.</p>", vec![po()]),
        ("Priya", 24 * 55 - 6, "<p style=\"color:#1f497d\">Resending the PO, the first copy bounced for some of us.</p>", vec![po()]),
        ("Lucas", 24 * 6, "<p>Attached the invoice and the transaction slip.</p>", vec![file("Invoice HL-2041.pdf", pdf, 458_000), file("Payment slip - HL-2041-A.pdf", pdf, 70_000), file("2000018844.jpg", "image/jpeg", 65_000)]),
        ("Tom Becker", 24 * 4, "<p>Two scans from the site visit, and the corrected invoice.</p>", vec![file(scan, "application/octet-stream", 102_000), file("Invoice HL-2041.pdf", pdf, 461_000)]),
        ("Lucas", 1, "<p>Hi Alex,</p><p>Yes, that is correct. They need it for their records.</p>", vec![]),
    ];
    let count = emails.len();
    let mut mails = vec![];
    let mut history = String::new();
    for (i, (name, hours, words, mut files)) in emails.into_iter().enumerate() {
        let mine = i == 0;
        files.push(picture(format!("sig{i}"), "sig"));
        let first = name.split(' ').next().unwrap_or(name);
        let remote = if i > 2 { "<img src=\"https://images.example/banner.png\" alt=\"\">" } else { "" };
        let html = format!("{words}{remote}<p><img src=\"cid:sig\" width=\"120\"></p>{}", quoted(&history));
        history = format!("<p><b>From:</b> {name}</p>{words}{}", quoted(&history));
        mails.push(Mail {
            gmail_id: format!("showcase{i}"),
            thread_id: "showcase".into(),
            date: now - hours * HOUR,
            labels: if mine { vec!["SENT".into()] } else if i + 1 == count { ["INBOX", "UNREAD", "IMPORTANT"].map(String::from).to_vec() } else { vec!["INBOX".into(), "IMPORTANT".into()] },
            from_name: name.into(),
            from_addr: if mine { "you@home.example".into() } else { format!("{}@team.example", first.to_lowercase()) },
            to: if mine { "Maya Lindqvist <maya@team.example>".into() } else { format!("{me}, Maya Lindqvist <maya@team.example>, Priya <priya@team.example>, Tom Becker <tom@team.example>") },
            subject: "Re: HL-2041 Harbour Library".into(),
            snippet: crate::mail::html_to_text(words),
            text: crate::mail::html_to_text(words),
            html: Some(html),
            files,
            ..Mail::default()
        });
    }
    let mut history = String::new();
    for i in 0..60_i64 {
        let words = format!("<p>Update {i}: {}</p>", WORDS.join(" ").repeat(1 + i as usize % 4));
        mails.push(Mail {
            gmail_id: format!("long{i}"),
            thread_id: "long".into(),
            date: now - (62 - i) * 5 * HOUR,
            labels: vec!["INBOX".into(), "IMPORTANT".into()],
            from_name: NAMES[i as usize * 7 % NAMES.len()].into(),
            from_addr: format!("person{}@team.example", i * 7 % 12),
            to: me.into(),
            subject: "Re: A very long conversation".into(),
            snippet: format!("Update {i}"),
            text: format!("Update {i}"),
            html: Some(format!("{words}{}", quoted(&history))),
            files: if i % 4 == 0 { vec![file("Plan.docx", "", 20_000 + i * 100)] } else { vec![] },
            ..Mail::default()
        });
        history = format!("<p><b>From:</b> someone</p>{words}{}", quoted(&history));
    }
    let mut history = String::new();
    for (i, (name, hours, words, files)) in visit(file).into_iter().enumerate() {
        mails.push(Mail {
            gmail_id: format!("visit{i}"),
            thread_id: "visit".into(),
            date: now - hours * HOUR,
            labels: vec!["INBOX".into(), "IMPORTANT".into()],
            from_name: name.into(),
            from_addr: format!("{}@team.example", name.split(' ').next().unwrap_or(name).to_lowercase()),
            to: me.into(),
            subject: "Site visit and handover".into(),
            snippet: crate::mail::html_to_text(words),
            text: crate::mail::html_to_text(words),
            html: Some(format!("{words}{}", quoted(&history))),
            files,
            ..Mail::default()
        });
        history = format!("<p><b>From:</b> {name}</p>{words}{}", quoted(&history));
    }
    let account = store.accounts()?[0].id;
    store.save(account, &mails)
}

/// A conversation with an invitation, meetings and shared files.
fn visit(file: impl Fn(&str, &str, i64) -> File) -> Vec<(&'static str, i64, &'static str, Vec<File>)> {
    vec![
        ("Maya Lindqvist", 24 * 9, "<p>Hi all,</p><p>The floor plans are in <a href=\"https://www.dropbox.com/scl/fo/k3y/h?rlkey=x\">Site drawings</a>, and the costs are on SharePoint:\
            <a href=\"https://team.sharepoint.com/:x:/r/sites/ops/Shared%20Documents/Handover%20costs.xlsx?d=w1\">https://team.sharepoint.com/:x:/r/sites/ops/…</a></p>\
            <p>Quick call today? <a href=\"https://team.zoom.us/j/84512345678?pwd=x\">Join on Zoom</a></p>",
            vec![file("Floor plan level 2.pdf", "application/pdf", 2_400_000), file("Handover checklist.docx", "", 48_000)]),
        ("Lucas", 24 * 8, "<p>Photos from this morning, and the slides I will show.</p>",
            vec![file("Lobby.jpg", "image/jpeg", 1_800_000), file("Meeting room 3.jpg", "image/jpeg", 2_100_000), file("Plant room.jpg", "image/jpeg", 1_650_000),
                file("Handover walkthrough.pptx", "", 5_200_000), file("Sensor serial numbers.csv", "text/csv", 9_000), file("Drawings.zip", "application/zip", 14_000_000)]),
        ("Ana Silva", 5, "<p>I have booked the visit. The minutes go in <a href=\"https://docs.google.com/document/d/minutes/edit\">Handover minutes</a>.</p>\
            <p>If you can't be there: <a href=\"https://teams.microsoft.com/l/meetup-join/19%3ameeting_demo%40thread.v2/0?context=x\">Join the meeting now</a></p>",
            vec![file("invite.ics", "text/calendar", 1_200), file("invite.ics", "application/ics", 1_200), file("Access form.pdf", "application/pdf", 210_000)]),
    ]
}

/// The invitation in it, for tomorrow.
pub fn invitation() -> Vec<u8> {
    let day = jiff::ZonedDateTime::now().date().tomorrow().map(|d| d.strftime("%Y%m%d").to_string()).unwrap_or_default();
    format!("BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:visit\r\nSUMMARY:Site visit: level 2 handover\r\nDTSTART:{day}T100000\r\nDTEND:{day}T113000\r\n\
        LOCATION:Harbour Tower\\, Level 2\\, Lisbon\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nORGANIZER;CN=Ana Silva:mailto:ana@team.example\r\n\
        ATTENDEE;CN=Alex Morgan;PARTSTAT=NEEDS-ACTION:mailto:you@home.example\r\nATTENDEE;CN=Lucas;PARTSTAT=ACCEPTED:mailto:lucas@team.example\r\n\
        ATTENDEE;CN=Maya Lindqvist;PARTSTAT=ACCEPTED:mailto:maya@team.example\r\nATTENDEE;CN=Tom Becker;PARTSTAT=DECLINED:mailto:tom@team.example\r\n\
        DESCRIPTION:Please bring your access card and the signed form. We start in the lobby.\\n\\nMicrosoft Teams meeting\\nhttps://teams.microsoft.com/l/meetup-join/19%3ameeting_demo%40thread.v2/0?context=x\r\n\
        END:VEVENT\r\nEND:VCALENDAR\r\n").into_bytes()
}

/// The headers Gmail would give: the first recipient is in To, the others in Cc.
pub fn headers(mail: &Mail) -> Message {
    let header = |name: &str, value: &str| Header { name: name.into(), value: value.into() };
    let (to, cc) = mail.to.split_once(", ").unwrap_or((&mail.to, ""));
    let headers = vec![
        header("From", &format!("{} <{}>", mail.from_name, mail.from_addr)), header("To", to), header("Cc", cc), header("Subject", &mail.subject),
        header("Message-ID", &format!("<{}@sample.example>", mail.gmail_id)), header("Content-Type", "text/html; charset=utf-8"),
    ];
    let payload = Some(Payload { headers, ..Payload::default() });
    Message { id: mail.gmail_id.clone(), thread_id: mail.thread_id.clone(), label_ids: vec![], snippet: String::new(), internal_date: String::new(), payload }
}

pub fn source(mail: &Mail) -> Vec<u8> {
    let headers = headers(mail).payload.unwrap_or_default().headers;
    let head: String = headers.iter().filter(|h| !h.value.is_empty()).map(|h| format!("{}: {}\r\n", h.name, h.value)).collect();
    format!("{head}\r\n{}\r\n", mail.html.as_ref().unwrap_or(&mail.text)).into_bytes()
}

/// The way Outlook does it.
fn quoted(history: &str) -> String {
    if history.is_empty() {
        return String::new();
    }
    format!("<div><div style=\"border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0in 0in 0in\"></div></div>{history}")
}
