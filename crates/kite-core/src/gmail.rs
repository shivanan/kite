//! The small part of the Gmail API that Kite uses.

use crate::{Error, Result};
use base64::{engine::general_purpose::URL_SAFE, Engine};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;
use std::time::Duration;

pub const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

#[derive(Clone)]
pub struct Gmail {
    http: reqwest::Client,
    base: String,
    token: String,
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
    pub payload: Option<Payload>,
}

#[derive(Debug, Deserialize)]
pub struct Payload {
    #[serde(default)]
    pub headers: Vec<Header>,
}

#[derive(Debug, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.payload
            .as_ref()?
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }
}

#[derive(Deserialize)]
struct Thread {
    #[serde(default)]
    messages: Vec<Message>,
}

impl Gmail {
    pub fn new(base: &str, access_token: &str) -> Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { http, base: base.into(), token: access_token.into() })
    }

    pub async fn profile(&self) -> Result<Profile> {
        self.call(self.http.get(self.url("profile"))).await
    }

    pub async fn create_draft(&self, raw_email: &[u8]) -> Result<Draft> {
        let body = json!({ "message": { "raw": URL_SAFE.encode(raw_email) } });
        self.call(self.http.post(self.url("drafts")).json(&body)).await
    }

    pub async fn draft(&self, id: &str) -> Result<Draft> {
        let request = self.http.get(self.url(&format!("drafts/{id}")));
        self.call(request.query(&[("format", "minimal")])).await
    }

    pub async fn send_draft(&self, id: &str) -> Result<Message> {
        self.call(self.http.post(self.url("drafts/send")).json(&json!({ "id": id }))).await
    }

    /// Messages in a thread, with only the named header.
    pub async fn thread_headers(&self, id: &str, header: &str) -> Result<Vec<Message>> {
        let request = self
            .http
            .get(self.url(&format!("threads/{id}")))
            .query(&[("format", "metadata"), ("metadataHeaders", header)]);
        Ok(self.call::<Thread>(request).await?.messages)
    }

    pub async fn message_headers(&self, id: &str) -> Result<Message> {
        let request = self.http.get(self.url(&format!("messages/{id}")));
        self.call(request.query(&[("format", "metadata")])).await
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    async fn call<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        let response = request.bearer_auth(&self.token).send().await?;
        let status = response.status().as_u16();
        if response.status().is_success() {
            return Ok(response.json().await?);
        }
        let body: serde_json::Value = response.json().await.unwrap_or_default();
        Err(api_error(status, &body))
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
