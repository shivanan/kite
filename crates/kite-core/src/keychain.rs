//! Login credentials in the macOS Keychain, one entry per account for mail and one for its calendar.
//! They are apart so that a problem with one never touches the other.

use crate::oauth::Credentials;
use crate::{Error, Result};
use security_framework::passwords;

pub const MAIL: &str = "kite.gmail";
pub const CALENDAR: &str = "kite.calendar";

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
    const NOT_FOUND: i32 = -25300;
    match passwords::delete_generic_password(service, email) {
        Err(e) if e.code() == NOT_FOUND => Ok(()),
        result => result.map_err(fail),
    }
}
