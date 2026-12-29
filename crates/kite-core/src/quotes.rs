//! Folds the earlier emails that replies carry along, since the conversation shows those anyway.
//!
//! Works on cleaned HTML, where every tag is closed and every attribute is quoted.

use crate::mail::html_to_text;

/// How far a quote goes, from the tag that starts it.
enum Extent {
    /// Just that element.
    Element,
    /// Everything after it: Outlook marks only where the quote begins.
    Rest,
}

struct Open {
    /// Where its tag begins.
    start: usize,
    /// It has text or elements before the one being looked at.
    filled: bool,
}

pub fn is_forward(subject: &str) -> bool {
    let subject = subject.trim_start().to_lowercase();
    subject.starts_with("fw:") || subject.starts_with("fwd:")
}

/// Where message `i` had a quote. Kite puts the quote in when you open it; no email can have `data-` attributes.
pub fn folded(i: usize) -> String {
    format!("<details class=\"kite-quote\" data-quote=\"{i}\"><summary title=\"Show or hide the quoted email\">…</summary></details>")
}

/// The first quoted email in `html`, with everything it quotes in turn, and what comes before and after it.
pub fn split(html: &str) -> Option<(&str, &str, &str)> {
    let (start, end) = find(html)?;
    let (before, quote, after) = (&html[..start], &html[start..end], &html[end..]);
    // Nothing else to read, so the quote is the point of the email.
    if html_to_text(before).is_empty() && !before.contains("<img") {
        return None;
    }
    let opening: String = quote.chars().take(2000).collect();
    if html_to_text(&opening).chars().take(200).collect::<String>().to_lowercase().contains("forwarded message") {
        return None;
    }
    Some((before, quote, after))
}

fn find(html: &str) -> Option<(usize, usize)> {
    let mut open = vec![Open { start: 0, filled: false }];
    // Once a quote was found: where it starts, and how many elements are open when it ends.
    let mut quote: Option<(usize, usize)> = None;
    let mut at = 0;
    while let Some(tag) = html[at..].find('<').map(|i| at + i) {
        if !html[at..tag].replace("&nbsp;", " ").trim().is_empty() {
            open.last_mut()?.filled = true;
        }
        let end = tag_end(html, tag)?;
        let inside = &html[tag + 1..end - 1];
        at = end;
        if inside.starts_with('!') {
            continue;
        }
        if inside.starts_with('/') {
            if let Some((start, depth)) = quote.filter(|(_, depth)| open.len() == *depth) {
                debug_assert!(depth > 0);
                // The element holding the quote ends here, or is the quote.
                return Some((start, if open.last()?.start == start { end } else { tag }));
            }
            if open.len() > 1 {
                open.pop();
            }
            continue;
        }
        let name = inside.split([' ', '\n', '/']).next().unwrap_or_default();
        if name == "style" {
            at = html[end..].find("</style>").map_or(html.len(), |i| end + i + "</style>".len());
            continue;
        }
        if quote.is_none() {
            quote = match extent(name, inside) {
                Some(Extent::Element) => Some((tag, open.len() + 1)),
                Some(Extent::Rest) => {
                    // The mark may sit alone in wrappers of its own, while the quote continues outside them.
                    let mut depth = open.len();
                    let mut start = tag;
                    while depth > 1 && !open[depth - 1].filled {
                        depth -= 1;
                        start = open[depth].start;
                    }
                    Some((start, depth))
                }
                None => None,
            };
        }
        open.last_mut()?.filled = true;
        if !matches!(name, "br" | "hr" | "img" | "wbr" | "col" | "area" | "input" | "link" | "meta") {
            open.push(Open { start: tag, filled: false });
        }
    }
    quote.map(|(start, _)| (start, html.len()))
}

/// Just past the tag's `>`. Attribute values may hold one too.
fn tag_end(html: &str, tag: usize) -> Option<usize> {
    let mut quoted = false;
    for (i, b) in html.as_bytes()[tag..].iter().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            b'>' if !quoted => return Some(tag + i + 1),
            _ => {}
        }
    }
    None
}

