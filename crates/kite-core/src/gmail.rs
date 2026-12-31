//! The small part of the Gmail API that Kite uses.

use crate::google::Google;
use crate::oauth::Credentials;
use crate::quota::Quota;
use crate::{Error, Result};
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

pub const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

/// Emails from this size use the upload address, which is made for them.
const LARGE_EMAIL: usize = 2_000_000;

/// Asks Google through [`Google`], which signs in, retries and keeps to the limits.
#[derive(Clone)]
pub struct Gmail(Google);

impl std::ops::Deref for Gmail {
    type Target = Google;
    fn deref(&self) -> &Google {
        &self.0
    }
}

/// Units each call costs, from Google's quota page (checked December 2026).
mod cost {
    pub const PROFILE: u32 = 1;
    pub const LABELS: u32 = 1;
    pub const HISTORY: u32 = 2;
    pub const LIST: u32 = 5;
    pub const MESSAGE: u32 = 20;
    pub const MESSAGE_FULL: u32 = 60;
    pub const ATTACHMENT: u32 = 20;
    pub const THREAD: u32 = 40;
    pub const DRAFT: u32 = 20;
    pub const DRAFT_WRITE: u32 = 10;
    pub const MODIFY: u32 = 5;
    pub const MODIFY_MANY: u32 = 50;
    pub const LABEL_CREATE: u32 = 5;
    pub const ALIASES: u32 = 1;
    pub const SEND: u32 = 100;
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub email_address: String,
    pub messages_total: u64,
    pub history_id: String,
}

#[derive(Debug, Deserialize)]
pub struct Draft {
    pub id: String,
    pub message: Message,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub thread_id: String,
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    pub snippet: String,
    /// Milliseconds since 1970, as text.
    #[serde(default)]
    pub internal_date: String,
    pub payload: Option<Payload>,
}

/// One MIME part. The whole email is the outermost part.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Payload {
    pub mime_type: String,
    pub filename: String,
    pub headers: Vec<Header>,
    pub body: Body,
    pub parts: Vec<Payload>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Body {
    pub attachment_id: Option<String>,
    pub data: Option<String>,
    pub size: i64,
}

