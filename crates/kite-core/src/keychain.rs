//! Login credentials in the macOS Keychain, one entry per account.

use crate::oauth::Credentials;
use crate::{Error, Result};
use security_framework::passwords;

const SERVICE: &str = "kite.gmail";

fn fail(e: impl std::fmt::Display) -> Error {
    Error::Keychain(e.to_string())
}

pub fn save(email: &str, credentials: &Credentials) -> Result<()> {
    let json = serde_json::to_vec(credentials).map_err(fail)?;
    passwords::set_generic_password(SERVICE, email, &json).map_err(fail)
}

pub fn load(email: &str) -> Result<Credentials> {
    let json = passwords::get_generic_password(SERVICE, email).map_err(fail)?;
    serde_json::from_slice(&json).map_err(fail)
}

pub fn delete(email: &str) -> Result<()> {
    const NOT_FOUND: i32 = -25300;
    match passwords::delete_generic_password(SERVICE, email) {
        Err(e) if e.code() == NOT_FOUND => Ok(()),
        result => result.map_err(fail),
    }
}
