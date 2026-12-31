//! Requests to Google: signing in, trying again with a new token, and keeping to the limits.

use crate::oauth::{self, Credentials};
use crate::quota::Quota;
use crate::{Error, Result};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// One account's way into one of Google's services.
#[derive(Clone)]
pub struct Google {
    pub(crate) http: reqwest::Client,
    base: String,
    auth: Arc<Auth>,
    quota: Arc<Quota>,
    background: bool,
}

enum Auth {
    Fixed(String),
    Login { credentials: Credentials, current: Mutex<Option<(String, Instant)>> },
}

impl Google {
    pub(crate) fn new(base: &str, access_token: &str, quota: Quota) -> Result<Self> {
        Self::build(base, Auth::Fixed(access_token.into()), quota)
    }

    pub(crate) fn signed_in(base: &str, credentials: Credentials, quota: Quota) -> Result<Self> {
        Self::build(base, Auth::Login { credentials, current: Mutex::new(None) }, quota)
    }

    fn build(base: &str, auth: Auth, quota: Quota) -> Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self { http, base: base.into(), auth: Arc::new(auth), quota: Arc::new(quota), background: false })
    }

    pub(crate) fn with_quota(self, quota: Quota) -> Self {
        Self { quota: Arc::new(quota), ..self }
    }

    pub(crate) fn in_background(&self) -> Self {
        Self { background: true, ..self.clone() }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.base)
    }

    pub(crate) async fn call<T: DeserializeOwned>(&self, units: u32, request: reqwest::RequestBuilder) -> Result<T> {
        Ok(self.request(units, request).await?.json().await?)
    }

    pub(crate) async fn request(&self, units: u32, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let mut rejected = None;
        loop {
            // Refused calls count against the quota too.
            self.quota.spend(units, self.background).await;
            let token = self.token(rejected.as_deref()).await?;
            let attempt = request.try_clone().expect("Kite never streams request bodies");
            let response = attempt.bearer_auth(&token).send().await?;
            let status = response.status().as_u16();
            if response.status().is_success() {
                return Ok(response);
            }
            // Google did nothing with a 401, so one retry with a new token is safe even for sending.
            if status == 401 && rejected.is_none() && matches!(*self.auth, Auth::Login { .. }) {
                rejected = Some(token);
                continue;
            }
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let error = api_error(status, &body);
            if matches!(error, Error::RateLimited) {
                self.quota.refused();
            }
            return Err(error);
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
        (410, _) => Error::Forgotten,
        (412, _) => Error::Changed,
        (404, _) => Error::NotFound,
        (429, _) | (403, "rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded") => Error::RateLimited,
        (403, "domainPolicy") => Error::BlockedByAdmin,
        (403, "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT") => Error::NotAllowed,
        (403, "accessNotConfigured" | "SERVICE_DISABLED") => Error::TurnedOff,
        _ => Error::Api { status, reason: reason.to_string() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn errors_get_names() {
        let body = |r: &str| json!({"error": {"errors": [{"reason": r}]}});
        assert!(matches!(api_error(403, &body("userRateLimitExceeded")), Error::RateLimited));
        assert!(matches!(api_error(403, &body("domainPolicy")), Error::BlockedByAdmin));
        assert!(matches!(api_error(403, &body("forbidden")), Error::Api { status: 403, .. }));
        assert!(matches!(api_error(403, &body("accessNotConfigured")), Error::TurnedOff));
        assert!(matches!(api_error(403, &body("insufficientPermissions")), Error::NotAllowed));
        assert!(matches!(api_error(410, &body("fullSyncRequired")), Error::Forgotten));
        assert!(matches!(api_error(404, &json!(null)), Error::NotFound));
    }
}
