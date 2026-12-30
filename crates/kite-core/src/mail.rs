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
    pub headers: Headers,
    /// Sent by a machine, such as an out-of-office reply or a bounce.
    pub automatic: bool,
    /// The sender's domain if Gmail confirmed it, `""` if it couldn't. `None` on mail from before Kite kept this.
    pub verified: Option<String>,
}

/// What replying, threading and unsubscribing need.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headers {
    pub reply_to: String,
    pub message_id: String,
    pub references: String,
    pub unsubscribe: String,
    /// The sender accepts a plain web request to unsubscribe (RFC 8058).
    pub one_click: bool,
}

impl From<&Message> for Headers {
    fn from(message: &Message) -> Self {
        let header = |name| message.header(name).unwrap_or_default().to_string();
        Headers {
            reply_to: header("Reply-To"),
            message_id: header("Message-ID"),
            references: header("References"),
            unsubscribe: header("List-Unsubscribe"),
            one_click: header("List-Unsubscribe-Post").to_lowercase().contains("list-unsubscribe=one-click"),
        }
    }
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
    /// Whether the sender asked for it to be shown inside the text. `None` if Kite hasn't kept that.
    pub inline: Option<bool>,
    /// Of its content. Known only where it was needed to tell two files apart.
    pub hash: Option<String>,
}

impl From<Message> for Mail {
    fn from(message: Message) -> Self {
        let header = |name| message.header(name).unwrap_or_default().to_string();
        let (from_name, from_addr) = split_address(&header("From"));
        let to = [header("To"), header("Cc")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        let subject = header("Subject");
        let auto = header("Auto-Submitted").to_ascii_lowercase();
        let automatic = (!auto.is_empty() && !auto.starts_with("no")) || header("Precedence").eq_ignore_ascii_case("auto_reply")
            || message.header("X-Autoreply").is_some() || message.header("X-Autorespond").is_some();
        let verified = Some(crate::codes::verified(&header("Authentication-Results"), &from_addr));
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
            headers: Headers::from(&message),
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
            automatic,
            verified,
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
        let name = match part.filename.as_str() {
            "" if mime == "text/calendar" => "invite.ics".into(),
            "" => "attachment".into(),
            name => name.into(),
        };
        files.push(File { attachment_id: id.clone(), name, mime, size: part.body.size, content_id, inline: Some(disposition(part, "inline")), hash: None });
    } else if mime == "text/calendar" && part.body.data.is_some() {
        // A short invitation comes with the email. `calendar_text` finds it again.
        files.push(File { name: "invite.ics".into(), mime, size: part.body.size, inline: Some(false), ..File::default() });
    }
}

/// The invitation inside an email, for one that isn't an attachment of its own.
pub fn calendar_text(part: &Payload) -> Option<Vec<u8>> {
    let own = part.mime_type.eq_ignore_ascii_case("text/calendar").then(|| part.body.data.as_ref().and_then(|d| decode(d).ok())).flatten();
    own.or_else(|| part.parts.iter().find_map(calendar_text))
}

fn is_file(part: &Payload) -> bool {
    !part.filename.is_empty() || disposition(part, "attachment")
}

fn disposition(part: &Payload, kind: &str) -> bool {
    part.header("Content-Disposition").is_some_and(|d| d.trim().to_ascii_lowercase().starts_with(kind))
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

/// The one-click request from RFC 8058. Sends nothing about you beyond the address the sender put in the link.
pub async fn one_click_unsubscribe(url: &str) -> crate::Result<()> {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(std::time::Duration::from_secs(20)).build()?;
    let response = client.post(url).form(&[("List-Unsubscribe", "One-Click")]).send().await?;
    let status = response.status().as_u16();
    if status < 400 { Ok(()) } else { Err(crate::Error::Api { status, reason: "unsubscribe failed".into() }) }
}

/// Splits `Ann <a@x>, "Lee, Bo" <b@x>` into names and addresses. Entries without an `@` are dropped.
pub fn addresses(list: &str) -> Vec<(String, String)> {
    let (mut parts, mut current, mut quoted, mut angle) = (vec![], String::new(), false, false);
    for c in list.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            _ => {}
        }
        if matches!(c, ',' | ';') && !quoted && !angle {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    parts.push(current);
    parts.iter().map(|p| split_address(p)).filter(|(_, addr)| addr.contains('@')).collect()
}

/// Readable plain text for the copy of an email that has no formatting.
pub fn html_to_lines(html: &str) -> String {
    let mut marked = html.replace(['\r', '\n'], " ");
    for end in ["<br>", "<br/>", "<br />", "</p>", "</div>", "</li>", "</tr>", "</blockquote>"] {
        marked = marked.replace(end, &format!("{end}\u{1}"));
    }
    let clean = ammonia::Builder::empty().clean_content_tags(["script", "style", "title"].into()).clean(&marked).to_string();
    let lines: Vec<_> = unescape(&clean).split('\u{1}').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let mut text = lines.join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_string()
}

pub(crate) fn html_to_text(html: &str) -> String {
    let clean = ammonia::Builder::empty()
        .clean_content_tags(["script", "style", "title"].into())
        // Keeps words in neighbouring table cells apart.
        .clean(&html.replace('<', " <"))
        .to_string();
    unescape(&clean).split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn unescape(text: &str) -> String {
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
    fn address_lists_split_outside_quotes() {
        let all = addresses("\"Lee, Ann\" <Ann@X.test>, bo@x.test; undisclosed-recipients:;, Cy <c@x.test>");
        let expected = [("Lee, Ann", "ann@x.test"), ("bo@x.test", "bo@x.test"), ("Cy", "c@x.test")];
        assert_eq!(all, expected.map(|(n, a)| (n.to_string(), a.to_string())));
    }

    #[test]
    fn plain_copies_keep_their_lines() {
        assert_eq!(html_to_lines("<div>Hi</div><div><br></div><p>a &amp; b</p><ul><li>x</li><li>y</li></ul>"), "Hi\n\na & b\nx\ny");
    }

    #[test]
    fn odd_messages_do_not_crash() {
        let mail = parse(json!({}));
        assert!(mail.html.is_none() && mail.text.is_empty() && mail.from_addr.is_empty());
        assert!(parse(json!({"mimeType": "text/plain", "body": {"data": "!!"}})).text.is_empty());
    }

    #[test]
    fn a_short_invitation_inside_an_email_is_a_file() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": "m", "threadId": "t", "payload": {"mimeType": "multipart/alternative", "parts": [
                {"mimeType": "text/plain", "body": {"data": "SGk=", "size": 2}},
                {"mimeType": "text/calendar", "body": {"data": "QkVHSU4=", "size": 5}}]}
        })).unwrap();
        assert_eq!(calendar_text(message.payload.as_ref().unwrap()).as_deref(), Some(&b"BEGIN"[..]));
        let mail = Mail::from(message);
        assert_eq!((mail.text.as_str(), mail.files[0].name.as_str(), mail.files[0].attachment_id.as_str()), ("Hi", "invite.ics", ""));
    }
}
