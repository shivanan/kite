//! Turns untrusted email HTML into a page for the sandboxed reader frame.
//!
//! Three independent layers: this sanitiser, the page's content security policy,
//! and the frame's sandbox (no scripts, no access to Kite).

use crate::attachments::Listed;
use crate::codes::{self, Found, What};
use crate::gmail::Message;
use crate::mail::{addresses, html_to_text, File, Mail};
use crate::store::StoredMail;
use crate::{compose, dates, people, quotes};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

const STYLE: &str = concat!(include_str!("../../../ui/tokens.css"), include_str!("reader.css"));

/// What a conversation's page shows besides its emails.
#[derive(Default)]
pub struct View<'a> {
    /// Your own addresses.
    pub me: &'a [String],
    pub files: &'a [Listed],
    pub show_images: bool,
    /// Links to this address are Kite's own buttons. It holds a secret, so no email can make one.
    pub actions: &'a str,
    /// A paperclip, as a `data:` address.
    pub clip: &'a str,
    pub now: i64,
    /// The code or link in one of the emails, by position.
    pub code: Option<&'a (usize, Found)>,
}

/// The app answers these addresses, so a conversation can show before its images arrive.
pub const IMAGE_SCHEME: &str = "kite-image";
/// Embedded images above this size are left out.
const MAX_IMAGE: i64 = 10_000_000;

/// Whether the email shows this file inside its text, rather than as an attachment.
pub fn is_embedded(mail: &Mail, file: &File) -> bool {
    let shown = |id: &String| mail.html.as_ref().is_some_and(|html| html.contains(&cid(id)));
    is_image(file) && file.content_id.as_ref().is_some_and(shown)
}

/// Whether Kite may show this file as a picture.
pub fn is_image(file: &File) -> bool {
    file.mime.starts_with("image/") && file.size <= MAX_IMAGE
}

fn cid(id: &str) -> String {
    format!("cid:{}", id.replace('&', "&amp;"))
}

/// Content ID to image address, for each message. Replies repeat the same logos,
/// so identical files share one address and are fetched once.
fn embedded(messages: &[StoredMail]) -> Vec<Vec<(String, String)>> {
    let mut first: HashMap<(&str, &str, i64), i64> = HashMap::new();
    messages
        .iter()
        .map(|m| {
            let mut found = vec![];
            for (file, id) in m.mail.files.iter().zip(&m.file_ids).filter(|(f, _)| is_embedded(&m.mail, f)) {
                let id = first.entry((&file.name, &file.mime, file.size)).or_insert(*id);
                found.push((cid(file.content_id.as_deref().unwrap_or_default()), format!("{IMAGE_SCHEME}://localhost/{id}")));
            }
            found
        })
        .collect()
}

/// A page showing a conversation, oldest first, with every email open.
pub fn thread_page(messages: &[StoredMail], view: &View) -> String {
    let mut cards = in_parallel(messages, |i, images| card(i, &messages[i], view, images));
    // The last email gets a screen to itself, so that it can scroll to the top too.
    if let Some(last) = cards.last_mut().filter(|_| messages.len() > 1) {
        *last = format!("<div class=\"kite-last\">{last}</div>");
    }
    page(&format!("<main>{}</main><i id=\"kite-end\"></i>", cards.concat()), view.show_images, view.clip, "")
}

/// The quoted email folded away in message `i`. It isn't in the page, because in a long conversation
/// these are nearly all of it: every reply carries all the earlier ones.
pub fn quote(messages: &[StoredMail], i: usize) -> Option<String> {
    body(i, &messages.get(i)?.mail, &embedded(messages)[i], true).1
}

