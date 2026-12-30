//! Login credentials in the macOS Keychain, one entry per account for mail and one for its calendar.
//! They are apart so that a problem with one never touches the other.
//! The Google app you sign in through has an entry of its own, so it is there before the first account.

use crate::oauth::{Credentials, OAuthClient};
use crate::{Error, Result};
use security_framework::passwords;

pub const MAIL: &str = "kite.gmail";
pub const CALENDAR: &str = "kite.calendar";

const APP: &str = "kite.google-app";
const NOT_FOUND: i32 = -25300;

fn fail(e: impl std::fmt::Display) -> Error {
    Error::Keychain(e.to_string())
}

pub fn save(service: &str, email: &str, credentials: &Credentials) -> Result<()> {
    let json = serde_json::to_vec(credentials).map_err(fail)?;
    passwords::set_generic_password(service, email, &json).map_err(fail)
}

pub fn load(service: &str, email: &str) -> Result<Credentials> {
    let json = passwords::get_generic_password(service, email).map_err(fail)?;
    serde_json::from_slice(&json).map_err(fail)
}

pub fn delete(service: &str, email: &str) -> Result<()> {
    match passwords::delete_generic_password(service, email) {
        Err(e) if e.code() == NOT_FOUND => Ok(()),
        result => result.map_err(fail),
    }
}

pub fn save_app(client: &OAuthClient) -> Result<()> {
    passwords::set_generic_password(APP, "client", &serde_json::to_vec(client).map_err(fail)?).map_err(fail)
}

pub fn load_app() -> Result<Option<OAuthClient>> {
    match passwords::get_generic_password(APP, "client") {
        Ok(json) => serde_json::from_slice(&json).map(Some).map_err(fail),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(fail(e)),
    }
}
