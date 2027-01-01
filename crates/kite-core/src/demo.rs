//! Made-up mail, for trying Kite without an account and for speed tests.

use crate::gmail::{Header, Message, Payload};
use crate::gmail::Label;
use crate::mail::{File, Headers, Mail};
use crate::pangram::{Problem, Reason, Verdict};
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
    let labels = [("Label_1", "Receipts"), ("Label_2", "[Superhuman]/AI/Respond")].map(|(id, name)| Label { id: id.into(), name: name.into(), kind: "user".into() });
    let accounts = [store.add_account(emails[0])?, store.add_account(emails[1])?];
    for account in accounts {
        store.set_labels(account, &labels)?;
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
    let category = if thread % 3 != 2 { "PERSONAL" } else { ["PROMOTIONS", "UPDATES", "SOCIAL", "FORUMS", "PERSONAL"][thread / 3 % 5] };
    labels.push(format!("CATEGORY_{category}"));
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
        ..Mail::default()
    }
}

/// Adds three conversations to the first account: one with everything the conversation view can show, a very long one,
/// and one with an invitation, meetings and shared files. The first has one of Superhuman's labels.
pub fn showcase(store: &Store, now: i64) -> Result<()> {
    let mut mails = conversations(now);
    mails.iter_mut().filter(|m| m.thread_id == "showcase").for_each(|m| m.labels.push("Label_2".into()));
    store.save(store.accounts()?[0].id, &mails)
}

fn conversations(now: i64) -> Vec<Mail> {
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
    mails
}

/// An ordinary morning, for the pictures on the website. Everyone and everything in it is made up.
pub fn tour(store: &Store, now: i64) -> Result<()> {
    // Minutes ago, account, sender, subject, text, unread, Gmail's category, label.
    let emails: [(i64, usize, &str, &str, &str, bool, &str, bool); 14] = [
        (12, 1, "Chloe Martin", "Launch checklist", "Two things left before Thursday: the release notes and a last look at the welcome page. Can you take the notes?", true, "PERSONAL", false),
        (47, 0, "Ines Moreau", "Dinner on Saturday?", "We found the place with the lemon trees again. Table for six at 7:30, if you two are still free.", true, "PERSONAL", false),
        (95, 1, "Ben Okafor", "Re: Pricing page, second draft", "Much clearer now. I would move the yearly price up and drop the last paragraph.", false, "PERSONAL", false),
        (150, 1, "Farid Khan", "Notes from the customer calls", "Five calls, one clear theme: people want to get through their morning email before the first meeting.", false, "PERSONAL", false),
        (290, 0, "Oak Street Dental", "Your appointment is confirmed", "See you soon. Please arrive ten minutes early, and bring your insurance card if it has changed.", false, "PERSONAL", false),
        (1500, 0, "Hugo Costa", "Photos from the hike", "The one at the ridge is my favourite. Full size versions are in the album.", false, "PERSONAL", false),
        (1620, 1, "Emma Berg", "Offer letter for the design role", "Here is the version with the new start date. If it looks right to you, I will send it this afternoon.", false, "PERSONAL", false),
        (1710, 1, "Grace Liu", "Re: Budget for next quarter", "Approved. Please keep the travel line as it is, and send me the final sheet by Friday.", false, "PERSONAL", false),
        (1900, 0, "Fern & Field Books", "Receipt for your order", "Thank you. Your two books leave our shop tomorrow morning.", false, "PERSONAL", true),
        (3100, 1, "Kara Novak", "Welcome page copy", "I cut it by half. Read it once out loud and tell me where you stumble.", false, "PERSONAL", false),
        (3300, 0, "Leo Rossi", "Spare key", "Left it with the neighbour on the second floor. Thanks again for watering the plants!", false, "PERSONAL", false),
        (30, 0, "Trailhead Weekly", "Seven quiet walks for January", "Short days, long views: our favourite loops under ten kilometres.", true, "PROMOTIONS", false),
        (200, 1, "Paper & Pine", "The winter sale starts today", "Notebooks, pens and calendars, up to 30% off until Sunday.", true, "PROMOTIONS", false),
        (400, 1, "Buildboard", "Your weekly summary", "14 tasks finished, 3 waiting for review.", false, "UPDATES", false),
    ];
    // Not the very long one, which is only there to be long.
    let mut mails = [conversations(now).into_iter().filter(|m| m.thread_id != "long").collect::<Vec<_>>(), vec![]];
    for mail in &mut mails[0] {
        // Placeholders that are only there for the tests.
        mail.html = mail.html.take().map(|h| h.replace("<p><img src=\"cid:sig\" width=\"120\"></p>", ""));
        mail.files.retain(|f| f.name != "2000018844.jpg");
        for file in mail.files.iter_mut().filter(|f| f.name.starts_with("3f1d2a68")) {
            (file.name, file.mime) = ("Floor plan, signed.pdf".into(), "application/pdf".into());
        }
    }
    for (i, (minutes, account, name, subject, words, unread, category, receipt)) in emails.into_iter().enumerate() {
        let mut labels = vec!["INBOX".to_string(), format!("CATEGORY_{category}")];
        labels.extend(unread.then(|| "UNREAD".into()));
        labels.extend(receipt.then(|| "Label_1".into()));
        mails[account].push(Mail {
            gmail_id: format!("tour{i}"), thread_id: format!("tour{i}"), date: now - minutes * 60_000, labels, from_name: name.into(),
            from_addr: format!("{}@team.example", name.split(' ').next().unwrap_or(name).to_lowercase()), to: ["you@home.example", "you@work.example"][account].into(), subject: subject.into(),
            snippet: words.into(), text: words.into(), html: Some(format!("<p>Hi Alex,</p><p>{words}</p><p>{}</p>", name.split(' ').next().unwrap_or(name))), ..Mail::default()
        });
    }
    for (account, mails) in store.accounts()?.iter().zip(&mails) {
        store.save(account.id, mails)?;
    }
    meeting(store, now)
}

