//! Asks Pangram whether a text was written by AI. Only when you press the button, and only with your own key.
//!
//!   text --`start`--> a task --`result`, again and again--> a verdict
//!
//! Pangram charges for each task, so a task that takes long is kept and asked about later rather than started again.

use crate::mail::{html_to_lines, Mail};
use crate::quotes;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const API: &str = "https://text.external-api.pangram.com";
/// Between two looks at a task.
const PAUSE: Duration = Duration::from_millis(700);
/// For one check. Most take a few seconds.
const PATIENCE: Duration = Duration::from_secs(45);

/// Parts of the text, from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    pub headline: String,
    pub ai: f64,
    pub assisted: f64,
    pub human: f64,
    pub words: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// There is no key, or Pangram doesn't know it.
    Key,
    /// The account has nothing left to pay with.
    Credits,
    /// Too many checks at once.
    Busy,
    /// Not done yet. Asking again goes on waiting for the same check.
    Slow,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub reason: Reason,
    pub message: String,
    /// A check that was started may still be fine.
    #[serde(skip)]
    pub transient: bool,
}

impl Problem {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self { reason, message: message.into(), transient: false }
    }

    fn from_status(status: u16) -> Self {
        match status {
            401 => Self::new(Reason::Key, "Pangram didn't accept your API key. It may be mistyped or no longer in use."),
            402 => Self::new(Reason::Credits, "Your Pangram account has run out of credits. Add some, then check again."),
            403 => Self::new(Reason::Key, "Your Pangram API key isn't allowed to check text."),
            429 => Self::new(Reason::Busy, "You have reached Pangram's limit for now. Wait a minute, then check again."),
            413 | 422 => Self::new(Reason::Other, "Pangram can't check this text. It may be too short or too long."),
            500.. => Self { transient: true, ..Self::new(Reason::Other, format!("Pangram isn't working right now ({status}). Try again later.")) },
            _ => Self::new(Reason::Other, format!("Pangram refused the check ({status}).")),
        }
    }
}

type Answer<T> = std::result::Result<T, Problem>;

fn unreachable(_: reqwest::Error) -> Problem {
    Problem { transient: true, ..Problem::new(Reason::Other, "Kite couldn't reach Pangram. Check your connection and try again.") }
}

fn unreadable(_: reqwest::Error) -> Problem {
    Problem::new(Reason::Other, "Pangram's answer made no sense to Kite. Try again later.")
}

pub struct Pangram {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl Pangram {
    pub fn new(base: &str, key: &str) -> Answer<Self> {
        // The key must not follow a redirect to somewhere else.
        let http = reqwest::Client::builder().user_agent("Kite").timeout(Duration::from_secs(20)).redirect(reqwest::redirect::Policy::none()).build().map_err(unreachable)?;
        Ok(Self { http, base: base.into(), key: key.into() })
    }

    async fn ask(&self, request: reqwest::RequestBuilder) -> Answer<reqwest::Response> {
        let mut key = reqwest::header::HeaderValue::from_str(&self.key).map_err(|_| Problem::from_status(401))?;
        key.set_sensitive(true);
        let response = request.header("x-api-key", key).send().await.map_err(unreachable)?;
        if response.status().is_success() { Ok(response) } else { Err(Problem::from_status(response.status().as_u16())) }
    }

    /// Starts a check, which is what costs credits. Returns the name of the task.
    pub async fn start(&self, text: &str) -> Answer<String> {
        #[derive(Deserialize)]
        struct Started {
            task_id: String,
        }
        let body = serde_json::json!({"text": text, "model": "default", "public_dashboard_link": false});
        let started: Started = self.ask(self.http.post(format!("{}/task", self.base)).json(&body)).await?.json().await.map_err(unreadable)?;
        // It becomes part of an address.
        if started.task_id.is_empty() || !started.task_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(Problem::new(Reason::Other, "Pangram's answer made no sense to Kite. Try again later."));
        }
        Ok(started.task_id)
    }

