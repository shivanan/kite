//! Login and send recovery against a fake Google.

use kite_core::gmail::Gmail;
use kite_core::oauth::{self, Credentials, OAuthClient};
use kite_core::send::{self, PendingSend, Recovery};
use kite_core::Error;
use serde_json::{json, Value};
use std::io::{Read, Write};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn on(server: &MockServer, verb: &str, route: &str, status: u16, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

fn client(server: &MockServer) -> OAuthClient {
    OAuthClient {
        client_id: "id".into(),
        client_secret: "secret".into(),
        auth_uri: "https://accounts.test/auth".into(),
        token_uri: format!("{}/token", server.uri()),
    }
}

fn pending() -> PendingSend {
    PendingSend {
        send_id: "abc".into(),
        draft_id: "d1".into(),
        draft_message_id: "m1".into(),
        thread_id: "t1".into(),
    }
}

fn copy(id: &str, label: &str, send_id: &str) -> Value {
    json!({"id": id, "threadId": "t1", "labelIds": [label],
           "payload": {"headers": [{"name": "x-kite-send-id", "value": send_id}]}})
}

async fn recover(server: &MockServer) -> kite_core::Result<Recovery> {
    send::recover(&Gmail::new(&server.uri(), "token").unwrap(), &pending()).await
}

#[tokio::test]
async fn unchanged_draft_is_safe_to_retry() {
    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 200, json!({"id":"d1","message":{"id":"m1","threadId":"t1"}})).await;
    assert_eq!(recover(&s).await.unwrap(), Recovery::Retry);
}

#[tokio::test]
async fn draft_edited_elsewhere_is_held() {
    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 200, json!({"id":"d1","message":{"id":"m9","threadId":"t1"}})).await;
    assert_eq!(recover(&s).await.unwrap(), Recovery::EditedElsewhere);
}

#[tokio::test]
async fn missing_draft_with_sent_copy_counts_as_sent() {
    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 404, json!({})).await;
    on(&s, "GET", "/threads/t1", 200, json!({"messages": [copy("m2", "SENT", "other"), copy("m3", "SENT", "abc")]})).await;
    assert_eq!(recover(&s).await.unwrap(), Recovery::Sent { message_id: "m3".into() });
}

#[tokio::test]
async fn missing_draft_without_sent_copy_is_never_assumed_sent() {
    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 404, json!({})).await;
    on(&s, "GET", "/threads/t1", 200, json!({"messages": [copy("m2", "TRASH", "abc")]})).await;
    assert_eq!(recover(&s).await.unwrap(), Recovery::Unconfirmed);

    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 404, json!({})).await;
    on(&s, "GET", "/threads/t1", 404, json!({})).await;
    assert_eq!(recover(&s).await.unwrap(), Recovery::Unconfirmed);
}

#[tokio::test]
async fn recovery_does_not_guess_when_gmail_fails() {
    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 500, json!({})).await;
    assert!(matches!(recover(&s).await, Err(Error::Api { status: 500, .. })));

    let s = MockServer::start().await;
    on(&s, "GET", "/drafts/d1", 404, json!({})).await;
    on(&s, "GET", "/threads/t1", 429, json!({})).await;
    assert!(matches!(recover(&s).await, Err(Error::RateLimited)));
}

#[tokio::test]
async fn revoked_login_is_named() {
    let s = MockServer::start().await;
    on(&s, "POST", "/token", 400, json!({"error": "invalid_grant"})).await;
    let credentials = Credentials { client: client(&s), refresh_token: "r".into() };
    assert!(matches!(oauth::refresh(&credentials).await, Err(Error::LoginExpired(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn login_completes_through_the_local_redirect() {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("code=good"))
        .and(body_string_contains("code_verifier="))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"access_token": "a", "expires_in": 3599, "refresh_token": "r", "scope": "https://www.googleapis.com/auth/calendar.events"}),
        ))
        .mount(&s)
        .await;

    let browser = |address: &str| {
        let url = url::Url::parse(address).unwrap();
        let get = |k: &str| url.query_pairs().find(|(q, _)| q == k).unwrap().1.into_owned();
        assert_eq!(get("scope"), oauth::CALENDAR.join(" "));
        assert_eq!(get("login_hint"), "me@x.test");
        let (host, state) = (get("redirect_uri").replace("http://", ""), get("state"));
        std::thread::spawn(move || {
            // A forged redirect must be ignored, then the real one accepted.
            for target in ["/?state=forged&code=bad".to_string(), format!("/?state={state}&code=good")] {
                let mut c = std::net::TcpStream::connect(&host).unwrap();
                write!(c, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
                let mut reply = String::new();
                let _ = c.read_to_string(&mut reply);
            }
        });
        Ok(())
    };
    let (credentials, token) = oauth::login(&client(&s), oauth::CALENDAR, Some("me@x.test"), browser).await.unwrap();
    assert_eq!(credentials.refresh_token, "r");
    assert!(!token.allows(oauth::CALENDAR), "one box was left unticked");
    assert!(token.allows(&oauth::CALENDAR[1..]));
}