/// What Pangram would say, without asking it. The key chooses the answer.
pub fn verdict(key: &str, words: usize) -> std::result::Result<Verdict, Problem> {
    match key {
        "wrong" => Err(Problem::new(Reason::Key, "Pangram didn't accept your API key. It may be mistyped or no longer in use.")),
        "empty" => Err(Problem::new(Reason::Credits, "Your Pangram account has run out of credits. Add some, then check again.")),
        _ => Ok(Verdict { headline: "AI Assisted".into(), ai: 0.25, assisted: 0.35, human: 0.4, words }),
    }
}

pub fn balance(key: &str) -> std::result::Result<Option<f64>, Problem> {
    if key == "empty" { Ok(Some(0.0)) } else { verdict(key, 0).map(|_| Some(12.5)) }
}

/// What an assistant asked for this morning.
pub fn assistants(store: &Store) -> Result<()> {
    for what in ["Listed your accounts", "Searched your mail", "Read a conversation", "Looked for free times", "Wrote a reply"] {
        store.log(None, "assistant", &format!("{what} (Claude Code)"), None)?;
    }
    Ok(())
}

/// Somebody asks to meet tomorrow.
pub fn meeting(store: &Store, now: i64) -> Result<()> {
    let html = "<p>Hi,</p><p>The sensor layout is nearly done. Could we meet tomorrow at 3pm for 30 minutes to go through it? If that doesn't suit you, the day after tomorrow at 10am is fine too.</p><p>Thanks,<br>Nadia</p>";
    let account = store.accounts()?[0].id;
    store.save(account, &[Mail {
        gmail_id: "meet".into(), thread_id: "meet".into(), date: now - 6 * 60_000, labels: ["INBOX", "UNREAD", "IMPORTANT"].map(String::from).to_vec(),
        from_name: "Nadia Haddad".into(), from_addr: "nadia@team.example".into(), to: "you@home.example, \"Ana Silva\" <ana@team.example>".into(), subject: "Sensor layout".into(),
        snippet: "Hi, The sensor layout is nearly done. Could we meet tomorrow at 3pm for 30 minutes to go through it?".into(), text: crate::mail::html_to_text(html), html: Some(html.into()), ..Mail::default()
    }])
}

