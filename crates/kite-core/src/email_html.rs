//! Turns untrusted email HTML into a page for the sandboxed reader frame.
//!
//! Three independent layers: this sanitiser, the page's content security policy,
//! and the frame's sandbox (no scripts, no access to Kite).

use crate::store::StoredMail;
use std::collections::{HashMap, HashSet};

const STYLE: &str = "body{font:14px/1.5 -apple-system,sans-serif;margin:0;overflow-wrap:anywhere;color:#111;background:#fff}\
    details{border-bottom:1px solid #ddd}summary{padding:12px 20px;cursor:default;list-style:none;display:flex;gap:12px}\
    summary::-webkit-details-marker{display:none}summary b{white-space:nowrap}\
    summary i{flex:1;font-style:normal;color:#777;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}\
    summary time{color:#777;white-space:nowrap}details[open] summary i.s,details:not([open]) summary i.t{display:none}\
    .kite-mail{padding:4px 20px 24px;contain:paint;overflow-x:auto}.kite-mail img{max-width:100%}\
    .kite-text{white-space:pre-wrap}";

/// Embedded images by content ID, as `data:` addresses.
pub type Inline = HashMap<String, String>;

/// A page showing a conversation, oldest first. Read messages before the last one start folded.
pub fn thread_page(messages: &[StoredMail], show_images: bool, inline: &Inline) -> String {
    let mut body = String::new();
    for (i, m) in messages.iter().enumerate() {
        let open = if m.unread || i + 1 == messages.len() { " open" } else { "" };
        let content = match &m.mail.html {
            Some(html) => sanitise(html, i, inline),
            None => format!("<div class=\"kite-text\">{}</div>", ammonia::clean_text(&m.mail.text).replace("&#32;", " ").replace("&#10;", "\n")),
        };
        let text = |s: &str| ammonia::clean_text(s);
        body += &format!(
            "<details{open}><summary><b title=\"{}\">{}</b><i class=\"s\">{}</i><i class=\"t\">to {}</i><time>{}</time></summary>\
             <div class=\"kite-mail\" id=\"kite-{i}\">{content}</div></details>",
            text(&m.mail.from_addr), text(&m.mail.from_name), text(&m.mail.snippet), text(&m.mail.to), when(m.mail.date));
    }
    page(&body, show_images)
}

fn page(body: &str, show_images: bool) -> String {
    let images = if show_images { "data: https: http:" } else { "data:" };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {images}; style-src 'unsafe-inline'\">\
         <style>{STYLE}</style></head><body>{body}</body></html>")
}

/// Whether showing this email fully would contact another computer.
pub fn has_remote_images(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    ["src=\"http", "src='http", "src=http", "src=\"//", "url(", "background=\"http"].iter().any(|s| html.contains(s))
}

fn sanitise(untrusted: &str, number: usize, inline: &Inline) -> String {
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
    for (id, data) in inline {
        html = html.replace(&format!("src=\"cid:{}\"", id.replace('&', "&amp;")), &format!("src=\"{data}\""));
    }
    html
}

/// `2026-12-28 14:05` in local time.
fn when(ms: i64) -> String {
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
    use crate::mail::Mail;

    fn clean(html: &str) -> String {
        sanitise(html, 0, &Inline::new())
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
        let page = |show| thread_page(&[StoredMail { id: 1, unread: false, mail: mail.clone(), file_ids: vec![] }], show, &Inline::new());
        assert!(!page(false).contains("<script"));
        assert!(page(false).contains("a &lt;b&gt;\n  c"), "{}", page(false));
        assert!(page(false).contains("img-src data:;") && page(true).contains("img-src data: https: http:;"));
    }

    #[test]
    fn embedded_images_are_filled_in() {
        let inline = Inline::from([("logo@x".into(), "data:image/png;base64,AA".into())]);
        assert!(sanitise("<img src='cid:logo@x'>", 0, &inline).contains("src=\"data:image/png;base64,AA\""));
    }
}
