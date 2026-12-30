//! Google sign-in for a desktop app: system browser, local redirect, PKCE.

use crate::{Error, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

/// Read, label, draft and send. Excludes permanent deletion.
pub const MAIL: &[&str] = &["https://www.googleapis.com/auth/gmail.modify"];
/// See which calendars there are, and see and change what is on them. Excludes sharing and deleting whole calendars.
pub const CALENDAR: &[&str] = &["https://www.googleapis.com/auth/calendar.calendarlist.readonly", "https://www.googleapis.com/auth/calendar.events"];
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Serialize, Deserialize)]
pub struct OAuthClient {
    pub client_id: String,
    pub client_secret: String,
    pub auth_uri: String,
    pub token_uri: String,
}

impl OAuthClient {
    /// Reads the JSON file downloaded from Google Cloud for a "Desktop app" client.
    pub fn from_google_json(json: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct File {
            installed: Option<OAuthClient>,
            web: Option<serde_json::Value>,
        }
        const WRONG: Error = Error::Unusable("That isn't a client file from Google Cloud. Its name usually starts with client_secret.");
        let file: File = serde_json::from_str(json).map_err(|_| WRONG)?;
        if file.web.is_some() {
            return Err(Error::Unusable("That file is for a web app. In Google Cloud, create a client of the type \"Desktop app\" and choose its file."));
        }
        // Your sign-in goes to these addresses, so a changed file must not send it elsewhere.
        file.installed
            .filter(|c| c.auth_uri.starts_with("https://accounts.google.com/") && c.token_uri.starts_with("https://oauth2.googleapis.com/"))
            .ok_or(WRONG)
    }
}

/// Everything needed to stay signed in. Lives only in the Keychain.
#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub client: OAuthClient,
    pub refresh_token: String,
}

#[derive(Deserialize)]
pub struct AccessToken {
    pub access_token: String,
    pub expires_in: u64,
    pub refresh_token: Option<String>,
    /// Present only when Google limits how long the login lasts.
    pub refresh_token_expires_in: Option<u64>,
    /// What you agreed to, with spaces between.
    pub scope: Option<String>,
}

impl AccessToken {
    /// Google lets you untick permissions while signing in.
    pub fn allows(&self, scopes: &[&str]) -> bool {
        self.scope.as_deref().is_none_or(|given| scopes.iter().all(|s| given.split(' ').any(|g| g == *s)))
    }
}

fn random_token() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn auth_url(client: &OAuthClient, scopes: &[&str], hint: Option<&str>, redirect: &str, state: &str, verifier: &str) -> Result<Url> {
    let mut url = Url::parse_with_params(
        &client.auth_uri,
        &[
            ("client_id", client.client_id.as_str()),
            ("redirect_uri", redirect),
            ("response_type", "code"),
            ("scope", &scopes.join(" ")),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("state", state),
            ("code_challenge", &challenge(verifier)),
            ("code_challenge_method", "S256"),
        ],
    )
    .map_err(|e| Error::Login(format!("bad sign-in address: {e}")))?;
    if let Some(email) = hint {
        url.query_pairs_mut().append_pair("login_hint", email);
    }
    Ok(url)
}

/// Opens Google sign-in with `open_browser` and waits for the redirect. `hint` is the account to offer first.
pub async fn login(
    client: &OAuthClient,
    scopes: &[&str],
    hint: Option<&str>,
    open_browser: impl FnOnce(&str) -> std::io::Result<()>,
) -> Result<(Credentials, AccessToken)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let (state, verifier) = (random_token(), random_token());
    open_browser(auth_url(client, scopes, hint, &redirect, &state, &verifier)?.as_str())?;

    let code = tokio::time::timeout(LOGIN_TIMEOUT, wait_for_code(&listener, &state))
        .await
        .map_err(|_| Error::LoginTimedOut)??;
    let token = request_token(
        client,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
            ("code_verifier", &verifier),
        ],
    )
    .await?;
    let refresh_token = token
        .refresh_token
        .clone()
        .ok_or_else(|| Error::Login("Google did not return a lasting login".into()))?;
    Ok((Credentials { client: client.clone(), refresh_token }, token))
}