    /// `None` while it is still being checked.
    async fn look(&self, task: &str) -> Answer<Option<Verdict>> {
        #[derive(Deserialize)]
        struct Task {
            stage: String,
            #[serde(default)]
            headline: String,
            #[serde(default)]
            fraction_ai: f64,
            #[serde(default)]
            fraction_ai_assisted: f64,
            #[serde(default)]
            fraction_human: f64,
            #[serde(default)]
            text: String,
        }
        let task: Task = self.ask(self.http.get(format!("{}/task/{task}", self.base))).await?.json().await.map_err(unreadable)?;
        match task.stage.as_str() {
            "STAGE_SUCCESS" => Ok(Some(Verdict {
                headline: task.headline, ai: task.fraction_ai, assisted: task.fraction_ai_assisted, human: task.fraction_human, words: count(&task.text),
            })),
            "STAGE_FAILED" => Err(Problem::new(Reason::Other, "Pangram couldn't check this text. It may be too short.")),
            _ => Ok(None),
        }
    }

    /// Waits for a check to finish. Trouble on the way is no reason to give up something already paid for.
    pub async fn result(&self, task: &str) -> Answer<Verdict> {
        let waited = async {
            loop {
                match self.look(task).await {
                    Ok(Some(verdict)) => return Ok(verdict),
                    Err(p) if p.reason != Reason::Busy => return Err(p),
                    _ => tokio::time::sleep(PAUSE).await,
                }
            }
        };
        tokio::time::timeout(PATIENCE, waited).await
            .unwrap_or_else(|_| Err(Problem::new(Reason::Slow, "Pangram is taking longer than usual. Check again in a moment: it goes on with the same check.")))
    }

    /// What is left in the account, in dollars. Free to ask, so it also shows whether the key works.
    pub async fn balance(&self) -> Answer<Option<f64>> {
        #[derive(Deserialize)]
        struct Balance {
            available_balance_usd: Option<String>,
        }
        let balance: Balance = self.ask(self.http.get(format!("{}/balance", self.base))).await?.json().await.map_err(unreadable)?;
        Ok(balance.available_balance_usd.and_then(|b| b.parse().ok()))
    }
}

pub fn count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// How mail programs mark a signature. Everything from there on is left out.
const SIGNATURES: &[&str] = &["class=\"gmail_signature", "id=\"signature\"", "id=\"applemailsignature\"", "id=\"ms-outlook-mobile-signature\"", "class=\"moz-signature"];
/// Lines that end a message. What follows is who wrote it.
const CLOSINGS: &[&str] = &[
    "best", "best regards", "regards", "kind regards", "warm regards", "warmly", "sincerely", "yours sincerely", "yours truly", "thanks", "many thanks", "thank you",
    "thanks and regards", "thanks & regards", "thanks so much", "cheers", "all the best", "best wishes", "respectfully", "cordially",
];
/// A closing with more lines than this after it is probably not one.
const LONGEST_SIGNATURE: usize = 12;

