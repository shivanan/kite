//! The small part of the Google Calendar API that Kite uses.

use crate::agenda::Listed;
use crate::google::Google;
use crate::oauth::Credentials;
use crate::quota::Quota;
use crate::Result;
use serde::Deserialize;
use serde_json::Value;

pub const API: &str = "https://www.googleapis.com/calendar/v3";

/// Google hands out at most 2,500 at a time. Fewer keeps each save short.
const PAGE: u32 = 1000;
/// What a change costs of the allowance, at most.
const WRITE: u32 = 3;

#[derive(Clone)]
pub struct GoogleCalendar(Google);

/// Some of what is on a calendar, or of what changed there.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EventPage {
    /// Just as Google describes them. Ones that are gone say `cancelled`.
    pub items: Vec<Value>,
    pub next_page_token: Option<String>,
    /// Where to go on from next time. Only on the last page.
    pub next_sync_token: Option<String>,
}

impl GoogleCalendar {
    /// Uses one access token until it expires.
    pub fn new(base: &str, access_token: &str) -> Result<Self> {
        Ok(Self(Google::new(base, access_token, Quota::calendar())?))
    }

    /// Stays signed in by fetching new access tokens when needed.
    pub fn signed_in(base: &str, credentials: Credentials) -> Result<Self> {
        Ok(Self(Google::signed_in(base, credentials, Quota::calendar())?))
    }

    pub fn with_quota(self, quota: Quota) -> Self {
        Self(self.0.with_quota(quota))
    }

    /// The same account and allowance, but gives way to anything the user is waiting for.
    pub fn in_background(&self) -> Self {
        Self(self.0.in_background())
    }

    /// Every calendar the account has in its list.
    pub async fn calendars(&self) -> Result<Vec<Listed>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            items: Vec<Listed>,
            next_page_token: Option<String>,
        }
        let (mut all, mut next) = (vec![], None::<String>);
        loop {
            let mut request = self.0.http.get(self.0.url("users/me/calendarList")).query(&[("maxResults", 250)]);
            if let Some(page) = &next {
                request = request.query(&[("pageToken", page)]);
            }
            let page: Page = self.0.call(1, request).await?;
            all.extend(page.items);
            next = page.next_page_token;
            if next.is_none() {
                return Ok(all);
            }
        }
    }

    /// Everything on a calendar, or what changed since `since`. Repeating events come once, with their rule.
    /// Google only goes on from an earlier answer if the rest of the question stays the same, so it always does.
    pub async fn events(&self, calendar: &str, since: Option<&str>, page: Option<&str>) -> Result<EventPage> {
        let mut request = self.0.http.get(self.0.url(&format!("calendars/{}/events", name(calendar)))).query(&[("maxResults", PAGE)]);
        if let Some(since) = since {
            request = request.query(&[("syncToken", since)]);
        }
        if let Some(page) = page {
            request = request.query(&[("pageToken", page)]);
        }
        self.0.call(1, request).await
    }

    fn event_url(&self, calendar: &str, event: &str) -> String {
        self.0.url(&format!("calendars/{}/events/{}", name(calendar), name(event)))
    }

    pub async fn event(&self, calendar: &str, event: &str) -> Result<Value> {
        self.0.call(1, self.0.http.get(self.event_url(calendar, event))).await
    }

    /// `event` has its ID already. If Google knows it, the answer is 409 and nothing happens.
    pub async fn add(&self, calendar: &str, event: &Value, notify: bool) -> Result<Value> {
        let mut request = self.0.http.post(self.0.url(&format!("calendars/{}/events", name(calendar)))).query(&told(notify)).json(event);
        // Google drops these from a copy unless it is asked to keep them.
        if !event["conferenceData"].is_null() {
            request = request.query(&[("conferenceDataVersion", "1")]);
        }
        if !event["attachments"].is_null() {
            request = request.query(&[("supportsAttachments", "true")]);
        }
        self.0.call(WRITE, request).await
    }

    /// Changes only the fields in `fields`, and only if the event is still the version called `etag`.
    pub async fn change(&self, calendar: &str, event: &str, fields: &Value, etag: Option<&str>, notify: bool) -> Result<Value> {
        let mut request = self.0.http.patch(self.event_url(calendar, event)).query(&told(notify)).json(fields);
        // Also to take a video call away. Google ignores it otherwise.
        if fields.get("conferenceData").is_some() {
            request = request.query(&[("conferenceDataVersion", "1")]);
        }
        self.0.call(WRITE, if_still(request, etag)).await
    }

    pub async fn delete(&self, calendar: &str, event: &str, etag: Option<&str>, notify: bool) -> Result<()> {
        let request = self.0.http.delete(self.event_url(calendar, event)).query(&told(notify));
        self.0.request(WRITE, if_still(request, etag)).await.map(|_| ())
    }

    pub async fn move_to(&self, calendar: &str, event: &str, to: &str, notify: bool) -> Result<Value> {
        // Google wants a length, even of nothing.
        let request = self.0.http.post(format!("{}/move", self.event_url(calendar, event))).query(&[("destination", to)]).query(&told(notify)).header("Content-Length", 0);
        self.0.call(WRITE, request).await
    }
}

/// Always said, because Google's own choice could be to email everyone.
fn told(notify: bool) -> [(&'static str, &'static str); 1] {
    [("sendUpdates", if notify { "all" } else { "none" })]
}

fn if_still(request: reqwest::RequestBuilder, etag: Option<&str>) -> reqwest::RequestBuilder {
    match etag {
        Some(etag) => request.header("If-Match", etag),
        None => request,
    }
}

/// A calendar's ID inside an address. They look like email addresses, and holidays have a `#`.
fn name(id: &str) -> String {
    id.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_names_stay_in_their_place() {
        assert_eq!(name("en.uk#holiday@group.v.calendar.google.com"), "en.uk%23holiday%40group.v.calendar.google.com");
        assert_eq!(name("a/../b?c"), "a%2F..%2Fb%3Fc");
    }
}
