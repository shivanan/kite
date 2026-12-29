//! Kite's engine. Nothing here depends on the user interface.

pub mod actions;
pub mod agenda;
pub mod attachments;
pub mod backup;
pub mod calendar;
pub mod calendar_sync;
pub mod compose;
pub mod dates;
pub mod demo;
pub mod email_html;
pub mod error;
pub mod event_changes;
pub mod event_sender;
pub mod gmail;
pub mod google;
pub mod google_calendar;
pub mod invitations;
pub mod keychain;
pub mod links;
pub mod log;
pub mod logins;
pub mod mail;
pub mod oauth;
pub mod quotes;
pub mod reminders;
pub mod repeats;
pub mod outbox;
pub mod people;
pub mod quota;
pub mod send;
pub mod snippets;
pub mod splits;
pub mod store;
pub mod sync;
pub mod timers;

pub use error::{Error, Result};