fn extent(name: &str, inside: &str) -> Option<Extent> {
    let value = |key: &str| inside.split_once(&format!(" {key}=\"")).and_then(|(_, rest)| rest.split('"').next()).unwrap_or_default();
    if name == "blockquote" && value("type") == "cite" {
        return Some(Extent::Element);
    }
    if name != "div" {
        return None;
    }
    let id = value("id");
    let id = id.trim_start_matches("x_");
    if value("class").split(' ').any(|c| c.starts_with("gmail_quote") || c == "yahoo_quoted") {
        return Some(Extent::Element);
    }
    let style = value("style").to_ascii_lowercase().replace(' ', "");
    let outlook = id == "divRplyFwdMsg" || id == "appendonsend" || style.contains("border:none;border-top:solid#");
    outlook.then_some(Extent::Rest)
}

/// Divides plain text into what was written and the quoted lines that end it.
pub fn split_text(text: &str) -> (&str, &str) {
    let mut start = text.len();
    let mut any = false;
    let mut at = text.len();
    for line in text.split_inclusive('\n').rev() {
        at -= line.len();
        let line = line.trim();
        if line.starts_with('>') {
            any = true;
            start = at;
        } else if !line.is_empty() {
            // "On Monday, Ann wrote:" belongs to the quote, and may run over two lines.
            if any && line.ends_with(':') {
                start = at;
                let before = text[..at].trim_end();
                let last = before.rfind('\n').map_or(0, |i| i + 1);
                if !line.starts_with("On ") && before[last..].starts_with("On ") {
                    start = last;
                }
            }
            break;
        }
    }
    if !any || text[..start].trim().is_empty() { (text, "") } else { text.split_at(start) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What stays in view, and what is folded.
    fn parts(html: &str) -> (String, String) {
        let (before, quote, after) = split(html).unwrap();
        (format!("{before}|{after}"), quote.into())
    }

    #[test]
    fn gmail_and_apple_quotes_fold_by_themselves() {
        let quote = "<div class=\"gmail_quote gmail_quote_container\"><div>On Monday</div><blockquote>old<br></blockquote></div>";
        assert_eq!(parts(&format!("<div>new</div>{quote}<p>sig</p>")), ("<div>new</div>|<p>sig</p>".into(), quote.into()));
        assert_eq!(parts("<div>new<blockquote type=\"cite\">old<blockquote type=\"cite\">older</blockquote></blockquote></div>").1,
            "<blockquote type=\"cite\">old<blockquote type=\"cite\">older</blockquote></blockquote>");
    }

    #[test]
    fn outlook_quotes_go_on_to_the_end() {
        let mark = "<div><div style=\"border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0in 0in 0in\"><p><b>From:</b> Ann</p></div></div>";
        let html = format!("<style>p > a{{}}</style><div class=\"WordSection1\"><p>new</p>{mark}<p>old</p><p>older</p></div>");
        assert_eq!(parts(&html), ("<style>p > a{}</style><div class=\"WordSection1\"><p>new</p>|</div>".into(), format!("{mark}<p>old</p><p>older</p>")));
        let web = "<div>new</div><div id=\"appendonsend\"></div><hr><div id=\"divRplyFwdMsg\">From: Ann</div><div>old</div>";
        assert_eq!(parts(web), ("<div>new</div>|".into(), web["<div>new</div>".len()..].into()));
    }

    #[test]
    fn emails_that_are_all_quote_stay_open() {
        for html in ["<div class=\"gmail_quote\">only this</div>", "<p>&nbsp;</p><div class=\"gmail_quote\">x</div>",
            "<p>FYI</p><div class=\"gmail_quote\"><div>---------- Forwarded message ---------<br>From: Ann</div></div>", "<p>a > b</p>", "a < b", "<div title=\"x > y\">z</div>", ""] {
            assert_eq!(split(html), None, "{html}");
        }
        assert!(is_forward("FW: plan") && is_forward(" Fwd: plan") && !is_forward("Re: Fwd: plan"));
    }

    #[test]
    fn quoted_lines_at_the_end_of_plain_text_fold() {
        assert_eq!(split_text("Yes.\n\nOn Mon, Ann\n<ann@x.test> wrote:\n> old\n>\n> older\n\n"), ("Yes.\n\n", "On Mon, Ann\n<ann@x.test> wrote:\n> old\n>\n> older\n\n"));
        assert_eq!(split_text("> question\nanswer"), ("> question\nanswer", ""));
        assert_eq!(split_text("> only\n"), ("> only\n", ""));
        assert_eq!(split_text("").1, "");
    }
}