/// What the sender of an email wrote in it, without the signature and the emails quoted below.
pub fn own_words(mail: &Mail) -> String {
    let forwarded = quotes::is_forward(&mail.subject);
    let all = match &mail.html {
        Some(html) => {
            let own = quotes::split(html).filter(|_| !forwarded).map_or(html.as_str(), |(before, _, _)| before);
            let lower = own.to_ascii_lowercase();
            let end = SIGNATURES.iter().filter_map(|s| lower.find(s)).min().and_then(|at| own[..at].rfind('<'));
            let words = html_to_lines(&own[..end.unwrap_or(own.len())]);
            // Some put the whole email into what they call a signature.
            if words.trim().is_empty() { html_to_lines(own) } else { words }
        }
        None => if forwarded { mail.text.clone() } else { quotes::split_text(&mail.text).0.into() },
    };
    let lines: Vec<&str> = all.lines().collect();
    let filled = |lines: &[&str]| lines.iter().filter(|l| !l.trim().is_empty()).count();
    let ends = |i: usize| {
        let line = lines[i].trim();
        let closing = line.trim_end_matches([',', '.', '!']).to_lowercase();
        line == "--" || ((line.starts_with("Sent from my ") || CLOSINGS.contains(&closing.as_str())) && filled(&lines[i + 1..]) <= LONGEST_SIGNATURE)
    };
    let end = (0..lines.len()).find(|&i| ends(i) && filled(&lines[..i]) > 0).unwrap_or(lines.len());
    lines[..end].join("\n").trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn words(html: &str) -> String {
        own_words(&Mail { html: Some(html.into()), ..Mail::default() })
    }

    #[test]
    fn signatures_and_quotes_are_left_out() {
        let quote = "<div class=\"gmail_quote\">On Monday, Ann wrote:<blockquote>old</blockquote></div>";
        assert_eq!(words(&format!("<div>Hi Alex,</div><div>New plan.</div><div class=\"gmail_signature\">Ben<br>Acme</div>{quote}")), "Hi Alex,\nNew plan.");
        assert_eq!(words("<p>New plan.</p><p>Best regards,<br>Maya Lindqvist · Project lead</p>"), "New plan.");
        assert_eq!(words("<div class=\"gmail_signature\">All of it is here.</div>"), "All of it is here.");
        let text = |t: &str| own_words(&Mail { text: t.into(), ..Mail::default() });
        assert_eq!(text("Yes, Friday.\n\n-- \nBen\n\nOn Mon, Ann wrote:\n> old"), "Yes, Friday.");
        assert_eq!(text("Fine.\n\nSent from my iPhone"), "Fine.");
        let long = format!("Thanks!\n{}", "A line of the message itself.\n".repeat(20));
        assert_eq!(text(&long), long.trim(), "an email may also start with thanks");
        assert_eq!(text("Thanks,\nBen"), "Thanks,\nBen", "or be nothing else");
    }

    async fn server(status: u16) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/task")).respond_with(ResponseTemplate::new(status).set_body_json(json!({"task_id": "t-1"}))).mount(&server).await;
        server
    }

    #[tokio::test]
    async fn a_check_waits_for_its_result() {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/task")).and(header("x-api-key", "k")).and(body_partial_json(json!({"text": "a b c", "public_dashboard_link": false})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"task_id": "t-1"}))).expect(1).mount(&server).await;
        // First too many questions, then not ready, then done.
        Mock::given(path("/task/t-1")).respond_with(ResponseTemplate::new(429)).up_to_n_times(1).mount(&server).await;
        Mock::given(path("/task/t-1")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"task_id": "t-1", "stage": "STAGE_PREPROCESSING"}))).up_to_n_times(1).mount(&server).await;
        Mock::given(path("/task/t-1")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"stage": "STAGE_SUCCESS", "text": "a b c", "headline": "AI Assisted",
            "fraction_ai": 0.0, "fraction_ai_assisted": 0.6, "fraction_human": 0.4, "windows": []}))).mount(&server).await;
        let pangram = Pangram::new(&server.uri(), "k").unwrap();
        let task = pangram.start("a b c").await.unwrap();
        assert_eq!(pangram.result(&task).await.unwrap(), Verdict { headline: "AI Assisted".into(), ai: 0.0, assisted: 0.6, human: 0.4, words: 3 });
    }

    #[tokio::test]
    async fn each_refusal_says_what_to_do() {
        for (status, reason, says) in [(401, Reason::Key, "API key"), (402, Reason::Credits, "credits"), (429, Reason::Busy, "limit"), (422, Reason::Other, "too short"), (503, Reason::Other, "later")] {
            let server = server(status).await;
            let problem = Pangram::new(&server.uri(), "k").unwrap().start("x").await.unwrap_err();
            assert!(problem.reason == reason && problem.message.contains(says), "{problem:?}");
        }
        assert_eq!(Pangram::new("http://127.0.0.1:1", "a\nb").unwrap().start("x").await.unwrap_err().reason, Reason::Key, "a key with a line break");
        let server = MockServer::start().await;
        Mock::given(path("/task/t")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"stage": "STAGE_FAILED", "headline": "preprocessing: no valid text"}))).mount(&server).await;
        Mock::given(path("/balance")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"available_balance_usd": "12.50000"}))).mount(&server).await;
        let pangram = Pangram::new(&server.uri(), "k").unwrap();
        assert!(pangram.result("t").await.unwrap_err().message.contains("too short"));
        assert_eq!(pangram.balance().await.unwrap(), Some(12.5));
    }
}