/// What you typed, as `searchable` text would have it.
pub fn plain(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The words in each message's folded quote, for counting matches.
pub fn quote_texts(messages: &[StoredMail]) -> Vec<String> {
    in_parallel(messages, |i, images| body(i, &messages[i].mail, images, true).1.map(|q| searchable(&q)).unwrap_or_default())
}

/// Lower case, with single spaces.
pub fn searchable(html: &str) -> String {
    html_to_text(html).to_lowercase()
}

/// The folded quotes that contain `words`, by position.
pub fn quotes_with(messages: &[StoredMail], words: &str) -> Vec<(usize, String)> {
    let words = plain(words);
    let quotes = in_parallel(messages, |i, images| {
        let quote = body(i, &messages[i].mail, images, true).1.unwrap_or_default();
        if searchable(&quote).contains(&words) { quote } else { String::new() }
    });
    quotes.into_iter().enumerate().filter(|(_, quote)| !quote.is_empty()).collect()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Such as "7 emails · 8 attachments · 5 people".
pub fn counts(messages: &[StoredMail], files: &[Listed]) -> String {
    let files = files.iter().filter(|f| !f.hidden).count();
    let mut counts = vec![plural(messages.len(), "email", "emails")];
    if files > 0 {
        counts.push(plural(files, "attachment", "attachments"));
    }
    counts.push(plural(people::count(messages), "person", "people"));
    counts.join(" · ")
}

/// The same emails for paper: always light, with nothing folded.
pub fn print_page(messages: &[StoredMail], show_images: bool) -> String {
    let parts = in_parallel(messages, |i, images| {
        let m = &messages[i].mail;
        format!("<section><p class=\"kite-print\"><b>{}</b> &lt;{}&gt;<br>To: {}<br>{}<br><b>{}</b></p>{}</section>",
            text(&m.from_name), text(&m.from_addr), text(&m.to), dates::full(m.date), text(&m.subject), body(i, m, images, false).0)
    });
    page(&parts.concat(), show_images, "", " data-theme=\"light\"")
}

/// The signature and quoted email below a draft, or a draft that isn't open.
pub fn preview_page(html: &str) -> String {
    let mail = Mail { html: Some(html.into()), ..Mail::default() };
    let html = body(0, &mail, &[], false).0;
    // Pictures you put in the text yourself. The others belong to the quoted email.
    let mut parts = html.split("src=\"cid:");
    let mut shown = parts.next().unwrap_or_default().to_string();
    for part in parts {
        shown += &match part.split_once('"').and_then(|(id, rest)| Some((id.strip_suffix(compose::PICTURE)?, rest))) {
            Some((name, rest)) => format!("src=\"{IMAGE_SCHEME}://localhost/outgoing/{name}\"{rest}"),
            None => format!("src=\"cid:{part}"),
        };
    }
    page(&format!("<div class=\"kite-preview\">{shown}</div>"), false, "", "")
}

fn text(s: &str) -> String {
    ammonia::clean_text(s)
}

/// Runs `part` for every message and returns the results in order.
fn in_parallel(messages: &[StoredMail], part: impl Fn(usize, &[(String, String)]) -> String + Sync) -> Vec<String> {
    let images = embedded(messages);
    // Cleaning is slow and long conversations quote themselves over and over, so share it out.
    // Workers take the newest first, because those are the longest.
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(messages.len());
    let mut parts: Vec<(usize, String)> = std::thread::scope(|scope| {
        let work = || {
            let mut done = vec![];
            while let Some(i) = messages.len().checked_sub(1 + next.fetch_add(1, Ordering::Relaxed)) {
                done.push((i, part(i, &images[i])));
            }
            done
        };
        let helpers: Vec<_> = (1..workers).map(|_| scope.spawn(work)).collect();
        let mut all = work();
        for helper in helpers {
            all.extend(helper.join().expect("cleaning an email never panics"));
        }
        all
    });
    parts.sort_by_key(|(i, _)| *i);
    parts.into_iter().map(|(_, html)| html).collect()
}

fn card(i: usize, m: &StoredMail, view: &View, images: &[(String, String)]) -> String {
    let mail = &m.mail;
    let files: Vec<(usize, &Listed)> = view.files.iter().enumerate().filter(|(_, f)| f.message == i && !f.hidden).collect();
    let pills: String = files.iter().map(|(n, f)| format!(
        "<a class=\"k-file-pill\" target=\"_top\" href=\"{}file/{n}\" title=\"{}\"><i class=\"k-file-dot k-dot-{}\"></i><span>{}</span><small>{}</small></a>",
        view.actions, if f.url.is_some() { "Open in the browser" } else { "Quick Look" }, tone_of_kind(f.kind), text(&f.name),
        f.size.map(size).unwrap_or_default())).collect();
    let pills = if pills.is_empty() { pills } else { format!("<div class=\"k-card-files\">{pills}</div>") };
    let count = if files.is_empty() { String::new() } else { format!("<span class=\"k-card-att\"><i class=\"kite-clip\"></i>{}</span>", files.len()) };
    let mut shown = body(i, mail, images, true).0;
    if let Some((_, found)) = view.code.filter(|(at, _)| *at == i) {
        if let What::Code { written, .. } = &found.what {
            shown = codes::highlight(&shown, written);
        }
        shown = format!("{}<details class=\"kite-original\" open><summary>Original email</summary>{shown}</details>", code_panel(found, view.actions));
    }
    format!(
        "<details class=\"k-card\" open><summary class=\"k-card-head\"><span class=\"k-avatar k-tone-{}\" aria-hidden=\"true\">{}</span>\
         <a class=\"k-card-who\" target=\"_top\" draggable=\"false\" href=\"{}details/{i}\" title=\"Show or hide details\"><b title=\"{}\">{}</b><span class=\"k-card-to\">to {}</span></a>\
         <span class=\"k-card-snip\">{}</span>{count}<span class=\"k-card-hits\"></span><time title=\"{}\">{}</time></summary>\
         <dl class=\"kite-head\">{}</dl><div class=\"k-card-body\">{}</div>{pills}</details>",
        people::sender_tone(mail, view.me), text(&people::initials(&mail.from_name)), view.actions, text(&mail.from_addr), text(&mail.from_name),
        text(&people::recipients(&mail.to, view.me)), text(&mail.snippet), dates::full(mail.date), dates::day_and_time(mail.date, view.now),
        details(mail, None), shown)
}

/// The code or link in an email, ready to use. Kite fills in how long it still works.
fn code_panel(found: &Found, actions: &str) -> String {
    let button = |action: &str, class: &str, name: &str| format!("<a class=\"{class}\" target=\"_top\" draggable=\"false\" href=\"{actions}code/{action}\">{name}</a>");
    let mut label = found.name.to_string();
    label[..1].make_ascii_uppercase();
    let (main, buttons, check) = match &found.what {
        What::Code { value, .. } => {
            let spoken = value.chars().map(String::from).collect::<Vec<_>>().join(" ");
            let cells: String = parts(value).iter().map(|part| format!("<span>{}</span>", part.chars().map(|c| format!("<b>{c}</b>")).collect::<String>())).collect();
            let keys = "<span class=\"kite-keys\"><kbd>⇧</kbd><kbd>⌘</kbd><kbd>C</kbd></span>";
            (format!("<div class=\"kite-digits\" role=\"img\" aria-label=\"Code {spoken}\">{cells}</div>"),
                button("copy", "kite-do", &format!("<span class=\"kite-copy\">Copy code</span>{keys}")), String::new())
        }
        What::Link { title, site, own, .. } => {
            let check = if *own { format!("<span class=\"kite-good\">✓ Opens {}, which matches the sender</span>", text(site)) } else { format!("<span class=\"kite-bad\">Opens {}, which isn't the sender's own site</span>", text(site)) };
            (format!("<div class=\"kite-link-title\">{}</div>", text(title)), button("open", "kite-do", "Open link") + &button("copy", "kite-quiet", "<span class=\"kite-copy\">Copy link</span>"), check)
        }
    };
    let sender = match found.verified.as_deref() {
        Some("") => "<span class=\"kite-bad\">Gmail couldn't confirm who sent this</span>".into(),
        Some(domain) => format!("<span class=\"kite-good\">✓ Verified sender: {}</span>", text(domain)),
        None => String::new(),
    };
    let origin = if found.origin.is_empty() { String::new() } else { format!("<span>Requested from {}</span>", text(&found.origin)) };
    format!(
        "<section class=\"kite-code-panel\" aria-label=\"{label}\"><div class=\"kite-code-top\"><span>{label}</span><span class=\"kite-left\"></span></div>{main}\
         <div class=\"kite-code-do\">{buttons}{}<span class=\"kite-code-note\"></span></div><div class=\"kite-code-about\">{check}{sender}{origin}{}</div></section>",
        button("done", "kite-quiet", "Done, archive it"), button("help", "kite-bad", "Didn't request this?"))
}

/// A code in the groups that are easy to read: `482 913`.
fn parts(code: &str) -> Vec<&str> {
    match code.split_once('-') {
        Some((a, b)) => vec![a, b],
        None if matches!(code.len(), 6 | 8) => vec![&code[..code.len() / 2], &code[code.len() / 2..]],
        None => vec![code],
    }
}

/// Who an email is from and to, when, and its subject. Kite stores To and Cc together; Gmail's `headers` tell them apart.
pub fn details(mail: &Mail, headers: Option<&Message>) -> String {
    let header = |name| headers.and_then(|h| h.header(name)).unwrap_or_default().to_string();
    let from = format!("{} <{}>", mail.from_name, mail.from_addr);
    let (to, cc) = if headers.is_some() { (header("To"), header("Cc")) } else { (mail.to.clone(), String::new()) };
    let to_label = if headers.is_none() && addresses(&to).len() > 1 { "To, Cc" } else { "To" };
    let rows = [
        ("From", from), ("Sent by", header("Sender")), ("Reply to", if headers.is_some() { header("Reply-To") } else { mail.headers.reply_to.clone() }),
        (to_label, to), ("Cc", cc), ("Bcc", header("Bcc")), ("Date", dates::full(mail.date)), ("Subject", mail.subject.clone()), ("List", header("List-ID")),
    ];
    rows.iter().filter(|(_, value)| !value.trim().is_empty()).map(|(name, value)| {
        let class = if ["To", "To, Cc", "Cc", "Bcc"].contains(name) { " class=\"kite-to\"" } else { "" };
        format!("<dt>{name}</dt><dd{class}>{}</dd>", text(value))
    }).collect()
}

/// An email's raw source as a page of plain text.
pub fn source_page(raw: &[u8]) -> String {
    let source = String::from_utf8_lossy(raw).replace('&', "&amp;").replace('<', "&lt;");
    // In pieces, so that WebKit only lays out what you're looking at: attachments make this many megabytes.
    let (mut pieces, mut piece, mut lines) = (String::new(), String::new(), 0);
    for line in source.lines() {
        if lines > 0 {
            piece.push('\n');
        }
        piece.push_str(line);
        lines += 1;
        // An empty last line would be lost.
        if lines >= 200 && !line.is_empty() {
            pieces += &format!("<div>{piece}</div>");
            (piece, lines) = (String::new(), 0);
        }
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\
         <style>{STYLE}</style></head><body class=\"kite-source\">{pieces}<div>{piece}</div></body></html>")
}

/// An email's text, and the quoted email left out of it if it should `fold`.
fn body(i: usize, mail: &Mail, images: &[(String, String)], fold: bool) -> (String, Option<String>) {
    let forwarded = quotes::is_forward(&mail.subject);
    match &mail.html {
        Some(html) => {
            let html = sanitise(html, i, images);
            // Text that picks its own colours was made for white paper.
            let paper = |html: &str| if has_colours(html) { " data-theme=\"light\"" } else { "" };
            match quotes::split(&html).filter(|_| fold && !forwarded) {
                Some((before, quote, after)) => {
                    let own = if has_colours(before) { before } else { after };
                    (format!("<div class=\"kite-mail kite-paper\" id=\"kite-{i}\"{}>{before}{}{after}</div>", paper(own), quotes::folded(i)),
                        Some(format!("<div class=\"kite-paper\"{}>{quote}</div>", paper(quote))))
                }
                None => (format!("<div class=\"kite-mail kite-paper\" id=\"kite-{i}\"{}>{html}</div>", paper(&html)), None),
            }
        }
        None => {
            let escaped = |s: &str| text(s).replace("&#32;", " ").replace("&#10;", "\n");
            let (own, quoted) = if fold && !forwarded { quotes::split_text(&mail.text) } else { (mail.text.as_str(), "") };
            let (place, quote) = if quoted.is_empty() { (String::new(), None) } else { (quotes::folded(i), Some(escaped(quoted))) };
            (format!("<div class=\"kite-mail kite-text\" id=\"kite-{i}\">{}{place}</div>", escaped(own)), quote)
        }
    }
}

fn has_colours(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    ["color:", "color=", "background:", "background-color", "color :"].iter().any(|s| html.contains(s))
}

fn tone_of_kind(kind: &str) -> &'static str {
    match kind {
        "pdf" => "rose",
        "image" | "event" => "sky",
        "doc" => "lilac",
        "sheet" => "mint",
        "slides" => "peach",
        _ => "butter",
    }
}

fn size(bytes: i64) -> String {
    if bytes < 1_000_000 { format!("{} KB", (bytes + 999) / 1000) } else { format!("{:.1} MB", bytes as f64 / 1e6) }
}

fn page(body: &str, show_images: bool, clip: &str, theme: &str) -> String {
    let images = if show_images { "https: http:" } else { "" };
    format!(
        "<!doctype html><html{theme}><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {IMAGE_SCHEME}: data: {images}; style-src 'unsafe-inline'\">\
         <style>:root{{--clip:url({clip})}}{STYLE}</style></head><body>{body}</body></html>")
}

/// Whether showing this email fully would contact another computer.
pub fn has_remote_images(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    ["src=\"http", "src='http", "src=http", "src=\"//", "url(", "background=\"http"].iter().any(|s| html.contains(s))
}

/// Cleans HTML that will be sent: what you typed or pasted, your signature, or the email you're quoting.
pub fn clean_outgoing(html: &str) -> String {
    ammonia::Builder::default()
        .url_schemes(HashSet::from(["http", "https", "mailto", "cid"]))
        .add_generic_attributes(["style", "align", "valign", "bgcolor", "width", "height"])
        .add_tag_attributes("div", ["class"])
        .add_clean_content_tags(["title"])
        .add_tags(["font"])
        .add_tag_attributes("font", ["color", "face", "size"])
        .add_tag_attributes("table", ["cellpadding", "cellspacing", "border"])
        .link_rel(None)
        .clean(html)
        .to_string()
}

fn sanitise(untrusted: &str, number: usize, images: &[(String, String)]) -> String {
    let mut html = ammonia::Builder::default()
        .url_schemes(HashSet::from(["http", "https", "mailto", "cid"]))
        .add_generic_attributes(["style", "class", "id", "align", "valign", "bgcolor", "width", "height"])
        // The policy stops styles from loading anything, and the scope below keeps them to their own message.
        .rm_clean_content_tags(["style"])
        .add_clean_content_tags(["title"])
        .add_tags(["style", "font"])
        .add_tag_attributes("font", ["color", "face", "size"])
        .add_tag_attributes("table", ["cellpadding", "cellspacing", "border"])
        // Marks the quoted email in Apple Mail and others.
        .add_tag_attributes("blockquote", ["type"])
        // Lets the app see link clicks and open them in the browser.
        .set_tag_attribute_value("a", "target", "_top")
        .clean(untrusted)
        .to_string();
    html = html.replace("<style>", &format!("<style>@scope(#kite-{number}){{")).replace("</style>", "}</style>");
    for (cid, address) in images {
        html = html.replace(&format!("src=\"{cid}\""), &format!("src=\"{address}\""));
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(html: &str) -> String {
        sanitise(html, 0, &[])
    }

    #[test]
    fn active_content_is_removed() {
        let html = clean(
            r#"<p onclick="x()">Hi</p><script>evil()</script><img src=x onerror="evil()">
               <iframe src="https://evil.test"></iframe><form action="https://evil.test"><input></form>
               <meta http-equiv="refresh" content="0;url=https://evil.test"><base href="https://evil.test">
               <a href="javascript:evil()">a</a><svg onload="evil()"></svg><object data="x"></object><title>evil</title>
               <style><script>evil2()</script></style><link rel=stylesheet href="https://evil.test">"#,
        );
        for bad in ["evil()", "evil.test", "onclick", "onerror", "<iframe", "<form", "<input", "<meta", "<base", "<svg", "<object", "<link", "<title"] {
            assert!(!html.contains(bad), "{bad} survived in {html}");
        }
        assert!(html.contains("Hi"));
    }

    #[test]
    fn layout_and_links_survive() {
        let html = clean(r#"<table><tr><td style="color:red" bgcolor="blue">x</td></tr></table><a href="https://a.test/">y</a>"#);
        assert!(html.contains("color:red") && html.contains("bgcolor"));
        assert!(html.contains("https://a.test/") && html.contains(r#"target="_top""#));
    }

    #[test]
    fn styles_stay_inside_their_message() {
        let html = clean("<html><head><style type=\"text/css\">p > a{color:red}</style></head><body><p class=x>y</p></body></html>");
        assert!(html.contains("<style>@scope(#kite-0){p > a{color:red}}</style>"), "{html}");
        assert!(html.contains("class=\"x\""));
    }

    #[test]
    fn pages_escape_names_and_block_images_by_default() {
        let mail = Mail { from_name: "<script>x</script>".into(), text: "a <b>\n  c".into(), ..Mail::default() };
        let page = |show| thread_page(&[StoredMail { id: 1, unread: false, mail: mail.clone(), file_ids: vec![] }], &View { show_images: show, ..View::default() });
        assert!(!page(false).contains("<script"));
        assert!(page(false).contains("a &lt;b&gt;\n  c"), "{}", page(false));
        assert!(page(false).contains("img-src kite-image: data: ;") && page(true).contains("img-src kite-image: data: https: http:;"));
    }

    #[test]
    fn repeated_images_share_one_address_and_messages_keep_their_own() {
        let message = |id: i64, name: &str| StoredMail {
            id,
            unread: false,
            file_ids: vec![id * 10],
            mail: Mail {
                html: Some("<img src='cid:logo@x'>".into()),
                files: vec![File { name: name.into(), mime: "image/png".into(), size: 5, content_id: Some("logo@x".into()), ..File::default() }],
                ..Mail::default()
            },
        };
        let html = thread_page(&[message(1, "logo.png"), message(2, "logo.png"), message(3, "other.png")], &View::default());
        assert_eq!(html.matches("kite-image://localhost/10\"").count(), 2);
        assert_eq!(html.matches("kite-image://localhost/30\"").count(), 1);
    }

    #[test]
    fn cards_show_real_files_and_fold_quotes() {
        let mail = Mail {
            from_name: "Ann <b>Lee</b>".into(),
            html: Some("<p>new</p><div class=\"gmail_quote\"><p style=\"color:red\">old</p></div><a href=\"https://kite.invalid/guess/images\">x</a>".into()),
            ..Mail::default()
        };
        let messages = [StoredMail { id: 1, unread: false, mail, file_ids: vec![] }];
        let file = |name: &str, hidden| Listed { id: Some(1), url: None, name: name.into(), kind: "pdf", note: String::new(), size: Some(1500), version: 1, message: 0, hidden };
        let files = [file("logo.png", true), file("a&b.pdf", false)];
        let view = View { files: &files, actions: "https://kite.invalid/secret/", ..View::default() };
        let page = thread_page(&messages, &view);
        assert!(page.contains("secret/file/1\"") && page.contains("a&amp;b.pdf</span><small>2 KB") && !page.contains("logo.png"));
        assert!(counts(&messages, &files).starts_with("1 email · 1 attachment · ") && !page.contains("<b>Lee"));
        assert!(page.contains("<div class=\"kite-mail kite-paper\" id=\"kite-0\"><p>new</p><details"), "only the quote needs white paper");
        assert!(!page.contains(">old<") && page.contains("<details class=\"kite-quote\" data-quote=\"0\">"), "folded quotes wait until they're opened");
        assert!(quote(&messages, 0).unwrap().starts_with("<div class=\"kite-paper\" data-theme=\"light\"><div class=\"gmail_quote\">"));
        assert_eq!(quotes_with(&messages, " OLD ").len(), 1);
        assert_eq!(quote_texts(&messages), ["old"]);
        assert!(quotes_with(&messages, "new").is_empty() && quotes_with(&messages, "color").is_empty() && quote(&messages, 9).is_none());
        assert!(print_page(&messages, false).contains(">old<"));
        assert!(!print_page(&messages, false).contains("<details"));
    }

    #[test]
    fn details_tell_to_from_cc_once_gmail_has_answered() {
        let mail = Mail { from_name: "Ann".into(), from_addr: "ann@x.test".into(), to: "a@x.test, b@x.test".into(), subject: "Hi <b>".into(), ..Mail::default() };
        let stored = details(&mail, None);
        assert!(stored.contains("<dt>To, Cc</dt>") && !stored.contains("<b>") && !stored.contains("Reply to"), "{stored}");
        let headers = [("To", "a@x.test"), ("CC", "<b>@x.test"), ("Reply-To", "r@x.test")].map(|(name, value)| serde_json::json!({"name": name, "value": value}));
        let message = serde_json::from_value(serde_json::json!({"id": "1", "threadId": "1", "payload": {"headers": headers}})).unwrap();
        let full = details(&mail, Some(&message));
        assert!(full.contains("<dt>To</dt><dd class=\"kite-to\">a@x.test</dd><dt>Cc</dt>") && full.contains("<dt>Reply to</dt>") && !full.contains("<b>"), "{full}");
    }

    #[test]
    fn source_is_shown_whole_and_never_runs() {
        let raw: String = (0..1000).map(|i| if i % 200 == 199 { "\r\n".into() } else { format!("{i} <script>&amp;\r\n") }).collect();
        let page = source_page(raw.as_bytes());
        assert!(!page.contains("<script") && page.contains("default-src 'none'"));
        let body = page.split_once("kite-source\">").unwrap().1.split_once("</body>").unwrap().0;
        let shown = body.replace("</div><div>", "\n").replace("<div>", "").replace("</div>", "").replace("&lt;", "<").replace("&amp;", "&");
        assert_eq!(shown.split('\n').collect::<Vec<_>>(), raw.lines().collect::<Vec<_>>());
        assert!(source_page(b"caf\xe9").contains("caf"));
    }

    #[test]
    fn emails_cannot_ask_for_app_images_themselves() {
        assert!(!clean("<img src='kite-image://localhost/1'>").contains("kite-image"));
    }

    #[test]
    fn long_conversations_stay_in_order() {
        let messages: Vec<_> = (0..40)
            .map(|i| StoredMail { id: i, unread: false, file_ids: vec![], mail: Mail { html: Some(format!("<p>n{i}.</p>")), ..Mail::default() } })
            .collect();
        let html = thread_page(&messages, &View::default());
        let places: Vec<_> = (0..40).map(|i| html.find(&format!("n{i}.")).unwrap()).collect();
        assert!(places.is_sorted());
    }
}