impl Payload {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    pub id: String,
    pub thread_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    #[serde(default)]
    pub messages: Vec<MessageRef>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Label {
    pub id: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// An address the account may send from.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Alias {
    pub send_as_email: String,
    pub display_name: String,
    pub signature: String,
    pub is_primary: bool,
    pub is_default: bool,
    pub verification_status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    #[serde(default)]
    pub history: Vec<HistoryRecord>,
    pub next_page_token: Option<String>,
    pub history_id: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryRecord {
    pub messages_added: Vec<HistoryItem>,
    pub messages_deleted: Vec<HistoryItem>,
    pub labels_added: Vec<HistoryItem>,
    pub labels_removed: Vec<HistoryItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub message: MessageRef,
    #[serde(default)]
    pub label_ids: Vec<String>,
}

/// Decodes Gmail's web-safe base64, padded or not.
pub fn decode(data: &str) -> Result<Vec<u8>> {
    const ANY_PADDING: GeneralPurpose = GeneralPurpose::new(
        &alphabet::URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    ANY_PADDING.decode(data.trim()).map_err(|e| Error::BadResponse(e.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.payload.as_ref()?.header(name)
    }
}

#[derive(Deserialize)]
struct Thread {
    #[serde(default)]
    messages: Vec<Message>,
}

impl Gmail {
    /// Uses one access token until it expires.
    pub fn new(base: &str, access_token: &str) -> Result<Self> {
        Ok(Self(Google::new(base, access_token, Quota::gmail())?))
    }

    /// Stays signed in by fetching new access tokens when needed.
    pub fn signed_in(base: &str, credentials: Credentials) -> Result<Self> {
        Ok(Self(Google::signed_in(base, credentials, Quota::gmail())?))
    }

    pub fn with_quota(self, quota: Quota) -> Self {
        Self(self.0.with_quota(quota))
    }

    /// The same account and allowance, but gives way to anything the user is waiting for.
    pub fn in_background(&self) -> Self {
        Self(self.0.in_background())
    }

    pub async fn labels(&self) -> Result<Vec<Label>> {
        #[derive(Deserialize)]
        struct Labels {
            #[serde(default)]
            labels: Vec<Label>,
        }
        Ok(self.call::<Labels>(cost::LABELS, self.http.get(self.url("labels"))).await?.labels)
    }

    /// A label's colour, such as `#16a766`. The list of labels leaves it out.
    pub async fn label_colour(&self, id: &str) -> Result<Option<String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Colour {
            background_color: Option<String>,
        }
        #[derive(Deserialize)]
        struct Label {
            color: Option<Colour>,
        }
        let label: Label = self.call(cost::LABELS, self.http.get(self.url(&format!("labels/{id}")))).await?;
        Ok(label.color.and_then(|c| c.background_color))
    }

    /// Newest first, including spam and bin. `filter` is `("labelIds", ..)` or `("q", ..)`.
    pub async fn messages(&self, filter: Option<(&str, &str)>, page: Option<&str>, max: u32) -> Result<MessagePage> {
        let mut request = self.http.get(self.url("messages")).query(&[("maxResults", max)]);
        // A search should skip spam and bin, as it does in Gmail.
        if !matches!(filter, Some(("q", _))) {
            request = request.query(&[("includeSpamTrash", true)]);
        }
        if let Some(filter) = filter {
            request = request.query(&[filter]);
        }
        if let Some(page) = page {
            request = request.query(&[("pageToken", page)]);
        }
        self.call(cost::LIST, request).await
    }

    /// Everything with a label that also matches a search, spam and bin only if `hidden`. Newest first.
    pub async fn matching(&self, label: Option<&str>, query: &str, hidden: bool, page: Option<&str>, max: u32) -> Result<MessagePage> {
        let mut request = self.http.get(self.url("messages")).query(&[("maxResults", max)]).query(&[("q", query)]);
        if hidden {
            request = request.query(&[("includeSpamTrash", true)]);
        }
        request = request.query(&label.map(|l| ("labelIds", l)).into_iter().chain(page.map(|p| ("pageToken", p))).collect::<Vec<_>>());
        self.call(cost::LIST, request).await
    }

    pub async fn message(&self, id: &str) -> Result<Message> {
        let request = self.http.get(self.url(&format!("messages/{id}")));
        self.call(cost::MESSAGE_FULL, request.query(&[("format", "full")])).await
    }

    /// Changes since `start`. `NotFound` means `start` is too old to use.
    pub async fn history(&self, start: &str, page: Option<&str>) -> Result<HistoryPage> {
        let mut request = self.http.get(self.url("history")).query(&[("startHistoryId", start), ("maxResults", "500")]);
        if let Some(page) = page {
            request = request.query(&[("pageToken", page)]);
        }
        self.call(cost::HISTORY, request).await
    }

    pub async fn attachment(&self, message: &str, id: &str) -> Result<Vec<u8>> {
        #[derive(Deserialize)]
        struct Data {
            data: String,
        }
        let request = self.http.get(self.url(&format!("messages/{message}/attachments/{id}")));
        // Attachments can be 25 MB or more.
        let request = request.timeout(Duration::from_secs(300));
        decode(&self.call::<Data>(cost::ATTACHMENT, request).await?.data)
    }

    pub async fn profile(&self) -> Result<Profile> {
        self.call(cost::PROFILE, self.http.get(self.url("profile"))).await
    }

    /// `thread` puts a reply in its conversation.
    pub async fn create_draft(&self, raw_email: &[u8], thread: Option<&str>) -> Result<Draft> {
        let request = if raw_email.len() < LARGE_EMAIL {
            let mut message = json!({ "raw": URL_SAFE.encode(raw_email) });
            if let Some(thread) = thread {
                message["threadId"] = thread.into();
            }
            self.http.post(self.url("drafts")).json(&json!({ "message": message }))
        } else {
            // Bigger emails go through Gmail's upload address, as two parts: details, then the email itself.
            let details = match thread {
                Some(thread) => json!({ "message": { "threadId": thread } }),
                None => json!({ "message": {} }),
            };
            let boundary = format!("kite{:032x}", rand::random::<u128>());
            let mut body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{details}\r\n--{boundary}\r\nContent-Type: message/rfc822\r\n\r\n").into_bytes();
            body.extend_from_slice(raw_email);
            body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
            self.http
                .post(self.upload_url("drafts"))
                .query(&[("uploadType", "multipart")])
                .header("Content-Type", format!("multipart/related; boundary={boundary}"))
                .timeout(Duration::from_secs(600))
                .body(body)
        };
        self.call(cost::DRAFT_WRITE, request).await
    }

    pub async fn delete_draft(&self, id: &str) -> Result<()> {
        self.request(cost::DRAFT_WRITE, self.http.delete(self.url(&format!("drafts/{id}")))).await.map(drop)
    }

    /// Adds and removes labels on up to 1,000 messages. Doing it twice is harmless.
    pub async fn modify(&self, ids: &[String], add: &[String], remove: &[String]) -> Result<()> {
        let mut body = json!({ "addLabelIds": add, "removeLabelIds": remove });
        if let [id] = ids {
            let request = self.http.post(self.url(&format!("messages/{id}/modify"))).json(&body);
            return self.request(cost::MODIFY, request).await.map(drop);
        }
        body["ids"] = ids.into();
        let request = self.http.post(self.url("messages/batchModify")).json(&body);
        self.request(cost::MODIFY_MANY, request).await.map(drop)
    }

    pub async fn create_label(&self, name: &str) -> Result<Label> {
        self.make_label(json!({ "name": name })).await
    }

    /// One that Gmail's own list of labels and its emails don't show.
    pub async fn create_hidden_label(&self, name: &str) -> Result<Label> {
        self.make_label(json!({ "name": name, "labelListVisibility": "labelHide", "messageListVisibility": "hide" })).await
    }

    async fn make_label(&self, label: serde_json::Value) -> Result<Label> {
        self.call(cost::LABEL_CREATE, self.http.post(self.url("labels")).json(&label)).await
    }

    /// Takes it off every message as well.
    pub async fn delete_label(&self, id: &str) -> Result<()> {
        self.request(cost::LABEL_CREATE, self.http.delete(self.url(&format!("labels/{id}")))).await.map(drop)
    }

    pub async fn aliases(&self) -> Result<Vec<Alias>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Aliases {
            #[serde(default)]
            send_as: Vec<Alias>,
        }
        Ok(self.call::<Aliases>(cost::ALIASES, self.http.get(self.url("settings/sendAs"))).await?.send_as)
    }

    pub async fn draft(&self, id: &str) -> Result<Draft> {
        let request = self.http.get(self.url(&format!("drafts/{id}")));
        self.call(cost::DRAFT, request.query(&[("format", "minimal")])).await
    }

    pub async fn send_draft(&self, id: &str) -> Result<Message> {
        self.call(cost::SEND, self.http.post(self.url("drafts/send")).json(&json!({ "id": id }))).await
    }

    /// Messages in a thread, with only the named header.
    pub async fn thread_headers(&self, id: &str, header: &str) -> Result<Vec<Message>> {
        let request = self
            .http
            .get(self.url(&format!("threads/{id}")))
            .query(&[("format", "metadata"), ("metadataHeaders", header)]);
        Ok(self.call::<Thread>(cost::THREAD, request).await?.messages)
    }

    /// Every message in a thread with all its headers, but no text.
    pub async fn thread_details(&self, id: &str) -> Result<Vec<Message>> {
        let request = self.http.get(self.url(&format!("threads/{id}"))).query(&[("format", "metadata")]);
        Ok(self.call::<Thread>(cost::THREAD, request).await?.messages)
    }

    /// The email exactly as it was sent.
    pub async fn source(&self, id: &str) -> Result<Vec<u8>> {
        #[derive(Deserialize)]
        struct Raw {
            raw: String,
        }
        let request = self.http.get(self.url(&format!("messages/{id}"))).query(&[("format", "raw")]);
        // This includes the attachments.
        let request = request.timeout(Duration::from_secs(300));
        decode(&self.call::<Raw>(cost::MESSAGE_FULL, request).await?.raw)
    }

    pub async fn message_headers(&self, id: &str) -> Result<Message> {
        let request = self.http.get(self.url(&format!("messages/{id}")));
        self.call(cost::MESSAGE, request.query(&[("format", "metadata")])).await
    }

    fn upload_url(&self, path: &str) -> String {
        self.url(path).replacen("/gmail/v1/", "/upload/gmail/v1/", 1)
    }
}
