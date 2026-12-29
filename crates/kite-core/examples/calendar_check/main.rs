//! Tries what Kite does to events with the real Google Calendar, on a calendar made for it. A developer tool, not part of the app.
//!
//!   cargo run -p kite-core --example calendar_check -- path/to/client_secret.json
//!
//! Only touches calendars called "Kite test" and "Kite test 2", adds no guests, so nobody is emailed, and keeps no login.

mod steps;

use kite_core::google_calendar::{GoogleCalendar, API};
use kite_core::oauth::{self, OAuthClient};
use kite_core::{logins, Error};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

async fn run() -> Outcome {
    let file = std::env::args().nth(1).ok_or("usage: calendar_check <client_secret.json>")?;
    let client = OAuthClient::from_google_json(&std::fs::read_to_string(file)?)?;
    println!("Opening Google sign-in in your browser. Choose the account that has the \"{}\" calendar.", steps::NAMES[0]);
    let (_, token) = oauth::login(&client, oauth::CALENDAR, None, |url| open::that_detached(url)).await?;
    if !token.allows(oauth::CALENDAR) {
        return Err(Error::NotAllowed.into());
    }
    let google = GoogleCalendar::new(API, &token.access_token)?;
    let listed = google.calendars().await?;
    if let Some(main) = listed.iter().find(|c| c.primary) {
        logins::signed_in_again(&main.id)?;
    }
    let found = steps::choose(&listed)?;
    println!("Using only: {}\n", found.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>().join(", "));
    let results = steps::run(google, &found).await?;
    for (ok, what) in &results {
        println!("{}  {what}", if *ok { "PASS" } else { "FAIL" });
    }
    let failed = results.iter().filter(|(ok, _)| !ok).count();
    println!("\n{}", if failed == 0 { "All passed. You can connect your calendars in Kite.".into() } else { format!("{failed} failed. Don't connect your calendars yet.") });
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
