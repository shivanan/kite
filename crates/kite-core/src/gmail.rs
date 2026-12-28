//! The small part of the Gmail API that Kite uses.

use crate::oauth::{self, Credentials};
use crate::quota::Quota;
use crate::{Error, Result};
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

#[derive(Clone)]
pub struct Gmail {
    http: reqwest::Client,
    base: String,
    auth: Arc<Auth>,
    quota: Arc<Quota>,
    background: bool,
}

enum Auth {
    Fixed(String),
    Login { credentials: Credentials, current: Mutex<Option<(String, Instant)>> },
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
        Self::build(base, Auth::Fixed(access_token.into()))
    }

    /// Stays signed in by fetching new access tokens when needed.
    pub fn signed_in(base: &str, credentials: Credentials) -> Result<Self> {
        Self::build(base, Auth::Login { credentials, current: Mutex::new(None) })
    }

    fn build(base: &str, auth: Auth) -> Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { http, base: base.into(), auth: Arc::new(auth), quota: Arc::new(Quota::gmail()), background: false })
    }

    pub fn with_quota(self, quota: Quota) -> Self {
        Self { quota: Arc::new(quota), ..self }
    }

    /// The same account and allowance, but gives way to anything the user is waiting for.
    pub fn in_background(&self) -> Self {
        Self { background: true, ..self.clone() }
    }

    pub async fn labels(&self) -> Result<Vec<Label>> {
        #[derive(Deserialize)]
        struct Labels {
            #[serde(default)]
            labels: Vec<Label>,
        }
        Ok(self.call::<Labels>(cost::LABELS, self.http.get(self.url("labels"))).await?.labels)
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

    pub async fn create_draft(&self, raw_email: &[u8]) -> Result<Draft> {
        let body = json!({ "message": { "raw": URL_SAFE.encode(raw_email) } });
        self.call(cost::DRAFT, self.http.post(self.url("drafts")).json(&body)).await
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

    pub async fn message_headers(&self, id: &str) -> Result<Message> {
        let request = self.http.get(self.url(&format!("messages/{id}")));
        self.call(cost::MESSAGE, request.query(&[("format", "metadata")])).await
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    async fn call<T: DeserializeOwned>(&self, units: u32, request: reqwest::RequestBuilder) -> Result<T> {
        let mut rejected = None;
        loop {
            // Refused calls count against the quota too.
            self.quota.spend(units, self.background).await;
            let token = self.token(rejected.as_deref()).await?;
            let attempt = request.try_clone().expect("Kite never streams request bodies");
            let response = attempt.bearer_auth(&token).send().await?;
            let status = response.status().as_u16();
            if response.status().is_success() {
                return Ok(response.json().await?);
            }
            // Gmail did nothing with a 401, so one retry with a new token is safe even for sending.
            if status == 401 && rejected.is_none() && matches!(*self.auth, Auth::Login { .. }) {
                rejected = Some(token);
                continue;
            }
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            return Err(api_error(status, &body));
        }
    }

    async fn token(&self, rejected: Option<&str>) -> Result<String> {
        let (credentials, current) = match &*self.auth {
            Auth::Fixed(token) => return Ok(token.clone()),
            Auth::Login { credentials, current } => (credentials, current),
        };
        let mut current = current.lock().await;
        if let Some((token, expires)) = &*current {
            if Instant::now() < *expires && rejected != Some(token) {
                return Ok(token.clone());
            }
        }
        let fresh = oauth::refresh(credentials).await?;
        let lifetime = Duration::from_secs(fresh.expires_in.saturating_sub(60));
        *current = Some((fresh.access_token.clone(), Instant::now() + lifetime));
        Ok(fresh.access_token)
    }
}

fn api_error(status: u16, body: &serde_json::Value) -> Error {
    let reason = body["error"]["errors"][0]["reason"]
        .as_str()
        .or_else(|| body["error"]["status"].as_str())
        .unwrap_or("unknown");
    match (status, reason) {
        (401, _) => Error::Unauthorized,
        (404, _) => Error::NotFound,
        (429, _) | (403, "rateLimitExceeded" | "userRateLimitExceeded") => Error::RateLimited,
        (403, "domainPolicy") => Error::BlockedByAdmin,
        _ => Error::Api { status, reason: reason.to_string() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_get_names() {
        let body = |r: &str| json!({"error": {"errors": [{"reason": r}]}});
        assert!(matches!(api_error(403, &body("userRateLimitExceeded")), Error::RateLimited));
        assert!(matches!(api_error(403, &body("domainPolicy")), Error::BlockedByAdmin));
        assert!(matches!(api_error(403, &body("forbidden")), Error::Api { status: 403, .. }));
        assert!(matches!(api_error(404, &json!(null)), Error::NotFound));
    }
}