/// A code and a sign-in link that have just arrived.
pub fn codes(store: &Store, now: i64) -> Result<()> {
    let mail = |id: &str, minutes: i64, name: &str, addr: &str, subject: &str, html: &str| Mail {
        gmail_id: id.into(), thread_id: id.into(), date: now - minutes * 60_000, labels: ["INBOX", "UNREAD", "IMPORTANT"].map(String::from).to_vec(),
        from_name: name.into(), from_addr: addr.into(), to: "you@home.example".into(), subject: subject.into(),
        snippet: crate::mail::html_to_text(html).chars().take(120).collect(), text: crate::mail::html_to_text(html), html: Some(html.into()),
        verified: addr.split_once('@').map(|(_, domain)| domain.into()), ..Mail::default()
    };
    let account = store.accounts()?[0].id;
    store.save(account, &[
        mail("code", 3, "GitHub", "noreply@github.com", "[GitHub] Please verify your device", "<p>Hey Alex!</p><p>A sign in attempt requires further verification because we did not recognize your device. To complete the sign in, enter the verification code on the unrecognized device.</p>\
            <p>Device: Chrome on macOS<br>Location: Colombo<br>Verification code: 482913</p><p>The code expires in 10 minutes. If you did not attempt to sign in to your account, your password may be compromised.</p><p>Thanks,<br>The GitHub Team</p>"),
        mail("login-link", 4, "Notion", "notify@notion.so", "Your Notion login link", "<p><a href=\"https://www.notion.so/loginwithemail?state=a81b2c3d4e5f60718293\">Log in to Notion</a></p>\
            <p>This link expires in 20 minutes. If you didn't try to log in, you can safely ignore this email.</p>"),
    ])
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

/// Made-up calendars for the two sample accounts, around the week of `now`. `more` adds that many plain events, for speed tests.
pub fn calendars(store: &Store, now: i64, more: usize) -> Result<()> {
    use crate::agenda::Listed;
    use jiff::{civil::Date, tz::TimeZone, Timestamp, ToSpan};
    use serde_json::{json, Value};
    let accounts: Vec<i64> = store.accounts()?.iter().map(|a| a.id).collect();
    let [home, work] = accounts[..] else { return Ok(()) };
    let list = |id: &str, name: &str, colour: &str, access: &str| Listed { id: id.into(), summary: name.into(), background_color: Some(colour.into()), access_role: access.into(), primary: id.contains('@'), selected: true, ..Listed::default() };
    let own = |email: &str, colour| list(email, email, colour, "owner");
    let mut at_work = vec![own("you@work.example", "#4986e7"), list("team", "Product team", "#16a766", "writer"), list("rooms", "Release dates", "#fb4c2f", "reader")];
    at_work.extend((0..if more > 0 { 14 } else { 0 }).map(|i| list(&format!("extra{i}"), &format!("Extra {i}"), "#a47ae2", "reader")));
    store.set_calendars(home, &[own("you@home.example", "#a47ae2"), list("family", "Family", "#ffad46", "owner"), list("holidays", "Holidays", "#f691b3", "reader")])?;
    store.set_calendars(work, &at_work)?;
    let known = store.calendars()?;
    let id = |name: &str| known.iter().find(|c| c.name == name).map_or(0, |c| c.id);

    let zone = TimeZone::system();
    let name = zone.iana_name().unwrap_or("UTC").to_string();
    let today = Timestamp::from_millisecond(now).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned_datetime(zone).date();
    let monday = today.checked_sub(i32::from(today.weekday().to_monday_zero_offset()).days()).unwrap_or(today);
    let on = |day: i32| monday.checked_add(day.days()).unwrap_or(monday);
    let clock = |day: Date, minutes: i32| json!({"dateTime": day.at(0, 0, 0, 0).checked_add(minutes.minutes()).unwrap_or_default().to_string(), "timeZone": name});
    let event = |title: &str, day: i32, start: i32, minutes: i32, more: Value| {
        let id: String = title.bytes().map(|b| format!("{b:02x}")).collect();
        let mut event = json!({"id": id, "iCalUID": format!("{id}@google.com"), "status": "confirmed", "summary": title, "start": clock(on(day), start), "end": clock(on(day), start + minutes)});
        event.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        event
    };
    let days = |title: &str, day: i32, length: i32, more: Value| event(title, day, 0, 0, {
        let mut more = more;
        more["transparency"] = "transparent".into();
        (more["start"], more["end"]) = (json!({"date": on(day).to_string()}), json!({"date": on(day + length).to_string()}));
        more
    });
    let guests = |mine: &str| json!([{"email": "you@work.example", "self": true, "responseStatus": mine}, {"email": "ana@team.example", "displayName": "Ana Silva", "responseStatus": "accepted"},
        {"email": "ben@team.example", "displayName": "Ben Okafor", "responseStatus": "tentative"}, {"email": "chloe@team.example", "displayName": "Chloe Martin", "responseStatus": "needsAction"}]);
    let ana = json!({"email": "ana@team.example", "displayName": "Ana Silva"});
    let weekly = |days: &str| json!([format!("RRULE:FREQ=WEEKLY;BYDAY={days}")]);
    let review = event("Design review", 1, 14 * 60, 60, json!({"recurrence": weekly("TU"), "attendees": guests("accepted"), "organizer": ana, "hangoutLink": "https://meet.google.com/abc-defg-hij",
        "description": "<p>Walk through the calendar screens.</p><script>alert(1)</script>", "location": "Room 4, Level 2"}));
    store.save_events(id("you@work.example"), &[
        event("Stand-up", -21, 9 * 60 + 30, 15, json!({"recurrence": weekly("MO,TU,WE,TH,FR"), "hangoutLink": "https://meet.google.com/abc-defg-hij"})),
        review.clone(),
        event("Budget check", 1, 14 * 60 + 30, 60, json!({})),
        event("Call with Ben", 1, 15 * 60, 30, json!({"attendees": guests("needsAction"), "organizer": ana, "location": "https://zoom.us/j/123456789"})),
        event("Interview: designer", 2, 11 * 60, 45, json!({"attendees": guests("tentative"), "organizer": ana})),
        event("Vendor pitch", 3, 16 * 60, 60, json!({"attendees": guests("declined"), "organizer": ana})),
        event("Focus time", -18, 13 * 60, 150, json!({"recurrence": weekly("TH")})),
        days("Offsite in Penang", 9, 3, json!({"location": "Penang"})),
    ])?;
    store.save_events(id("Product team"), &[
        review,
        event("Sprint planning", -14, 10 * 60, 90, json!({"recurrence": ["RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO"]})),
        event("Retrospective", 4, 15 * 60, 60, json!({"recurrence": ["RRULE:FREQ=MONTHLY;BYDAY=-1FR"]})),
    ])?;
    store.save_events(id("Release dates"), &[days("Version 2 ships", 4, 1, json!({})), days("Code freeze", 2, 2, json!({}))])?;
    // The one in the email, see `invitation`.
    let mut visit = event("Site visit: level 2 handover", 0, 0, 0, json!({"iCalUID": "visit", "location": "Harbour Tower, Level 2, Lisbon", "recurrence": ["RRULE:FREQ=WEEKLY;COUNT=3"], "organizer": ana,
        "attendees": [{"email": "you@home.example", "self": true, "responseStatus": "needsAction"}, {"email": "lucas@team.example", "displayName": "Lucas", "responseStatus": "accepted"}]}));
    let tomorrow = today.tomorrow().unwrap_or(today);
    (visit["start"], visit["end"]) = (clock(tomorrow, 600), clock(tomorrow, 690));
    store.save_events(id("you@home.example"), &[
        event("Gym", -28, 7 * 60, 60, json!({"recurrence": weekly("MO,WE,SA")})),
        event("Dentist", 3, 9 * 60, 45, json!({"location": "12 Orchard Road"})),
        event("Dinner with Farid", 4, 19 * 60 + 30, 120, json!({})),
        event("Night train", 5, 22 * 60, 540, json!({})),
        visit,
    ])?;
    store.save_events(id("Family"), &[
        days("Mum visits", 4, 5, json!({})),
        days("Anniversary", 11, 1, json!({"recurrence": ["RRULE:FREQ=YEARLY"]})),
        event("School run", -28, 8 * 60, 30, json!({"recurrence": weekly("MO,TU,WE,TH,FR")})),
        event("Football", 5, 10 * 60, 90, json!({"recurrence": weekly("SA")})),
    ])?;
    let holiday = |title: &str, month: i8, day: i8| {
        let (mut e, date) = (days(title, 0, 1, json!({"recurrence": ["RRULE:FREQ=YEARLY"]})), Date::constant(2020, month, day));
        (e["start"], e["end"]) = (json!({"date": date.to_string()}), json!({"date": date.tomorrow().unwrap_or(date).to_string()}));
        e
    };
    store.save_events(id("Holidays"), &[holiday("New Year's Day", 1, 1), holiday("Labour Day", 5, 1), holiday("Christmas Day", 12, 25)])?;

    // A tenth of them repeat, over ten years.
    let calendars = [id("you@work.example"), id("Product team"), id("you@home.example"), id("Family")].into_iter().chain(known.iter().filter(|c| c.name.starts_with("Extra")).map(|c| c.id)).collect::<Vec<_>>();
    for (n, calendar) in calendars.iter().enumerate() {
        let events: Vec<Value> = (n..more).step_by(calendars.len()).map(|i| {
            let rule = if i % 10 == 3 { ["DAILY;COUNT=40", "WEEKLY", "MONTHLY;BYDAY=2TU", "YEARLY"][i / 10 % 4] } else { "" };
            event(&format!("Event {i}"), (i as i32).wrapping_mul(7919).rem_euclid(3650) - 3000, 480 + (i as i32 * 37) % 600, 30, if rule.is_empty() { json!({}) } else { json!({"recurrence": [format!("RRULE:FREQ={rule}")]}) })
        }).collect();
        store.save_events(*calendar, &events)?;
    }
    Ok(())
}
