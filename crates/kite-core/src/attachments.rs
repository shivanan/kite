//! Which files in a conversation are real attachments, and which are only part of how an email looks.

use crate::compose::{Attached, Source};
use crate::dates;
use crate::links::{meetings, shared_files, Link};
use crate::mail::{File, Mail};
use crate::store::StoredMail;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Images below this with a meaningless name are signature images.
const SMALL: i64 = 20_000;

/// A file, a link to one, or a video meeting, as the attachment list shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    /// `None` for links.
    pub id: Option<i64>,
    pub url: Option<String>,
    pub name: String,
    /// `pdf`, `image`, `doc`, `sheet`, `slides`, `zip`, `event`, `folder` or `other`; or `zoom`, `teams` or `meet`.
    pub kind: &'static str,
    /// Where a shared file is, or the number of a meeting.
    pub note: String,
    /// Unknown for links.
    pub size: Option<i64>,
    /// 2 or more when an earlier email had a different file with this name.
    pub version: usize,
    /// Position of its email in the conversation.
    pub message: usize,
    /// Part of a signature or of the text.
    pub hidden: bool,
}

/// Everything sent in a conversation, oldest first.
pub fn list(messages: &[StoredMail]) -> Vec<Listed> {
    // The different files seen so far under each name.
    let mut seen: HashMap<String, Vec<&File>> = HashMap::new();
    let mut linked = HashSet::new();
    let mut all = vec![];
    for (message, m) in messages.iter().enumerate() {
        for (file, id) in m.mail.files.iter().zip(&m.file_ids).filter(|(f, _)| !is_double(&m.mail, f)) {
            let hidden = is_hidden(&m.mail, file);
            let version = if hidden {
                1
            } else {
                let known = seen.entry(file.name.to_lowercase()).or_default();
                known.iter().position(|k| same(k, file)).unwrap_or_else(|| {
                    known.push(file);
                    known.len() - 1
                }) + 1
            };
            all.push(Listed { id: Some(*id), url: None, name: file.name.clone(), kind: kind(&file.name, &file.mime), note: String::new(), size: Some(file.size), version, message, hidden });
        }
        // Replies quote the links of earlier emails, so each is listed where it first appears.
        for link in shared_files(&m.mail) {
            if linked.insert(link.id.clone()) {
                all.push(listed(link, message));
            }
        }
    }
    all
}

/// A file of a conversation that an answer can carry too.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Includable {
    /// The email it came in.
    pub message: i64,
    pub sender: String,
    pub day: String,
    pub kind: &'static str,
    /// As in `Listed`.
    pub version: usize,
    /// A later email has the same file.
    pub repeated: bool,
    pub file: Attached,
}

/// Every real file of a conversation, oldest first. Links and signature images are left out.
pub fn includable(messages: &[StoredMail], now: i64) -> Vec<Includable> {
    let mut seen = HashSet::new();
    let listed = list(messages);
    let mut all: Vec<_> = listed.iter().rev().filter(|l| !l.hidden).filter_map(|l| {
        let m = &messages[l.message];
        let file = &m.mail.files[m.file_ids.iter().position(|id| Some(*id) == l.id)?];
        Some(Includable {
            message: m.id,
            sender: m.mail.from_name.clone(),
            day: dates::day(m.mail.date, now),
            kind: l.kind,
            version: l.version,
            repeated: !seen.insert((l.name.to_lowercase(), l.version)),
            file: Attached {
                name: file.name.clone(), mime: file.mime.clone(), size: file.size, content_id: None,
                source: Source::Gmail { message: m.mail.gmail_id.clone(), attachment: file.attachment_id.clone() },
            },
        })
    }).collect();
    all.reverse();
    all
}

/// The video meetings in a conversation, each where it first appears.
pub fn list_meetings(messages: &[StoredMail]) -> Vec<Listed> {
    let mut seen = HashSet::new();
    let all = messages.iter().enumerate().flat_map(|(message, m)| meetings(&m.mail).into_iter().map(move |link| (link, message)));
    all.filter(|(link, _)| seen.insert(link.id.clone())).map(|(link, message)| listed(link, message)).collect()
}

