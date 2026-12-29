pub type Result<T> = std::result::Result<T, Error>;

/// Every failure has a name so the UI can say what happened and what to do next.
/// Messages must never contain tokens or email content.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Google login expired or was revoked ({0}). Sign in again.")]
    LoginExpired(String),
    #[error("Your Workspace admin blocks this app. Ask them to allow it under Security > API controls > App access control.")]
    BlockedByAdmin,
    #[error("Google login failed: {0}")]
    Login(String),
    #[error("Google login timed out waiting for the browser.")]
    LoginTimedOut,
    #[error("Google asked Kite to slow down.")]
    RateLimited,
    /// Something you entered can't be used. Says why.
    #[error("{0}")]
    Unusable(&'static str),
    #[error("Not found in Gmail.")]
    NotFound,
    #[error("Google rejected the access token.")]
    Unauthorized,
    /// Google no longer knows what changed since the last look, so everything has to be read again.
    #[error("Google has forgotten where Kite had read up to.")]
    Forgotten,
    /// Somebody changed it since Kite last looked.
    #[error("It was changed by someone else meanwhile.")]
    Changed,
    #[error("Kite wasn't given permission for this. Sign in again and leave every box ticked.")]
    NotAllowed,
    #[error("The Google Calendar API is turned off for this Google Cloud project. Turn it on at console.cloud.google.com, then wait a few minutes.")]
    TurnedOff,
    #[error("The server answered {status}: {reason}")]
    Api { status: u16, reason: String },
    #[error("Could not reach Google: {0}")]
    Network(String),
    #[error("Google sent a reply Kite could not read: {0}")]
    BadResponse(String),
    #[error("Keychain error: {0}")]
    Keychain(String),
    #[error("Local mail database error: {0}")]
    Database(rusqlite::Error),
    #[error("Your disk is almost full, so Kite has stopped saving mail. Free some space and it will carry on.")]
    DiskFull,
    #[error("Kite's mail file is damaged. Quit Kite and open it again to repair it.")]
    Damaged,
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::{DatabaseCorrupt, DiskFull, NotADatabase};
        match e.sqlite_error_code() {
            Some(DiskFull) => Error::DiskFull,
            Some(DatabaseCorrupt | NotADatabase) => Error::Damaged,
            _ => Error::Database(e),
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // URLs can carry search text, so strip them.
        let decode = e.is_decode();
        let text = e.without_url().to_string();
        if decode {
            Error::BadResponse(text)
        } else {
            Error::Network(text)
        }
    }
}