pub async fn refresh(credentials: &Credentials) -> Result<AccessToken> {
    request_token(
        &credentials.client,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &credentials.refresh_token),
        ],
    )
    .await
}

async fn request_token(client: &OAuthClient, params: &[(&str, &str)]) -> Result<AccessToken> {
    let mut form = vec![
        ("client_id", client.client_id.as_str()),
        ("client_secret", client.client_secret.as_str()),
    ];
    form.extend_from_slice(params);
    let response = reqwest::Client::new()
        .post(&client.token_uri)
        .timeout(Duration::from_secs(30))
        .form(&form)
        .send()
        .await?;
    if response.status().is_success() {
        return Ok(response.json().await?);
    }

    #[derive(Deserialize)]
    struct Failure {
        error: String,
        error_subtype: Option<String>,
    }
    let status = response.status().as_u16();
    match response.json::<Failure>().await {
        Ok(f) if f.error == "invalid_grant" => {
            Err(Error::LoginExpired(f.error_subtype.unwrap_or(f.error)))
        }
        Ok(f) => Err(named_login_error(&f.error)),
        Err(_) => Err(Error::Api { status, reason: "token request failed".into() }),
    }
}

fn named_login_error(code: &str) -> Error {
    match code {
        "admin_policy_enforced" => Error::BlockedByAdmin,
        "access_denied" => Error::Unusable("You didn't give Kite access, so nothing was changed."),
        other => Error::Login(other.to_string()),
    }
}

/// Ignores stray requests (favicons, other local programs) until the real redirect arrives.
async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let read = tokio::time::timeout(Duration::from_secs(5), read_target(&mut stream)).await;
        let Ok(Ok(target)) = read else { continue };
        let outcome = parse_redirect(&target, state);
        let (status, text) = match &outcome {
            None => ("404 Not Found", "Not found."),
            Some(Ok(_)) => ("200 OK", "You're signed in. You can close this tab and return to Kite."),
            Some(Err(_)) => ("200 OK", "Sign-in did not finish. Return to Kite for details."),
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        // The browser may already have gone; the login result matters more than this page.
        let _ = stream.write_all(reply.as_bytes()).await;
        if let Some(result) = outcome {
            return result;
        }
    }
}

async fn read_target(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 2048];
    while !data.windows(4).any(|w| w == b"\r\n\r\n") && data.len() < 16 * 1024 {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&data);
    Ok(text.split_whitespace().nth(1).unwrap_or("").to_string())
}

/// `None` means the request was not our redirect.
fn parse_redirect(target: &str, expected_state: &str) -> Option<Result<String>> {
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    let get = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    if get("state")? != expected_state {
        return None;
    }
    if let Some(error) = get("error") {
        return Some(Err(named_login_error(&error)));
    }
    get("code").map(Ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636_example() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn redirect_requires_our_state() {
        assert!(parse_redirect("/favicon.ico", "s").is_none());
        assert!(parse_redirect("/?state=other&code=c", "s").is_none());
        assert_eq!(parse_redirect("/?state=s&code=a%2Fb", "s").unwrap().unwrap(), "a/b");
        assert!(matches!(
            parse_redirect("/?state=s&error=admin_policy_enforced", "s"),
            Some(Err(Error::BlockedByAdmin))
        ));
    }

    #[test]
    fn only_googles_file_for_a_desktop_app_will_do() {
        let file = |auth: &str, token: &str| format!(r#"{{"installed":{{"client_id":"i","project_id":"p","client_secret":"s","auth_uri":"{auth}","token_uri":"{token}","redirect_uris":["http://localhost"]}}}}"#);
        let (auth, token) = ("https://accounts.google.com/o/oauth2/auth", "https://oauth2.googleapis.com/token");
        assert_eq!(OAuthClient::from_google_json(&file(auth, token)).unwrap().client_id, "i");
        let refused = |json: &str| OAuthClient::from_google_json(json).err().unwrap().to_string();
        assert!(refused(r#"{"web":{}}"#).contains("Desktop app"));
        for bad in ["", "hello", "{}", r#"{"installed":{}}"#, &file("https://accounts.google.com.evil.test/", token), &file(auth, "http://oauth2.googleapis.com/token")] {
            assert!(refused(bad).contains("isn't a client file"), "{bad}");
        }
    }
}
