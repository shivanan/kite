//! Kite's engine. Nothing here depends on the user interface.

pub mod actions;
pub mod backup;
pub mod compose;
pub mod demo;
pub mod email_html;
pub mod error;
pub mod gmail;
pub mod keychain;
pub mod log;
pub mod logins;
pub mod mail;
pub mod oauth;
pub mod outbox;
pub mod quota;
pub mod send;
pub mod snippets;
pub mod splits;
pub mod store;
pub mod sync;
pub mod timers;

pub use error::{Error, Result};
