//! Finds the links in an email that are really something else: a shared file or a video meeting.
//! Only the address is looked at. Kite never asks these services about them.

use crate::mail::{html_to_text, unescape, Mail};
use std::collections::HashSet;
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The same for every address of one file or meeting. Never has a space in it.
    pub id: String,
    pub url: String,
    pub name: String,
    pub kind: &'static str,
    /// Where a shared file is, or the number of a meeting.
    pub note: String,
}

/// What an address is, and what the link says as HTML.
type Known<'a> = &'a dyn Fn(&Url, &str) -> Option<Link>;

/// Without one of these, an email has nothing to find. Looking for them is much faster than reading its links.
const FILE_HOSTS: [&str; 6] = ["drive.google.com", "docs.google.com", "dropbox.com", "sharepoint.com", "1drv.ms", "onedrive.live.com"];
const MEETING_HOSTS: [&str; 5] = ["zoom.us", "zoomgov.com", "teams.microsoft.com", "teams.live.com", "meet.google.com"];

/// Files in Google Drive, Dropbox, SharePoint and OneDrive.
pub fn shared_files(mail: &Mail) -> Vec<Link> {
    find(mail, &FILE_HOSTS, &shared_file)
}

pub fn meetings(mail: &Mail) -> Vec<Link> {
    find(mail, &MEETING_HOSTS, &|url, _| meeting(url))
}

/// The first meeting in plain text, such as a calendar event's notes.
pub fn meeting_in(text: &str) -> Option<Link> {
    addresses(text).find_map(|word| recognise(word, "", &|url, _| meeting(url)))
}

fn find(mail: &Mail, hosts: &[&str], known: Known) -> Vec<Link> {
    let worth = |text: &str| hosts.iter().any(|h| text.contains(h));
    let mut found = vec![];
    match mail.html.as_deref() {
        Some(html) if worth(html) => {
            // Some addresses are only written out. The words of a link don't count: they are often a shortened address.
            let mut at = 0;
            for (href, inside) in anchors(html) {
                let start = inside.as_ptr() as usize - html.as_ptr() as usize;
                found.extend(written_out(&html[at..start]).filter_map(|word| recognise(&word, "", known)));
                found.extend(recognise(&unescape(href), inside, known));
                at = start + inside.len();
            }
            found.extend(written_out(&html[at..]).filter_map(|word| recognise(&word, "", known)));
        }
        None if worth(&mail.text) => found.extend(addresses(&mail.text).filter_map(|word| recognise(word, "", known))),
        _ => {}
    }
    let mut seen = HashSet::new();
    found.retain(|link| seen.insert(link.id.clone()));
    found
}

fn addresses(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '(' | ')' | '[' | ']'))
        .filter(|word| !word.ends_with('…'))
        .filter_map(|word| word.find("https://").map(|at| word[at..].trim_end_matches(['.', ',', ';', '!', '\''])))
}

/// The addresses in a page's words, without those inside its tags. Long conversations have megabytes of page, so nothing is converted.
fn written_out(html: &str) -> impl Iterator<Item = String> + '_ {
    html.match_indices("https://").filter_map(|(at, _)| {
        let in_tag = html[..at].rfind(['<', '>']).is_some_and(|i| html.as_bytes()[i] == b'<');
        let end = html[at..].find(['<', '"', '\'']).map_or(html.len(), |i| at + i);
        if in_tag { None } else { addresses(&unescape(&html[at..end])).next().map(String::from) }
    })
}

/// The address and the inside of every `<a href>`.
pub(crate) fn anchors(html: &str) -> impl Iterator<Item = (&str, &str)> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    std::iter::from_fn(move || loop {
        // Outlook puts a line break after the "a".
        let start = at + lower[at..].find("<a")?;
        at = start + 2;
        if !lower[at..].starts_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let head = start + lower[start..].find('>')?;
        let end = lower[head..].find("</a").map_or(html.len(), |i| head + i);
        at = end;
        let href = lower[start..head].find("href=").and_then(|i| {
            let value = &html[start + i + 5..head];
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            value[1..].split(quote).next()
        });
        if let Some(href) = href {
            return Some((href, &html[head + 1..end]));
        }
    })
}

fn recognise(address: &str, text: &str, known: Known) -> Option<Link> {
    let url = secure(address)?;
    let inner = wrapped(&url);
    let mut link = known(inner.as_ref().unwrap_or(&url), text)?;
    // Opening it still goes through the check the company put around it.
    link.url = url.into();
    Some(link)
}

