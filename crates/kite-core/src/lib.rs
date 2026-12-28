//! Kite's engine. Nothing here depends on the user interface.

pub mod email_html;
pub mod error;
pub mod gmail;
pub mod keychain;
pub mod oauth;
pub mod send;

pub use error::{Error, Result};