fn listed(link: Link, message: usize) -> Listed {
    Listed { id: None, url: Some(link.url), name: link.name, kind: link.kind, note: link.note, size: None, version: 1, message, hidden: false }
}

/// An attachment as the list of conversations shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chip {
    pub id: Option<i64>,
    pub url: Option<String>,
    pub name: String,
    pub kind: String,
    /// The same for copies of a file.
    pub key: String,
}

/// The most a conversation shows in the list. More would only make the list slower.
const MOST: usize = 40;

/// What an email's row needs: its real attachments, then the files it links to.
pub(crate) fn chips(mail: &Mail, ids: &[i64]) -> Vec<Chip> {
    let real = mail.files.iter().zip(ids).filter(|(f, _)| !is_hidden(mail, f) && !is_double(mail, f));
    let files = real.map(|(f, id)| Chip {
        id: Some(*id), url: None, name: f.name.clone(), kind: kind(&f.name, &f.mime).into(), key: format!("{} {}", f.name.to_lowercase(), f.size),
    });
    files.chain(shared_files(mail).into_iter().map(|l| Chip { id: None, url: Some(l.url), name: l.name, kind: l.kind.into(), key: l.id })).collect()
}

/// Newest first, and how many didn't fit. `chips` are oldest first.
/// A file sent again counts as new, but a link doesn't: every reply quotes it.
pub(crate) fn newest(chips: impl DoubleEndedIterator<Item = Chip>) -> (usize, Vec<Chip>) {
    let mut seen = HashSet::new();
    let mut all: Vec<Chip> = chips.filter(|c| c.id.is_some() || seen.insert(c.key.clone())).collect();
    all.reverse();
    seen.clear();
    all.retain(|c| seen.insert(c.key.clone()));
    let more = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    (more, all)
}

/// As far as Kite can tell: names and sizes first, and the content once it was needed.
fn same(a: &File, b: &File) -> bool {
    a.size == b.size && (a.hash.is_none() || b.hash.is_none() || a.hash == b.hash)
}

fn is_hidden(mail: &Mail, file: &File) -> bool {
    in_text(mail, file) || (is_picture(file) && (file.inline == Some(true) || is_nameless(file)))
}

/// Invitations carry the same event twice: for the mail app, and as a file to save.
fn is_double(mail: &Mail, file: &File) -> bool {
    file.mime == "text/calendar" && mail.files.iter().any(|f| f.mime != "text/calendar" && kind(&f.name, &f.mime) == "event")
}

/// The email's own text shows it.
fn in_text(mail: &Mail, file: &File) -> bool {
    let shown = |id: &String| !id.is_empty() && mail.html.as_ref().is_some_and(|html| html.contains(&format!("cid:{}", id.replace('&', "&amp;"))) || html.contains(&format!("cid:{id}")));
    file.content_id.as_ref().is_some_and(shown)
}

/// Pictures only: Apple Mail also marks real documents as part of the text.
fn is_picture(file: &File) -> bool {
    file.mime.starts_with("image/")
}

fn is_nameless(file: &File) -> bool {
    let name = file.name.to_lowercase();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
    // "attachment" is what Kite calls files that came without a name.
    file.size < SMALL && matches!(stem.trim_end_matches(|c: char| c.is_ascii_digit()), "" | "noname" | "image" | "mobile" | "email" | "attachment")
}

/// Whether Gmail has to say if a picture in this email belongs to its text.
pub(crate) fn unsure(mail: &Mail) -> bool {
    mail.files.iter().any(|f| f.inline.is_none() && is_picture(f) && !is_hidden(mail, f))
}

