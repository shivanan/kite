//! Whether a newer Kite has been released on GitHub. The question contains nothing about you or your mail.

use crate::store::Store;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Answers with the newest release that is neither a draft nor a trial version.
pub const LATEST: &str = "https://api.github.com/repos/shivanan/kite/releases/latest";
const PAGES: &str = "https://github.com/shivanan/kite/releases/tag/v";
/// How often Kite looks by itself, in milliseconds.
pub const OFTEN: i64 = 86_400_000;

// Settings
const OFF: &str = "updates_off";
const CHECKED: &str = "updates_checked";
const FOUND: &str = "updates_found";
const DISMISSED: &str = "updates_dismissed";

#[derive(Debug, PartialEq, Serialize)]
pub struct Updates {
    /// Whether Kite looks by itself.
    pub on: bool,
    /// The one you have.
    pub current: String,
    /// A newer version, if Kite knows of one.
    pub newer: Option<String>,
    /// You don't want to hear about that one again.
    pub dismissed: bool,
}

/// `1.2.3` as numbers, because 0.1.10 is newer than 0.1.9. `None` for anything else, such as `1.2.3-beta`.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?).collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn is_newer(version: &str, current: &str) -> bool {
    matches!((numbers(version), numbers(current)), (Some(a), Some(b)) if a > b)
}

/// Where to download a version, and read what changed.
pub fn page(version: &str) -> Option<String> {
    numbers(version).map(|_| format!("{PAGES}{version}"))
}

/// The version of the newest release, or `None` if there isn't any. An error is for the user to read.
pub async fn latest(url: &str) -> std::result::Result<Option<String>, String> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let unreachable = |_| "Kite couldn't reach GitHub to look for updates. Try again when you're online.".to_string();
    let http = reqwest::Client::builder().user_agent("Kite").timeout(Duration::from_secs(20)).build().map_err(unreachable)?;
    let response = http.get(url).header("Accept", "application/vnd.github+json").send().await.map_err(unreachable)?;
    match response.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        status => return Err(format!("GitHub couldn't say whether there is an update ({status}). Try again later.")),
    }
    let release: Release = response.json().await.map_err(|_| "GitHub's answer about updates made no sense to Kite.")?;
    let version = release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name);
    match numbers(version) {
        Some(_) => Ok(Some(version.into())),
        None => Err("The newest release on GitHub has a version Kite can't read.".into()),
    }
}

impl Store {
    pub fn updates(&self, current: &str) -> Result<Updates> {
        // What was found stays in the settings after you install it, and is then no longer newer.
        let newer = self.setting(FOUND)?.filter(|v| is_newer(v, current));
        Ok(Updates {
            on: self.setting(OFF)?.is_none_or(|v| v != "1"),
            current: current.into(),
            dismissed: newer.is_some() && self.setting(DISMISSED)? == newer,
            newer,
        })
    }

    pub fn set_update_checks(&self, on: bool) -> Result<()> {
        self.set_setting(OFF, if on { "0" } else { "1" })
    }

    /// Whether it is time to look again. Also after the clock was turned back.
    pub fn update_check_due(&self, now: i64) -> Result<bool> {
        let checked = self.setting(CHECKED)?.and_then(|v| v.parse::<i64>().ok());
        Ok(self.setting(OFF)?.is_none_or(|v| v != "1") && checked.is_none_or(|at| at > now || now - at >= OFTEN))
    }

    pub fn update_checked(&self, latest: Option<&str>, now: i64) -> Result<()> {
        self.set_setting(FOUND, latest.unwrap_or_default())?;
        self.set_setting(CHECKED, &now.to_string())
    }

    pub fn dismiss_update(&self, version: &str) -> Result<()> {
        self.set_setting(DISMISSED, version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        for (version, current, newer) in [("0.1.10", "0.1.9", true), ("0.2.0", "0.1.9", true), ("1.0.0", "0.9.9", true), ("0.1.1", "0.1.1", false), ("0.1.0", "0.1.1", false),
            ("0.2.0-beta", "0.1.0", false), ("0.2", "0.1.0", false), ("", "0.1.0", false), ("0.2.+1", "0.1.0", false), ("0..1", "0.0.0", false)] {
            assert_eq!(is_newer(version, current), newer, "{version} {current}");
        }
        assert_eq!(page("0.1.2").unwrap(), "https://github.com/shivanan/kite/releases/tag/v0.1.2");
        assert_eq!(page("../../../evil"), None);
    }

    #[test]
    fn it_tells_you_once_about_each_version() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&crate::backup::database(dir.path())).unwrap();
        let now = 1_800_000_000_000;
        let seen = |current: &str| store.updates(current).map(|u| (u.newer, u.dismissed)).unwrap();
        assert!(store.update_check_due(now).unwrap(), "never looked");
        assert_eq!(seen("0.1.1"), (None, false));

        store.update_checked(Some("0.1.2"), now).unwrap();
        assert!(!store.update_check_due(now + OFTEN - 1).unwrap());
        assert!(store.update_check_due(now + OFTEN).unwrap());
        assert!(store.update_check_due(now - 1).unwrap(), "the clock was turned back");
        assert_eq!(seen("0.1.1"), (Some("0.1.2".into()), false));
        store.dismiss_update("0.1.2").unwrap();
        assert_eq!(seen("0.1.1"), (Some("0.1.2".into()), true));
        assert_eq!(seen("0.1.2"), (None, false), "it is installed");

        store.update_checked(Some("0.1.3"), now).unwrap();
        assert_eq!(seen("0.1.1"), (Some("0.1.3".into()), false), "another one");
        store.set_update_checks(false).unwrap();
        assert!(!store.update_check_due(now + 9 * OFTEN).unwrap());
        assert!(!store.updates("0.1.1").unwrap().on);
    }

    #[tokio::test]
    async fn github_is_asked_for_the_newest_release() {
        use wiremock::matchers::{header, method};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        for (status, body, expected) in [
            (200, r#"{"tag_name":"v0.1.2","draft":false}"#, Ok(Some("0.1.2"))),
            (404, r#"{"message":"Not Found"}"#, Ok(None)),
            (403, r#"{"message":"rate limit"}"#, Err("(403)")),
            (200, "<html>", Err("no sense")),
            (200, r#"{"tag_name":"nightly"}"#, Err("can't read")),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET")).and(header("User-Agent", "Kite")).respond_with(ResponseTemplate::new(status).set_body_string(body)).mount(&server).await;
            match (latest(&server.uri()).await, expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found.as_deref(), expected),
                (Err(e), Err(words)) => assert!(e.contains(words), "{e}"),
                (found, _) => panic!("{status} {body}: {found:?}"),
            }
        }
        assert!(latest("http://127.0.0.1:1").await.unwrap_err().contains("couldn't reach GitHub"));
    }
}
