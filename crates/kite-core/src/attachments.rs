//! Which files in a conversation are real attachments, and which are only part of how an email looks.

use crate::mail::{html_to_text, unescape, File, Mail};
use crate::store::StoredMail;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Images below this with a meaningless name are signature images.
const SMALL: i64 = 20_000;

/// A file or Drive link as the attachment list shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    /// `None` for Drive links.
    pub id: Option<i64>,
    pub url: Option<String>,
    pub name: String,
    /// `pdf`, `image`, `doc`, `sheet`, `slides`, `zip` or `other`.
    pub kind: &'static str,
    /// Unknown for Drive links.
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
        for (file, id) in m.mail.files.iter().zip(&m.file_ids) {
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
            all.push(Listed { id: Some(*id), url: None, name: file.name.clone(), kind: kind(&file.name, &file.mime), size: Some(file.size), version, message, hidden });
        }
        // Replies quote the links of earlier emails, so each is listed where it first appears.
        for link in drive_links(&m.mail) {
            if linked.insert(link.id) {
                all.push(Listed { id: None, url: Some(link.url), name: link.name, kind: link.kind, size: None, version: 1, message, hidden: false });
            }
        }
    }
    all
}

/// How many real attachments an email has, and the Drive files it links to.
pub(crate) fn count(mail: &Mail) -> (usize, Vec<String>) {
    let mut links: Vec<String> = drive_links(mail).into_iter().map(|l| l.id).collect();
    links.sort();
    links.dedup();
    (mail.files.iter().filter(|f| !is_hidden(mail, f)).count(), links)
}

/// As far as Kite can tell: names and sizes first, and the content once it was needed.
fn same(a: &File, b: &File) -> bool {
    a.size == b.size && (a.hash.is_none() || b.hash.is_none() || a.hash == b.hash)
}

fn is_hidden(mail: &Mail, file: &File) -> bool {
    in_text(mail, file) || (is_picture(file) && (file.inline == Some(true) || is_nameless(file)))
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

fn kind(name: &str, mime: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "pdf" => "pdf",
        "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "pages" => "doc",
        "xls" | "xlsx" | "xlsm" | "ods" | "csv" | "tsv" | "numbers" => "sheet",
        "ppt" | "pptx" | "odp" | "key" => "slides",
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" => "zip",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "tif" | "tiff" | "bmp" | "svg" => "image",
        _ if mime.starts_with("image/") => "image",
        _ if mime == "application/pdf" => "pdf",
        _ => "other",
    }
}

struct Link {
    id: String,
    url: String,
    name: String,
    kind: &'static str,
}

/// Links to files in Google Drive. Kite can't ask Drive about them, so the name is the link's own text.
fn drive_links(mail: &Mail) -> Vec<Link> {
    let Some(html) = &mail.html else {
        return mail.text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | ')')).filter_map(|word| drive_link(word, "")).collect();
    };
    if !html.contains("drive.google.com") && !html.contains("docs.google.com") {
        return vec![];
    }
    let lower = html.to_ascii_lowercase();
    let mut found = vec![];
    let mut at = 0;
    while let Some(start) = lower[at..].find("<a ").map(|i| at + i) {
        let Some(head) = lower[start..].find('>').map(|i| start + i) else { break };
        let end = lower[head..].find("</a").map_or(html.len(), |i| head + i);
        let tag = &html[start..head];
        let href = lower[start..head].find("href=").and_then(|i| {
            let value = &tag[i + 5..];
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            value[1..].split(quote).next()
        });
        found.extend(href.and_then(|href| drive_link(&unescape(href), &html_to_text(&html[head + 1..end]))));
        at = end;
    }
    found
}

fn drive_link(address: &str, text: &str) -> Option<Link> {
    let url = url::Url::parse(address).ok().filter(|u| u.scheme() == "https")?;
    let parts: Vec<&str> = url.path_segments()?.collect();
    // Links in Workspace carry "/a/company.com" or "/u/0" first.
    let after = |word: &str| parts.iter().position(|p| *p == word).and_then(|i| parts.get(i + 1)).map(|id| id.to_string());
    let has = |word: &str| parts.contains(&word);
    let (id, kind, plain) = match url.host_str()? {
        "docs.google.com" => {
            let (kind, plain) = if has("document") {
                ("doc", "Google Doc")
            } else if has("spreadsheets") {
                ("sheet", "Google Sheet")
            } else if has("presentation") {
                ("slides", "Google Slides")
            } else {
                return None;
            };
            (after("d")?, kind, plain)
        }
        "drive.google.com" => {
            let query = || url.query_pairs().find(|(k, _)| k == "id").map(|(_, v)| v.to_string());
            (after("d").or_else(|| after("folders")).or_else(query)?, "other", "Drive file")
        }
        _ => return None,
    };
    let text = text.trim();
    let name = if text.is_empty() || text.starts_with("http") { plain.to_string() } else { text.chars().take(120).collect() };
    let kind = if kind == "other" { self::kind(&name, "") } else { kind };
    Some(Link { id, url: url.into(), name, kind })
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
        assert_eq!(drive_links(&plain)[0].name, "Google Doc");
    }

    #[test]
    fn only_undecided_pictures_need_asking() {
        let old = |name: &str, mime: &str, size| Mail { files: vec![File { inline: None, ..file(name, mime, size) }], ..Mail::default() };
        assert!(unsure(&old("photo.jpg", "image/jpeg", 90_000)));
        assert!(!unsure(&old("image001.png", "image/png", 900)) && !unsure(&old("a.pdf", "application/pdf", 900)));
    }
}