/// Files that share a name and size, so only their content can tell copies from new versions.
pub(crate) fn to_compare(messages: &[StoredMail]) -> Vec<i64> {
    let mut groups: HashMap<(String, i64), Vec<(i64, bool)>> = HashMap::new();
    for m in messages {
        for (file, id) in m.mail.files.iter().zip(&m.file_ids).filter(|(f, _)| !is_hidden(&m.mail, f)) {
            groups.entry((file.name.to_lowercase(), file.size)).or_default().push((*id, file.hash.is_some()));
        }
    }
    let mut ids: Vec<i64> = groups.into_values().filter(|g| g.len() > 1).flatten().filter(|(_, known)| !known).map(|(id, _)| id).collect();
    ids.sort();
    ids
}

pub(crate) fn kind(name: &str, mime: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "pdf" => "pdf",
        "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "pages" => "doc",
        "xls" | "xlsx" | "xlsm" | "ods" | "csv" | "tsv" | "numbers" => "sheet",
        "ppt" | "pptx" | "odp" | "key" => "slides",
        "ics" | "ical" | "ifb" => "event",
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" => "zip",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "tif" | "tiff" | "bmp" | "svg" => "image",
        _ if mime.starts_with("image/") => "image",
        _ if mime == "application/pdf" => "pdf",
        _ if matches!(mime, "text/calendar" | "application/ics") => "event",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime: &str, size: i64) -> File {
        File { name: name.into(), mime: mime.into(), size, inline: Some(false), ..File::default() }
    }

    fn email(id: i64, html: &str, files: Vec<File>) -> StoredMail {
        let file_ids = (0..files.len() as i64).map(|i| id * 10 + i).collect();
        StoredMail { id, unread: false, file_ids, mail: Mail { html: Some(html.into()), files, ..Mail::default() } }
    }

    #[test]
    fn signature_images_are_hidden_and_real_files_are_not() {
        let named = |name: &str, size| file(name, "image/png", size);
        let files = vec![
            File { content_id: Some("logo@x".into()), ..named("logo.png", 90_000) },
            File { inline: Some(true), ..named("pasted.png", 90_000) },
            named("image001.png", 4_000),
            named("noname", 4_000),
            named("attachment", 4_000),
            // Real: a named picture, a big nameless one, and one that only happens to have an ID.
            named("site.png", 4_000),
            named("image.png", 400_000),
            File { content_id: Some("other@x".into()), ..named("scan.png", 90_000) },
            // Apple Mail does this to every document.
            File { inline: Some(true), ..file("contract.pdf", "application/pdf", 4_000) },
        ];
        let shown: Vec<_> = list(&[email(1, "<img src=\"cid:logo@x\">", files)]).into_iter().filter(|f| !f.hidden).map(|f| f.name).collect();
        assert_eq!(shown, ["site.png", "image.png", "scan.png", "contract.pdf"]);
    }

    #[test]
    fn answers_can_carry_each_real_file_of_the_conversation() {
        let budget = |size| file("Budget.xlsx", "", size);
        let messages = [
            email(1, "<a href=\"https://docs.google.com/document/d/abc/edit\">Plan</a>", vec![budget(10), file("image001.png", "image/png", 4_000)]),
            email(2, "", vec![budget(20), file("map.pdf", "", 5)]),
            email(3, "", vec![budget(20)]),
        ];
        let found = includable(&messages, 0);
        let about: Vec<_> = found.iter().map(|f| (f.message, f.file.name.as_str(), f.version, f.repeated)).collect();
        assert_eq!(about, [(1, "Budget.xlsx", 1, false), (2, "Budget.xlsx", 2, true), (2, "map.pdf", 1, false), (3, "Budget.xlsx", 2, false)]);
        assert!(found.iter().all(|f| f.file.content_id.is_none() && matches!(f.file.source, Source::Gmail { .. })));
    }

    #[test]
    fn copies_are_listed_again_and_changed_files_get_a_version() {
        let budget = |size, hash: Option<&str>| File { hash: hash.map(String::from), ..file("Budget.xlsx", "", size) };
        let messages = [
            email(1, "", vec![budget(10, Some("a"))]),
            email(2, "", vec![budget(10, Some("a"))]),
            email(3, "", vec![budget(12, None)]),
            email(4, "", vec![budget(10, Some("b"))]),
            email(5, "", vec![budget(10, Some("a"))]),
        ];
        let versions: Vec<_> = list(&messages).iter().map(|f| (f.message, f.version)).collect();
        assert_eq!(versions, [(0, 1), (1, 1), (2, 2), (3, 3), (4, 1)]);
        assert_eq!(to_compare(&messages), Vec::<i64>::new());
        let unknown = [email(1, "", vec![budget(10, None)]), email(2, "", vec![budget(10, None), file("a.pdf", "", 10)])];
        assert_eq!(to_compare(&unknown), [10, 20]);
    }

    #[test]
    fn drive_links_are_attachments_once() {
        let html = "<A class=x HREF=\"https://docs.google.com/spreadsheets/d/S1/edit?usp=sharing&amp;x=1\"><b>Costs</b> 2026</A>
            <a href='https://drive.google.com/file/d/F1/view'>plan.pdf</a> <a href=\"https://drive.google.com/open?id=F2\">https://drive.google.com/open?id=F2</a>
            <a href=\"https://docs.google.com.evil.test/document/d/X/edit\">no</a> <a href=\"https://support.google.com/\">no</a>";
        let found = list(&[email(1, html, vec![]), email(2, html, vec![])]);
        let short: Vec<_> = found.iter().map(|f| (f.name.as_str(), f.kind, f.message)).collect();
        assert_eq!(short, [("Costs 2026", "sheet", 0), ("plan.pdf", "pdf", 0), ("Drive file", "other", 0)]);
        assert!(found[0].url.as_ref().unwrap().ends_with("usp=sharing&x=1"));
        let plain = Mail { text: "See https://docs.google.com/document/d/D1/edit now".into(), ..Mail::default() };
        assert_eq!(shared_files(&plain)[0].name, "Google Doc");
    }

    #[test]
    fn rows_show_the_newest_first_and_each_file_once() {
        let link = "<a href=\"https://docs.google.com/document/d/D1/edit\">Notes</a>";
        let messages = [
            (link, vec![file("po.pdf", "", 10), file("image001.png", "image/png", 900)]),
            (link, vec![file("po.pdf", "", 10), file("plan.pdf", "", 5)]),
            (link, vec![file("plan.pdf", "", 6)]),
        ];
        let all = messages.into_iter().enumerate().flat_map(|(i, (html, files))| {
            let m = email(i as i64, html, files);
            chips(&m.mail, &m.file_ids)
        });
        let (more, shown) = newest(all.collect::<Vec<_>>().into_iter());
        let names: Vec<_> = shown.iter().map(|c| (c.name.as_str(), c.id)).collect();
        assert_eq!((more, names), (0, vec![("plan.pdf", Some(20)), ("plan.pdf", Some(11)), ("po.pdf", Some(10)), ("Notes", None)]));
        let many = (0..50).map(|i| Chip { id: Some(i), url: None, name: String::new(), kind: String::new(), key: i.to_string() });
        let (more, shown) = newest(many);
        assert_eq!((more, shown.len(), shown[0].id), (10, MOST, Some(49)));
    }

    #[test]
    fn an_invitation_is_listed_once() {
        let twice = || vec![file("invite.ics", "text/calendar", 900), file("invite.ics", "application/ics", 900)];
        let found = list(&[email(1, "", twice()), email(2, "", vec![file("invite.ics", "text/calendar", 900)])]);
        assert_eq!(found.iter().map(|f| (f.id, f.kind)).collect::<Vec<_>>(), [(Some(11), "event"), (Some(20), "event")]);
    }

    #[test]
    fn only_undecided_pictures_need_asking() {
        let old = |name: &str, mime: &str, size| Mail { files: vec![File { inline: None, ..file(name, mime, size) }], ..Mail::default() };
        assert!(unsure(&old("photo.jpg", "image/jpeg", 90_000)));
        assert!(!unsure(&old("image001.png", "image/png", 900)) && !unsure(&old("a.pdf", "application/pdf", 900)));
    }
}
