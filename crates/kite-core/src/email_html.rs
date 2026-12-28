//! Turns untrusted email HTML into a page for the sandboxed reader frame.
//!
//! Three independent layers: this sanitiser, the page's content security policy,
//! and the frame's sandbox (no scripts, no access to Kite).

use crate::mail::{File, Mail};
use crate::store::StoredMail;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

const STYLE: &str = "body{font:14px/1.5 -apple-system,sans-serif;margin:0;overflow-wrap:anywhere;color:#111;background:#fff}\
    details{border-bottom:1px solid #ddd}summary{padding:12px 20px;cursor:default;list-style:none;display:flex;gap:12px}\
    summary::-webkit-details-marker{display:none}summary b{white-space:nowrap}\
    summary i{flex:1;font-style:normal;color:#777;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
    summary time{color:#777;white-space:nowrap}details[open] summary i.s,details:not([open]) summary i.t{display:none}\
    .kite-head{display:none;padding:0 20px 8px;color:#777}.kite-heads .kite-head{display:block}\
    .kite-link{outline:3px solid #1f5fd0;outline-offset:2px}summary:focus{outline:none}.kite-now>summary{box-shadow:inset 3px 0 #1f5fd0}\
    .kite-mail{padding:4px 20px 24px;contain:paint;overflow-x:auto}.kite-mail img{max-width:100%}\
    .kite-text{white-space:pre-wrap}";

/// The app answers these addresses, so a conversation can show before its images arrive.
pub const IMAGE_SCHEME: &str = "kite-image";
/// Embedded images above this size are left out.
const MAX_IMAGE: i64 = 10_000_000;

/// Whether the email shows this file inside its text, rather than as an attachment.
pub fn is_embedded(mail: &Mail, file: &File) -> bool {
    let shown = |id: &String| mail.html.as_ref().is_some_and(|html| html.contains(&cid(id)));
    is_image(file) && file.content_id.as_ref().is_some_and(shown)
}

/// Whether the app may hand this file to an email page.
pub fn is_image(file: &File) -> bool {
    file.mime.starts_with("image/") && file.size <= MAX_IMAGE && file.content_id.is_some()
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

/// A page showing a conversation, oldest first. Read messages before the last one start folded.
pub fn thread_page(messages: &[StoredMail], show_images: bool) -> String {
    build_page(messages, show_images, false)
}

/// The same, with every message open, for printing.
pub fn print_page(messages: &[StoredMail], show_images: bool) -> String {
    build_page(messages, show_images, true)
}

/// The signature and quoted email below a draft.
pub fn preview_page(html: &str) -> String {
    page(&format!("<div class=\"kite-mail\" id=\"kite-0\">{}</div>", sanitise(html, 0, &[])), false)
}

fn build_page(messages: &[StoredMail], show_images: bool, all_open: bool) -> String {
    let images = embedded(messages);
    let part = |i: usize| message_html(i, &messages[i], all_open || i + 1 == messages.len(), &images[i]);
    // Cleaning is slow and long conversations quote themselves over and over, so share it out.
    // Workers take the newest first, because those are the longest.
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(messages.len());
    let mut parts: Vec<(usize, String)> = std::thread::scope(|scope| {
        let work = || {
            let mut done = vec![];
            while let Some(i) = messages.len().checked_sub(1 + next.fetch_add(1, Ordering::Relaxed)) {
                done.push((i, part(i)));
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
    page(&parts.into_iter().map(|(_, html)| html).collect::<String>(), show_images)
}

fn message_html(i: usize, m: &StoredMail, last: bool, images: &[(String, String)]) -> String {
    let text = |s: &str| ammonia::clean_text(s);
    let open = if m.unread || last { " open" } else { "" };
    let content = match &m.mail.html {
        Some(html) => sanitise(html, i, images),
        None => format!("<div class=\"kite-text\">{}</div>", text(&m.mail.text).replace("&#32;", " ").replace("&#10;", "\n")),
    };
    format!(
        "<details{open}><summary><b title=\"{}\">{}</b><i class=\"s\">{}</i><i class=\"t\">to {}</i><time>{}</time></summary>\
         <div class=\"kite-head\">From: {} &lt;{}&gt;<br>To: {}</div><div class=\"kite-mail\" id=\"kite-{i}\">{content}</div></details>",
        text(&m.mail.from_addr), text(&m.mail.from_name), text(&m.mail.snippet), text(&m.mail.to), when(m.mail.date),
        text(&m.mail.from_name), text(&m.mail.from_addr), text(&m.mail.to))
}

fn page(body: &str, show_images: bool) -> String {
    let images = if show_images { "https: http:" } else { "" };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {IMAGE_SCHEME}: data: {images}; style-src 'unsafe-inline'\">\
         <style>{STYLE}</style></head><body>{body}</body></html>")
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

/// `2026-12-28 14:05` in local time.
pub(crate) fn when(ms: i64) -> String {
    let seconds: libc::time_t = ms / 1000;
    // SAFETY: both pointers are valid for the call, and an all-zero `tm` is a valid value.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min)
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
        let page = |show| thread_page(&[StoredMail { id: 1, unread: false, mail: mail.clone(), file_ids: vec![] }], show);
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
        let html = thread_page(&[message(1, "logo.png"), message(2, "logo.png"), message(3, "other.png")], false);
        assert_eq!(html.matches("kite-image://localhost/10\"").count(), 2);
        assert_eq!(html.matches("kite-image://localhost/30\"").count(), 1);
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
        let html = thread_page(&messages, false);
        let places: Vec<_> = (0..40).map(|i| html.find(&format!("n{i}.")).unwrap()).collect();
        assert!(places.is_sorted());
    }
}
