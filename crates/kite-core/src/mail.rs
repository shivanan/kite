//! Turns Gmail's nested message format into the flat shape Kite stores.

use crate::gmail::{decode, Message, Payload};

#[derive(Clone, Debug, Default)]
pub struct Mail {
    pub gmail_id: String,
    pub thread_id: String,
    /// Milliseconds since 1970.
    pub date: i64,
    pub labels: Vec<String>,
    pub from_name: String,
    pub from_addr: String,
    /// Everyone in To and Cc.
    pub to: String,
    pub subject: String,
    pub snippet: String,
    pub html: Option<String>,
    /// Plain text: shown when there is no HTML, and always searched.
    pub text: String,
    pub files: Vec<File>,
}

/// An attachment or embedded image. Only described here; the content stays in Gmail.
#[derive(Clone, Debug, Default)]
pub struct File {
    pub attachment_id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    /// Set when the email shows this file inside its text.
    pub content_id: Option<String>,
}

impl From<Message> for Mail {
    fn from(message: Message) -> Self {
        let header = |name| message.header(name).unwrap_or_default().to_string();
        let (from_name, from_addr) = split_address(&header("From"));
        let to = [header("To"), header("Cc")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        let subject = header("Subject");
        let (mut html, mut text, mut files) = (vec![], vec![], vec![]);
        if let Some(payload) = &message.payload {
            collect(payload, &mut html, &mut text, &mut files);
        }
        let html = (!html.is_empty()).then(|| html.join("\n"));
        let text = match (&html, text.is_empty()) {
            (Some(html), true) => html_to_text(html),
            _ => text.join("\n"),
        };
        Mail {
            date: message.internal_date.parse().unwrap_or(0),
            snippet: unescape(&message.snippet),
            gmail_id: message.id,
            thread_id: message.thread_id,
            labels: message.label_ids,
            from_name,
            from_addr,
            to,
            subject,
            html,
            text,
            files,
        }
    }
}

fn collect(part: &Payload, html: &mut Vec<String>, text: &mut Vec<String>, files: &mut Vec<File>) {
    for child in &part.parts {
        collect(child, html, text, files);
    }
    let mime = part.mime_type.to_ascii_lowercase();
    let content_id = part.header("Content-ID").map(|id| id.trim().trim_matches(['<', '>']).to_string());
    if let (false, "text/html" | "text/plain", Some(data)) = (is_file(part), mime.as_str(), &part.body.data) {
        let content = String::from_utf8_lossy(&decode(data).unwrap_or_default()).into_owned();
        if mime == "text/html" { html.push(content) } else { text.push(content) }
    } else if let Some(id) = &part.body.attachment_id {
        let name = if part.filename.is_empty() { "attachment".into() } else { part.filename.clone() };
        files.push(File { attachment_id: id.clone(), name, mime, size: part.body.size, content_id });
    }
}

fn is_file(part: &Payload) -> bool {
    let attached = part.header("Content-Disposition").is_some_and(|d| d.trim().to_ascii_lowercase().starts_with("attachment"));
    !part.filename.is_empty() || attached
}

/// Gmail keeps very long texts separate. Returns the parts whose text is still to be fetched.
pub fn missing_texts(part: &mut Payload) -> Vec<&mut Payload> {
    let is_text = matches!(part.mime_type.as_str(), "text/html" | "text/plain");
    if is_text && !is_file(part) && part.body.data.is_none() && part.body.attachment_id.is_some() {
        return vec![part];
    }
    part.parts.iter_mut().flat_map(missing_texts).collect()
}

/// `"Ann Lee" <ann@x.test>` becomes `("Ann Lee", "ann@x.test")`.
pub fn split_address(from: &str) -> (String, String) {
    match from.rsplit_once('<') {
        Some((name, rest)) => {
            let addr = rest.trim().trim_end_matches('>').trim().to_lowercase();
            let name = name.trim().trim_matches('"').replace("\\\"", "\"");
            (if name.is_empty() { addr.clone() } else { name }, addr)
        }
        None => (from.trim().into(), from.trim().to_lowercase()),
    }
}

fn html_to_text(html: &str) -> String {
    let clean = ammonia::Builder::empty()
        .clean_content_tags(["script", "style", "title"].into())
        // Keeps words in neighbouring table cells apart.
        .clean(&html.replace('<', " <"))
        .to_string();
    unescape(&clean).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn unescape(text: &str) -> String {
    [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
        .iter()
        .fold(text.to_string(), |s, (from, to)| s.replace(from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use serde_json::json;

    fn parse(payload: serde_json::Value) -> Mail {
        let message = json!({"id": "m", "threadId": "t", "internalDate": "1700000000000",
            "snippet": "Tom &amp; Ann&#39;s", "labelIds": ["INBOX"], "payload": payload});
        serde_json::from_value::<Message>(message).unwrap().into()
    }

    fn data(text: &str) -> serde_json::Value {
        json!({"data": URL_SAFE_NO_PAD.encode(text)})
    }

    #[test]
    fn nested_parts_are_found() {
        let mail = parse(json!({
            "mimeType": "multipart/mixed",
            "headers": [{"name": "from", "value": "\"Lee, Ann\" <Ann@X.test>"}, {"name": "Subject", "value": "Hi"}],
            "parts": [
                {"mimeType": "multipart/related", "parts": [
                    {"mimeType": "multipart/alternative", "parts": [
                        {"mimeType": "text/plain", "body": data("plain é")},
                        {"mimeType": "text/html", "body": data("<b>rich</b>")}]},
                    {"mimeType": "image/png", "filename": "logo.png", "body": {"attachmentId": "a1", "size": 5},
                     "headers": [{"name": "Content-Id", "value": "<logo@x>"}]}]},
                {"mimeType": "text/plain", "filename": "notes.txt", "body": {"attachmentId": "a2", "size": 9}}]
        }));
        assert_eq!((mail.from_name.as_str(), mail.from_addr.as_str()), ("Lee, Ann", "ann@x.test"));
        assert_eq!((mail.html.as_deref(), mail.text.as_str()), (Some("<b>rich</b>"), "plain é"));
        assert_eq!(mail.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["logo.png", "notes.txt"]);
        assert_eq!(mail.files[0].content_id.as_deref(), Some("logo@x"));
        assert_eq!(mail.snippet, "Tom & Ann's");
    }

    #[test]
    fn html_only_mail_is_searchable() {
        let mail = parse(json!({"mimeType": "text/html",
            "body": data("<style>.x{}</style><table><tr><td>Invoice</td><td>42 &amp; more</td></tr></table>")}));
        assert_eq!(mail.text, "Invoice 42 & more");
    }

    #[test]
    fn odd_messages_do_not_crash() {
        let mail = parse(json!({}));
        assert!(mail.html.is_none() && mail.text.is_empty() && mail.from_addr.is_empty());
        assert!(parse(json!({"mimeType": "text/plain", "body": {"data": "!!"}})).text.is_empty());
    }
}
