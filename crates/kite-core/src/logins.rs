//! Which accounts have signed in, and when. No secrets: those are in the Keychain.

use crate::oauth::Credentials;
use crate::{keychain, Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize)]
pub struct Login {
    pub email: String,
    pub signed_in_at: u64,
}

/// Kite's folder, readable only by this user.
pub fn data_dir() -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let home = std::env::var_os("HOME").ok_or_else(|| Error::Login("HOME is not set".into()))?;
    let dir = PathBuf::from(home).join("Library/Application Support/kite");
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

fn path() -> Result<PathBuf> {
    Ok(data_dir()?.join("login-test.json"))
}

pub fn list() -> Result<Vec<Login>> {
    match std::fs::read(path()?) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e| Error::Login(format!("login list is damaged: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

/// Saves a new login. It replaces the old one, so its age starts again from now;
/// otherwise the "lasts beyond 7 days" check would pass on a login that is younger than it says.
pub fn save(email: &str, credentials: &Credentials) -> Result<()> {
    keychain::save(keychain::MAIL, email, credentials)?;
    let mut all = list()?;
    all.retain(|l| l.email != email);
    all.push(Login { email: email.into(), signed_in_at: now() });
    write(&all)
}

/// Deletes an account's logins from the Keychain and the list.
pub fn forget(email: &str) -> Result<()> {
    keychain::delete(keychain::CALENDAR, email)?;
    keychain::delete(keychain::MAIL, email)?;
    let mut all = list()?;
    all.retain(|l| l.email != email);
    write(&all)
}

fn write(all: &[Login]) -> Result<()> {
    let json = serde_json::to_vec_pretty(all).map_err(|e| Error::Login(e.to_string()))?;
    Ok(std::fs::write(path()?, json)?)
}

/// Starts an account's age again after another sign-in to it, such as for its calendar.
/// Google might count from the latest one, so a pass should too.
pub fn signed_in_again(email: &str) -> Result<()> {
    let mut all = list()?;
    all.iter_mut().filter(|l| l.email.eq_ignore_ascii_case(email)).for_each(|l| l.signed_in_at = now());
    write(&all)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