pub(crate) fn secure(address: &str) -> Option<Url> {
    Url::parse(address.trim()).ok().filter(|u| u.scheme() == "https")
}

/// What Outlook's Safe Links and Google's redirects lead to.
pub(crate) fn wrapped(url: &Url) -> Option<Url> {
    let host = url.host_str()?;
    let name = if host.ends_with(".safelinks.protection.outlook.com") {
        "url"
    } else if host == "www.google.com" && url.path() == "/url" {
        "q"
    } else {
        return None;
    };
    secure(&query(url, name)?)
}

fn query(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

/// `host` itself or anything under it, so `zoom.us.evil.test` isn't Zoom.
fn within(host: &str, parent: &str) -> bool {
    host.strip_suffix(parent).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn decoded(part: &str) -> String {
    let form = part.replace('+', "%2B");
    url::form_urlencoded::parse(format!("x={form}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default()
}

fn shared_file(url: &Url, inside: &str) -> Option<Link> {
    let host = url.host_str()?;
    let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
    let (id, kind, plain, note) = match host {
        "docs.google.com" | "drive.google.com" => google(url, &parts)?,
        _ if within(host, "dropbox.com") => dropbox(&parts)?,
        _ if within(host, "sharepoint.com") || host == "1drv.ms" || host == "onedrive.live.com" => microsoft(url, host, &parts)?,
        _ => return None,
    };
    let text = html_to_text(inside);
    let text = text.trim();
    let said = !text.is_empty() && !text.starts_with("http");
    let name: String = if said { text } else { &plain }.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
    // "Open" and "View" are buttons. The address may know the file's real name.
    let button = ["open", "view", "here", "download", "link", "click here", "open file", "view file", "this link", "go to file"].contains(&name.to_lowercase().as_str());
    let name = if button { plain } else { name };
    let kind = if kind == "other" { crate::attachments::kind(&name, "") } else { kind };
    Some(Link { id, url: String::new(), name, kind, note: note.into() })
}

type Shared = (String, &'static str, String, &'static str);

fn google(url: &Url, parts: &[&str]) -> Option<Shared> {
    // Links in Workspace carry "/a/company.com" or "/u/0" first.
    let after = |word: &str| parts.iter().position(|p| *p == word).and_then(|i| parts.get(i + 1)).map(|id| id.to_string());
    let has = |word: &str| parts.contains(&word);
    let (id, kind, plain) = if url.host_str() == Some("docs.google.com") {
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
    } else if let Some(folder) = after("folders") {
        (folder, "folder", "Drive folder")
    } else {
        (after("d").or_else(|| query(url, "id"))?, "other", "Drive file")
    };
    let id = id.split_whitespace().collect();
    Some((id, kind, plain.into(), "Google Drive"))
}

fn dropbox(parts: &[&str]) -> Option<Shared> {
    let (id, name, folder) = match parts {
        ["scl", "fi", id, name, ..] | ["s", id, name, ..] => (id, Some(name), false),
        ["scl", "fi", id] | ["s", id] | ["t", id] => (id, None, false),
        ["scl", "fo", id, ..] | ["sh", id, ..] => (id, None, true),
        _ => return None,
    };
    let kind = if folder { "folder" } else { "other" };
    let plain = name.map(|n| decoded(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| if folder { "Dropbox folder" } else { "Dropbox file" }.into());
    Some((format!("dropbox:{id}"), kind, plain, "Dropbox"))
}

fn microsoft(url: &Url, host: &str, parts: &[&str]) -> Option<Shared> {
    // Someone's own files are on "company-my.sharepoint.com".
    let note = if within(host, "sharepoint.com") && !host.ends_with("-my.sharepoint.com") { "SharePoint" } else { "OneDrive" };
    // The first part says what a sharing link is for: ":w:" on SharePoint, and "w" on 1drv.ms.
    let letter = match parts {
        [first, _, ..] if first.len() == 3 && first.starts_with(':') && first.ends_with(':') => Some(&first[1..2]),
        [first, _, ..] if host == "1drv.ms" && first.len() == 1 => Some(*first),
        _ => None,
    };
    let last = parts.last().map(|p| decoded(p)).unwrap_or_default();
    let file = query(url, "file").or_else(|| Some(last).filter(|n| crate::attachments::kind(n, "") != "other"));
    let same = query(url, "sourcedoc").or_else(|| query(url, "resid")).or_else(|| query(url, "id")).filter(|id| !id.is_empty());
    if letter.is_none() && file.is_none() && !(host == "onedrive.live.com" && same.is_some()) && host != "1drv.ms" {
        // A site or a page, not a file.
        return None;
    }
    let (kind, plain) = match letter {
        Some("w") => ("doc", "Word document"),
        Some("x") => ("sheet", "Excel workbook"),
        Some("p") => ("slides", "PowerPoint presentation"),
        Some("b") => ("pdf", "PDF"),
        Some("t") => ("doc", "Text file"),
        Some("o") => ("doc", "OneNote notebook"),
        Some("i") => ("image", "Picture"),
        Some("f") => ("folder", "Folder"),
        _ => ("other", "File"),
    };
    let id = same.unwrap_or_else(|| url.path().into()).to_lowercase();
    let plain = file.unwrap_or_else(|| if plain == "File" { format!("{note} file") } else { plain.into() });
    Some((format!("microsoft:{host}:{}", id.split_whitespace().collect::<String>()), kind, plain, note))
}

fn meeting(url: &Url) -> Option<Link> {
    let host = url.host_str()?;
    let parts: Vec<&str> = url.path_segments()?.filter(|p| !p.is_empty()).collect();
    let digits = |s: &str| (9..=13).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let (id, kind, name, note) = if within(host, "zoom.us") || within(host, "zoomgov.com") {
        let number = match parts[..] {
            ["j" | "w", id, ..] | ["wc", "join", id, ..] | ["wc", id, "join", ..] if digits(id) => id,
            ["my", room] => return Some(made(format!("zoom:{room}"), "zoom", "Zoom meeting", format!("{room}'s room"))),
            _ => return None,
        };
        (format!("zoom:{number}"), "zoom", if parts[0] == "w" { "Zoom webinar" } else { "Zoom meeting" }, grouped(number))
    } else if host == "teams.microsoft.com" || host == "teams.live.com" {
        match parts[..] {
            ["l", "meetup-join", id, ..] => (format!("teams:{}", decoded(id).to_lowercase()), "teams", "Teams meeting", String::new()),
            ["meet", id, ..] if id.bytes().all(|b| b.is_ascii_digit()) => (format!("teams:{id}"), "teams", "Teams meeting", grouped(id)),
            _ => return None,
        }
    } else if host == "meet.google.com" {
        let code = match parts[..] {
            [code] | ["lookup", code] => code,
            _ => return None,
        };
        // Other pages there, such as "/landing", aren't meetings.
        let real = parts[0] == "lookup" || (code.split('-').map(str::len).eq([3, 4, 3]) && code.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'));
        if !real {
            return None;
        }
        (format!("meet:{}", code.to_lowercase()), "meet", "Google Meet", code.to_lowercase())
    } else {
        return None;
    };
    Some(made(id, kind, name, note))
}

fn made(id: String, kind: &'static str, name: &str, note: String) -> Link {
    Link { id: id.split_whitespace().collect(), url: String::new(), name: name.into(), kind, note }
}

/// `845 1234 5678`, the way the services write these.
fn grouped(number: &str) -> String {
    let middle = if number.len() < 11 { 6 } else { 7 };
    match (number.get(..3), number.get(3..middle), number.get(middle..)) {
        (Some(a), Some(b), Some(c)) if !c.is_empty() => format!("{a} {b} {c}"),
        _ => number.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(html: &str) -> Mail {
        Mail { html: Some(html.into()), text: html_to_text(html), ..Mail::default() }
    }

    #[test]
    fn shared_files_have_a_name_a_kind_and_a_place() {
        let of = |address: &str, text: &str| shared_files(&html(&format!("<a href=\"{address}\">{text}</a>"))).pop().map(|l| (l.name, l.kind, l.note));
        let is = |name: &str, kind, note: &str| Some((name.to_string(), kind, note.to_string()));
        for (address, text, expected) in [
            ("https://www.dropbox.com/scl/fi/ab12/Floor%20plan.pdf?rlkey=x&amp;dl=0", "https://www.dropbox.com/…", is("Floor plan.pdf", "pdf", "Dropbox")),
            ("https://www.dropbox.com/s/ab12/costs.xlsx?dl=0", "View", is("costs.xlsx", "sheet", "Dropbox")),
            ("https://www.dropbox.com/scl/fo/ab12/h?dl=0", "Site photos", is("Site photos", "folder", "Dropbox")),
            ("https://acme.sharepoint.com/:x:/r/sites/ops/Shared%20Documents/Costs.xlsx?d=w1", "", is("Costs.xlsx", "sheet", "SharePoint")),
            ("https://acme-my.sharepoint.com/:w:/g/personal/ann_acme_com/EaB3?e=x", "Contract", is("Contract", "doc", "OneDrive")),
            ("https://acme.sharepoint.com/sites/ops/_layouts/15/Doc.aspx?sourcedoc=%7B1%7D&amp;file=Deck.pptx&amp;action=edit", "", is("Deck.pptx", "slides", "SharePoint")),
            ("https://1drv.ms/f/s!Ab", "Photos", is("Photos", "folder", "OneDrive")),
            ("https://drive.google.com/drive/folders/F1", "", is("Drive folder", "folder", "Google Drive")),
            // Not files, or not these services.
            ("https://acme.sharepoint.com/sites/ops", "Our site", None),
            ("https://acme.sharepoint.com/sites/ops/SitePages/Home.aspx", "Home", None),
            ("https://www.dropbox.com/login", "Log in", None),
            ("https://dropbox.com.evil.test/s/ab/x.pdf", "x", None),
            ("https://evilsharepoint.com/:w:/g/x", "x", None),
            ("http://www.dropbox.com/s/ab/x.pdf", "x", None),
        ] {
            assert_eq!(of(address, text), expected, "{address}");
        }
    }

    #[test]
    fn a_link_is_found_once_however_it_is_written() {
        let safe = "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Facme.zoom.us%2Fj%2F84512345678%3Fpwd%3Dx&amp;data=05";
        let mail = html(&format!("<p>Join <a\nhref=\"{safe}\">here</a> or https://us02web.zoom.us/j/84512345678.</p><abbr>no</abbr>"));
        let found = meetings(&mail);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].name.as_str(), found[0].note.as_str()), ("Zoom meeting", "845 1234 5678"));
        assert!(found[0].url.starts_with("https://eur01.safelinks"), "the company's check stays in place");
    }

    #[test]
    fn a_shortened_address_is_not_another_file() {
        let link = "<a href=\"https://acme.sharepoint.com/:x:/r/sites/ops/Costs.xlsx?d=1\">https://acme.sharepoint.com/:x:/r/sites/ops/…</a>";
        let found = shared_files(&html(&format!("<p>é {link} and https://www.dropbox.com/s/ab/plan.pdf</p>")));
        assert_eq!(found.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Costs.xlsx", "plan.pdf"]);
    }

    #[test]
    fn meetings_are_told_from_other_pages() {
        let of = |address: &str| meeting_in(&format!("Join: {address}, thanks")).map(|l| (l.kind, l.note));
        let is = |kind, note: &str| Some((kind, note.to_string()));
        for (address, expected) in [
            ("https://zoom.us/j/1234567890?pwd=x", is("zoom", "123 456 7890")),
            ("https://acme.zoom.us/my/ann", is("zoom", "ann's room")),
            ("https://teams.microsoft.com/l/meetup-join/19%3ameeting_X%40thread.v2/0?context=y", is("teams", "")),
            ("https://teams.microsoft.com/meet/23456789012?p=z", is("teams", "234 5678 9012")),
            ("https://meet.google.com/abc-defg-hij", is("meet", "abc-defg-hij")),
            ("https://meet.google.com/landing", None),
            ("https://zoom.us/pricing", None),
            ("https://zoom.us.evil.test/j/1234567890", None),
            ("https://teams.microsoft.com/l/channel/19%3ax", None),
        ] {
            assert_eq!(of(address), expected, "{address}");
        }
    }

    #[test]
    fn odd_pages_do_no_harm() {
        for page in ["<a href=\"https://zoom.us/j/", "<a href=https://zoom.us/j/1234567890>x</a>", "<a", "zoom.us <a >é</a><a href='é", "<a href=\"https://zoom.us/wc\">x</a>"] {
            meetings(&html(page));
        }
        assert_eq!(meetings(&html("<a href=https://zoom.us/j/1234567890>https://zoom.us/j/1234567890</a>")).len(), 1);
    }
}
