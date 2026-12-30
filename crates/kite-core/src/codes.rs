//! Finds the one-time code or sign-in link in an email, on this computer only.
//!
//!   email --`find`--> the one code or link it is about, or nothing if that isn't clear
//!
//! Nothing it finds is stored, so a better `find` also works on the mail you already have. To improve it:
//!   1. Save the email it got wrong as a file in `tests/codes`, with what it should find. Change real codes and names.
//!   2. Change the lists below, or the points in `code` and `link`, until `cargo test -p kite-core codes` passes.
//!
//! `cargo run -p kite-core --example codes_check` shows what it finds in your own mail.

use crate::links::{anchors, secure, wrapped};
use crate::mail::{unescape, Mail};
use crate::store::{Store, StoredMail};
use crate::Result;
use serde::Serialize;

pub(crate) const SCHEMA: &str = "
-- The sender's domain if Gmail could confirm it, or '' if not. NULL on mail from before Kite kept this.
ALTER TABLE messages ADD COLUMN verified TEXT;
PRAGMA user_version = 14;
";

/// Words that announce a code.
const CODE_WORDS: &[&str] = &[
    "verification code", "verify code", "authentication code", "security code", "confirmation code", "activation code", "access code", "login code",
    "log in code", "log-in code", "logon code", "sign in code", "sign-in code", "signin code", "single-use code", "single use code", "temporary code",
    "one-time code", "one time code", "one-time password", "one time password", "one-time passcode", "one time passcode", "one-time pin", "one time pin",
    "passcode", "pass code", "otp", "2fa code", "two-factor code", "two-step code", "enter this code", "enter the code", "enter the following code",
    "use this code", "use the code", "use code", "following code", "your code", "pin code", "verification pin", "launch code", "device code",
    "código de verificación", "código de seguridad", "code de vérification", "code de sécurité", "bestätigungscode", "sicherheitscode",
    "codice di verifica", "código de verificação", "verificatiecode", "验证码", "驗證碼", "認証コード", "인증번호",
];
/// These say little by themselves, so the code has to follow at once or stand alone.
const WEAK_CODE_WORDS: &[&str] = &["code", "pin"];
/// Codes for something else.
const OTHER_CODES: &[&str] = &[
    "promo code", "promotion code", "promotional code", "discount code", "coupon code", "voucher code", "gift code", "referral code", "invite code", "offer code",
    "zip code", "postal code", "post code", "area code", "country code", "dial code", "qr code", "bar code", "source code", "error code", "status code", "exit code",
    "product code", "item code", "booking code", "reservation code", "tracking code", "reference code", "swift code", "sort code", "branch code", "bank code", "dress code", "code review",
];
/// An email that sells something: letters and digits in it are more likely a discount.
const SHOP_WORDS: &[&str] = &["% off", "discount", "coupon", "promo", "voucher", "checkout", "your booking", "your reservation"];
/// A number after one of these is not a code.
const NUMBERED: &[&str] = &["order", "invoice", "receipt", "ref", "reference", "ticket", "case", "account", "acct", "card", "customer", "policy", "tracking", "phone", "tel", "call",
    "fax", "po", "suite", "box", "id", "version", "build", "year", "since", "copyright", "©", "usd", "eur", "gbp", "sgd", "lkr", "rs", "rm", "inr", "issue", "pr", "singapore"];
/// Or before one of these.
const UNITS: &[&str] = &["minute", "minutes", "min", "mins", "hour", "hours", "hrs", "day", "days", "second", "seconds", "people", "points", "usd", "eur", "gbp", "sgd", "lkr", "items", "users"];
const FILLERS: &[&str] = &["is", "no", "number", "the", "ending", "in", "of", "a", "nr", "below", "here", "your", "to", "enter", "verification"];

/// What an email with such a link is about. Counted in the subject and in the text.
const LINK_WORDS: &[&str] = &["magic link", "sign-in link", "sign in link", "signin link", "login link", "log in link", "log-in link", "verification link", "confirmation link", "activation link",
    "verify your email", "verify your e-mail", "verify email", "verify your account", "verify your address", "verify your identity", "confirm your email", "confirm your e-mail", "confirm email",
    "confirm your account", "confirm your address", "confirm your subscription", "confirm your sign", "activate your account", "complete your registration", "complete your sign", "finish signing"];
/// Only in the subject, because these are common in ordinary emails.
const LINK_SUBJECTS: &[&str] = &["reset your password", "password reset", "reset password"];
const WEAK_LINK_SUBJECTS: &[&str] = &["log in to", "login to", "sign in to", "sign-in to", "your login", "your sign-in", "your sign in"];
/// Said about things that work once.
const ONCE_WORDS: &[&str] = &["expire", "didn't request", "did not request", "didn’t request", "didn't try", "did not try", "didn’t try", "only be used once", "one-time", "ignore this email", "safely ignore", "valid for"];
/// What the button says, and what that makes it.
const BUTTONS: &[(&str, &str)] = &[
    ("reset", "password reset link"), ("new password", "password reset link"), ("choose a password", "password reset link"), ("change password", "password reset link"),
    ("sign in", "sign-in link"), ("sign-in", "sign-in link"), ("signin", "sign-in link"), ("log in", "sign-in link"), ("log-in", "sign-in link"), ("login", "sign-in link"), ("magic link", "sign-in link"),
    ("verify", "confirmation link"), ("confirm", "confirmation link"), ("activate", "confirmation link"), ("complete", "confirmation link"), ("finish sign", "confirmation link"),
];
/// Lines that say where a request came from.
const ORIGINS: &[&str] = &["device", "browser", "operating system", "location", "approximate location"];

/// Points needed to be shown at all, and to be clearly better than the next.
const ENOUGH_CODE: i32 = 55;
const ENOUGH_LINK: i32 = 75;
const CLEARLY: i32 = 5;
/// Longer ones are articles, unless their subject says otherwise.
const LONG: usize = 6_000;

const MINUTE: i64 = 60_000;
/// The inbox shows nothing older, whatever the email says.
pub const RECENT: i64 = 30 * MINUTE;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum What {
    Code {
        /// To copy.
        value: String,
        /// As the email writes it.
        written: String,
    },
    Link {
        url: String,
        /// What its button says.
        title: String,
        /// The domain it opens.
        site: String,
        /// That is the sender's own.
        own: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    #[serde(flatten)]
    pub what: What,
    /// Such as `verification code`.
    pub name: &'static str,
    /// When it stops working, if the email says so.
    pub expires: Option<i64>,
    /// When the inbox stops showing it.
    pub until: i64,
    /// The sender's domain if Gmail confirmed it, `""` if it couldn't, or `None` if Kite doesn't know.
    pub verified: Option<String>,
    /// Such as `Chrome on macOS · Colombo`.
    pub origin: String,
}

/// The code or link this email is about. When two are equally likely it is neither: showing the wrong one is worse than none.
pub fn find(mail: &Mail) -> Option<Found> {
    let subject = lower(&mail.subject);
    if subject.starts_with("re:") || mail.labels.iter().any(|l| l == "SENT") {
        return None;
    }
    let page = Page::read(mail)?;
    let (what, name, usual) = match code(&page) {
        Some(code) => (code, "verification code", 10 * MINUTE),
        None => link(mail, &page).map(|(link, name)| (link, name, 20 * MINUTE))?,
    };
    let expires = lifetime(&page).map(|time| mail.date + time);
    Some(Found { what, name, expires, until: expires.unwrap_or(mail.date + usual).min(mail.date + RECENT), verified: mail.verified.clone(), origin: origin(&page) })
}

/// The newest email of a conversation that has one, by position.
pub fn in_thread(messages: &[StoredMail]) -> Option<(usize, Found)> {
    messages.iter().enumerate().rev().take(5).find_map(|(i, m)| Some((i, find(&m.mail)?)))
}

/// A recent email in the inbox that may have one.
pub struct Recent {
    pub message: i64,
    pub account: i64,
    pub thread: i64,
    pub mail: Mail,
}

impl Store {
    /// Inbox emails since `since` whose sender Gmail confirmed, newest first.
    pub fn recent_mail(&self, since: i64) -> Result<Vec<Recent>> {
        let db = self.read();
        // A message's ID starts with its date, so this reads only the newest rows.
        let mut query = db.prepare_cached(
            "SELECT m.id, m.account_id, t.id, m.date, m.from_name, m.from_addr, m.subject, m.verified, b.html, b.text, m.gmail_id
             FROM messages m JOIN bodies b ON b.message_id=m.id JOIN threads t ON t.account_id=m.account_id AND t.gmail_id=m.thread_id
             WHERE m.id>? AND m.verified<>'' AND EXISTS(SELECT 1 FROM message_labels l WHERE l.message_id=m.id AND l.label='INBOX')
             ORDER BY m.id DESC LIMIT 200")?;
        let rows = query.query_map([since.max(0) * 1000], |r| Ok(Recent {
            message: r.get(0)?, account: r.get(1)?, thread: r.get(2)?,
            mail: Mail {
                date: r.get(3)?, from_name: r.get(4)?, from_addr: r.get(5)?, subject: r.get(6)?, verified: r.get(7)?, html: r.get(8)?, text: r.get(9)?, gmail_id: r.get(10)?,
                ..Mail::default()
            },
        }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Lower case without moving anything, so that positions stay the same.
fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// An email as lines of words, the subject first.
struct Page {
    text: String,
    low: String,
    /// How long the subject is.
    subject: usize,
}

impl Page {
    fn read(mail: &Mail) -> Option<Self> {
        let body = match &mail.html {
            Some(html) => lines(html),
            None => mail.text.lines().map(tidy).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"),
        };
        let subject = tidy(&mail.subject);
        let text = format!("{subject}\n{body}");
        let mut low = lower(&text);
        for other in OTHER_CODES {
            low = low.replace(other, &" ".repeat(other.len()));
        }
        let page = Page { subject: subject.len(), text, low };
        let about = |s: &str| CODE_WORDS.iter().chain(LINK_WORDS).chain(LINK_SUBJECTS).chain(WEAK_LINK_SUBJECTS).chain(WEAK_CODE_WORDS).any(|w| !places(s, w).is_empty());
        (page.text.len() < LONG || about(&page.low[..page.subject])).then_some(page)
    }

    fn has(&self, words: &[&str]) -> bool {
        words.iter().any(|w| self.low.contains(w))
    }
}

/// Without invisible characters, and with single spaces.
fn tidy(line: &str) -> String {
    let seen: String = line.chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{34f}' | '\u{ad}' | '\u{feff}' | '\u{2060}')).collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What an HTML email says, with a new line wherever the page has one. A code is often alone on its line, sometimes with each digit in a box of its own.
pub(crate) fn lines(html: &str) -> String {
    let (mut out, mut at) = (String::with_capacity(html.len() / 4), 0);
    let lower = lower(html);
    while let Some(start) = html[at..].find('<').map(|i| at + i) {
        out.push_str(&html[at..start].replace(['\n', '\r'], " "));
        if lower[start..].starts_with("<!--") {
            at = lower[start..].find("-->").map_or(html.len(), |i| start + i + 3);
            continue;
        }
        let end = html[start..].find('>').map_or(html.len(), |i| start + i + 1);
        let name: &str = lower[start + 1..end].trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
        at = end;
        if matches!(name, "style" | "script" | "title") && !lower[start..].starts_with("</") {
            at = lower[end..].find(&format!("</{name}")).map_or(html.len(), |i| end + i);
        } else if !matches!(name, "a" | "b" | "i" | "u" | "em" | "strong" | "span" | "font" | "code" | "mark" | "small" | "big" | "sup" | "sub" | "wbr") {
            out.push('\n');
        }
    }
    out.push_str(&html[at.min(html.len())..].replace(['\n', '\r'], " "));
    let rows: Vec<String> = entities(&out).lines().map(tidy).filter(|l| !l.is_empty()).collect();
    let mut joined: Vec<String> = vec![];
    let mut boxes = false;
    for row in rows {
        let single = row.len() == 1 && row.bytes().all(|b| b.is_ascii_digit());
        match joined.last_mut() {
            Some(last) if single && boxes => last.push_str(&row),
            _ => joined.push(row),
        }
        boxes = single;
    }
    joined.join("\n")
}

/// Characters written as numbers, which hide spaces and digits.
fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut parts = text.split("&#");
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let known = part.split_once(';').and_then(|(number, rest)| {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            Some((char::from_u32(code)?, rest))
        });
        match known {
            Some((c, rest)) => {
                out.push(c);
                out.push_str(rest);
            }
            None => {
                out.push_str("&#");
                out.push_str(part);
            }
        }
    }
    unescape(&out.replace("&zwnj;", "").replace("&shy;", "").replace("&rsquo;", "’").replace("&middot;", "·"))
}

/// Where a word or phrase is, but not inside a longer word.
fn places(low: &str, phrase: &str) -> Vec<(usize, usize)> {
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    low.match_indices(phrase).map(|(at, _)| (at, at + phrase.len()))
        .filter(|(a, b)| !phrase.is_ascii() || (!letter(low[..*a].chars().next_back()) && !letter(low[*b..].chars().next()))).collect()
}

struct Word<'a> {
    at: usize,
    /// As written, and without the punctuation around it.
    raw: &'a str,
    word: &'a str,
}

fn words(line: &str, from: usize) -> Vec<Word<'_>> {
    line.split(' ').filter(|w| !w.is_empty()).map(|raw| {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '#' | '+' | '$' | '€' | '£' | '©' | '%' | '/' | '@'));
        Word { at: from + (raw.as_ptr() as usize - line.as_ptr() as usize), raw, word }
    }).collect()
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Capital letters with digits among them.
fn mixed(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()) && s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_uppercase())
}

/// The code that starts at this word, if any, and how many words it takes.
fn read(words: &[Word], i: usize) -> Option<(String, usize)> {
    let word = words[i].word;
    let single = |w: &Word| w.word.len() == 1 && digits(w.word);
    if single(&words[i]) {
        let run = words[i..].iter().take_while(|w| single(w)).count();
        let first = i == 0 || !single(&words[i - 1]);
        return (first && (4..=8).contains(&run)).then(|| (words[i..i + run].iter().map(|w| w.word).collect(), run));
    }
    let number = |i: Option<usize>| i.and_then(|i| words.get(i)).is_some_and(|w| w.word.starts_with(|c: char| c.is_ascii_digit() || c == '+'));
    if number(i.checked_sub(1)) {
        return None;
    }
    // Two halves. More parts than that are a phone or card number.
    if digits(word) && number(Some(i + 1)) {
        let next = words[i + 1].word;
        let halves = digits(next) && next.len() == word.len() && matches!(word.len(), 3 | 4) && words[i].raw.ends_with(word) && !number(Some(i + 2));
        return halves.then(|| (format!("{word}{next}"), 2));
    }
    let right = |s: &str| (4..=8).contains(&s.len()) && (digits(s) || mixed(s));
    if right(word) {
        return Some((word.into(), 1));
    }
    let (a, b) = word.split_once('-')?;
    // Google's start with "G-", which you don't type.
    if a.len() == 1 && digits(b) && right(b) {
        return Some((b.into(), 1));
    }
    let capital = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    let halves = a.len() == b.len() && matches!(a.len(), 3 | 4) && capital(a) && capital(b);
    halves.then(|| (if digits(a) && digits(b) { format!("{a}{b}") } else { word.into() }, 1))
}

fn code(page: &Page) -> Option<What> {
    let find = |list: &[&str]| list.iter().flat_map(|w| places(&page.low, w)).collect::<Vec<_>>();
    let (strong, weak) = (find(CODE_WORDS), find(WEAK_CODE_WORDS));
    if strong.is_empty() && weak.is_empty() {
        return None;
    }
    let sells = page.has(SHOP_WORDS);
    // Points, the code, and how it is written.
    let mut best: Vec<(i32, String, String)> = vec![];
    let mut at = 0;
    let mut above = "";
    for line in page.text.split('\n') {
        let row = words(line, at);
        for i in 0..row.len() {
            let Some((value, used)) = read(&row, i) else { continue };
            let (start, end) = (row[i].at, row[i + used - 1].at + row[i + used - 1].raw.len());
            let alone = used == row.len();
            if not_a_code(&row, i, used, if alone { above } else { "" }) || (sells && !digits(&value)) {
                continue;
            }
            // How near the words are that announce it: right before is best.
            let near = |from: &[(usize, usize)]| from.iter().map(|&(a, b)| {
                if b <= start {
                    let between = &page.low[b..start];
                    let direct = between.split(|c: char| !c.is_alphanumeric()).all(|w| w.is_empty() || FILLERS.contains(&w));
                    if between.len() > 120 { 0 } else { 50 - between.len() as i32 / 5 + if direct { 20 } else { 0 } }
                } else if a >= end && a - end <= 40 { 45 - (a - end) as i32 / 4 } else { 0 }
            }).max().unwrap_or(0);
            let mut points = near(&strong).max(near(&weak) - 15);
            if points <= 0 {
                // Far from any of them, so only something that stands out.
                points = if alone && !strong.is_empty() { 20 } else { continue };
            }
            points += if alone { 25 } else { 0 } + if value.len() == 6 && digits(&value) { 10 } else if digits(&value) { 5 } else { 0 };
            if start < page.subject && digits(&value) {
                points += 20;
            }
            // 2026 is most often a year.
            if value.len() == 4 && matches!(&value[..2], "19" | "20") && digits(&value) {
                points -= 30;
            }
            let written = page.text[start..end].trim_matches(|c: char| !c.is_alphanumeric()).to_string();
            match best.iter_mut().find(|b| b.1 == value) {
                Some(known) => known.0 = known.0.max(points) + CLEARLY,
                None => best.push((points, value, written)),
            }
        }
        at += line.len() + 1;
        above = line;
    }
    best.sort_by_key(|b| -b.0);
    let (points, value, written) = best.first()?.clone();
    let clear = best.get(1).is_none_or(|next| points - next.0 >= CLEARLY);
    (points >= ENOUGH_CODE && clear).then_some(What::Code { value, written })
}

/// An order number, an amount, a phone number and so on. `above` is the line before, for a number that stands alone.
fn not_a_code(row: &[Word], i: usize, used: usize, above: &str) -> bool {
    let last = &row[i + used - 1];
    if row[i].raw.starts_with(['#', '+', '$', '€', '£', '/', '@']) || last.raw.ends_with(['%', '$', '€', '£']) {
        return true;
    }
    if row.get(i + used).is_some_and(|w| UNITS.contains(&lower(w.word).as_str())) {
        return true;
    }
    let numbers = |before: &[Word]| before.iter().rev().take(4).map(|w| lower(w.word)).find(|w| !w.is_empty() && !FILLERS.contains(&w.as_str())).is_some_and(|w| NUMBERED.contains(&w.as_str()) || w == "#");
    if i > 0 {
        let state = row[i - 1].raw;
        return numbers(&row[..i]) || (state.len() == 2 && state.bytes().all(|b| b.is_ascii_uppercase()) && state != "IS");
    }
    // Such as "Order number" as a heading of its own.
    let heading = words(above, 0);
    heading.len() <= 3 && numbers(&heading)
}

fn link(mail: &Mail, page: &Page) -> Option<(What, &'static str)> {
    let subject = &page.low[..page.subject];
    let says = |text: &str, list: &[&str]| list.iter().any(|w| text.contains(w));
    let topic = if says(subject, LINK_WORDS) || says(subject, LINK_SUBJECTS) { 40 } else if page.has(LINK_WORDS) { 25 } else if says(subject, WEAK_LINK_SUBJECTS) { 10 } else { return None };
    let once = if page.has(ONCE_WORDS) { 20 } else { 0 };
    // An email without HTML has only the address itself.
    let found: Vec<(String, String)> = match &mail.html {
        Some(html) => anchors(html).map(|(href, inside)| (entities(href), lines(inside).replace('\n', " "))).collect(),
        None => mail.text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '"')).filter(|w| w.starts_with("https://")).map(|w| (w.trim_end_matches(['.', ',']).to_string(), String::new())).collect(),
    };
    let mut best: Vec<(i32, String, What, &'static str)> = vec![];
    for (address, title) in found {
        let Some(url) = secure(&address) else { continue };
        let real = wrapped(&url);
        let Some(site) = real.as_ref().unwrap_or(&url).host_str().map(registrable) else { continue };
        let bare = title.is_empty() || title.contains("://");
        // The words of the button, or else those in the address.
        let words = if bare { lower(url.path()) } else { lower(&title) };
        if title.len() > 60 && !bare {
            continue;
        }
        let Some((_, name)) = BUTTONS.iter().find(|(word, _)| words.contains(word)) else { continue };
        // An alert about a new sign-in also has one of these, but isn't about it.
        if *name == "password reset link" && !says(subject, LINK_SUBJECTS) {
            continue;
        }
        let secret = url.path().split('/').map(str::to_string).chain(url.query_pairs().map(|(_, v)| v.into_owned())).any(|part| part.len() >= 16 && part.bytes().any(|b| b.is_ascii_digit()));
        let own = site == registrable(mail.from_addr.rsplit('@').next().unwrap_or_default());
        let points = topic + once + if bare { 25 } else { 40 } + if secret { 15 } else { 0 } + if own { 5 } else { 0 };
        let shown = if bare { mail.subject.trim().to_string() } else { title.clone() };
        let key = if bare { url.to_string() } else { lower(&title) };
        if !best.iter().any(|b| b.1 == key) {
            best.push((points, key, What::Link { url: url.into(), title: shown, site, own }, name));
        }
    }
    best.sort_by_key(|b| -b.0);
    let clear = best.get(1).is_none_or(|next| best[0].0 - next.0 >= CLEARLY);
    let (points, _, what, name) = best.into_iter().next()?;
    (points >= ENOUGH_LINK && clear).then_some((what, name))
}

/// How long the email says it works, in milliseconds.
fn lifetime(page: &Page) -> Option<i64> {
    let number = |word: &str| match word {
        "a" | "an" | "one" => Some(1), "two" => Some(2), "three" => Some(3), "five" => Some(5), "ten" => Some(10), "fifteen" => Some(15), "twenty" => Some(20), "thirty" => Some(30), "sixty" => Some(60),
        _ => word.parse::<i64>().ok(),
    };
    page.low.split('\n').flat_map(|line| line.split(['.', '!']))
        .filter(|s| ["expire", "valid", "good for", "active for", "within", "next "].iter().any(|w| s.contains(w)))
        .find_map(|sentence| {
            let words: Vec<&str> = sentence.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
            words.windows(2).find_map(|pair| {
                let unit = match pair[1] {
                    "minute" | "minutes" | "min" | "mins" => MINUTE,
                    "hour" | "hours" | "hr" | "hrs" => 60 * MINUTE,
                    "day" | "days" => 24 * 60 * MINUTE,
                    _ => return None,
                };
                number(pair[0]).filter(|n| (1..=1000).contains(n)).map(|n| n * unit)
            })
        })
}

fn origin(page: &Page) -> String {
    let mut found: Vec<&str> = vec![];
    let rows: Vec<&str> = page.text.split('\n').collect();
    for (i, row) in rows.iter().enumerate() {
        let Some((label, value)) = row.split_once(':') else { continue };
        if !ORIGINS.contains(&lower(label.trim()).as_str()) {
            continue;
        }
        let value = if value.trim().is_empty() { rows.get(i + 1).copied().unwrap_or_default() } else { value.trim() };
        if !value.is_empty() && value.chars().count() <= 60 && !value.contains("://") && !found.contains(&value) {
            found.push(value);
        }
    }
    found.join(" · ")
}

/// Second-level names under which countries hand out domains, such as `co.uk`.
const SHARED: &[&str] = &["co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go", "gob", "nom", "sch", "ltd", "plc"];
/// Services that give everyone a name of their own, so that two names under one of these have nothing to do with each other.
const HOSTS: &[&str] = &["github.io", "gitlab.io", "pages.dev", "workers.dev", "web.app", "firebaseapp.com", "herokuapp.com", "netlify.app", "vercel.app", "azurewebsites.net", "cloudfront.net",
    "amazonaws.com", "blogspot.com", "wordpress.com", "myshopify.com", "onmicrosoft.com", "appspot.com", "ngrok.io", "ngrok.app", "fly.dev", "onrender.com", "replit.app", "r2.dev", "run.app"];

/// The part of a host that somebody registered: `github.com` for `accounts.github.com`.
pub fn registrable(host: &str) -> String {
    let host = lower(host.trim_end_matches('.'));
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || digits(labels[labels.len() - 1]) {
        return host;
    }
    let last = |n: usize| labels[labels.len().saturating_sub(n)..].join(".");
    if let Some(service) = HOSTS.iter().find(|s| host.ends_with(&format!(".{s}"))) {
        return last(service.split('.').count() + 1);
    }
    let country = labels[labels.len() - 1].len() == 2 && SHARED.contains(&labels[labels.len() - 2]);
    last(if country { 3 } else { 2 })
}

/// The sender's domain if Gmail confirmed that the email came from there, or `""`. `results` is the first `Authentication-Results`
/// header: Gmail puts its own on top, so one the sender wrote doesn't count.
pub fn verified(results: &str, from: &str) -> String {
    let results = lower(results);
    let domain = registrable(from.rsplit('@').next().unwrap_or_default());
    let mut parts = results.split(';').map(str::trim);
    if domain.is_empty() || parts.next() != Some("mx.google.com") {
        return String::new();
    }
    let ours = |part: &str, names: &[&str]| part.split_whitespace().any(|word| {
        let Some((name, value)) = word.split_once('=') else { return false };
        names.contains(&name) && registrable(value.trim_matches('"').rsplit('@').next().unwrap_or_default()) == domain
    });
    let confirmed = parts.any(|part| {
        (part.starts_with("dmarc=pass") && ours(part, &["header.from"]))
            || (part.starts_with("dkim=pass") && ours(part, &["header.i", "header.d"]))
            || (part.starts_with("spf=pass") && ours(part, &["smtp.mailfrom"]))
    });
    if confirmed { domain } else { String::new() }
}

/// Points out the code in an email's cleaned HTML, so you can see that the right one was picked.
pub(crate) fn highlight(html: &str, written: &str) -> String {
    let mut at = 0;
    while let Some(start) = html[at..].find(written).map(|i| at + i) {
        let end = start + written.len();
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let before = &html[..start];
        let in_tag = before.rfind(['<', '>']).is_some_and(|i| before.as_bytes()[i] == b'<');
        let in_style = before.rfind("<style").is_some_and(|i| !before[i..].contains("</style"));
        if !in_tag && !in_style && !letter(before.chars().next_back()) && !letter(html[end..].chars().next()) {
            return format!("{before}<mark class=\"kite-code\">{written}</mark>{}", &html[end..]);
        }
        at = end;
    }
    html.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file in `tests/codes`: who it is from, its subject, what to find, an empty line, and the email.
    #[test]
    fn finds_what_the_sample_emails_say() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/codes");
        let mut wrong = vec![];
        let mut count = 0;
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let (head, body) = text.split_once("\n\n").unwrap();
            let field = |name: &str| head.lines().find_map(|l| l.strip_prefix(name)).unwrap_or_default().trim().to_string();
            let html = body.trim_start().starts_with('<');
            let mail = Mail { from_addr: field("From:"), subject: field("Subject:"), html: html.then(|| body.into()), text: if html { String::new() } else { body.into() }, ..Mail::default() };
            let found = find(&mail);
            let mut said = match &found {
                None => "nothing".into(),
                Some(Found { what: What::Code { value, .. }, .. }) => format!("code {value}"),
                Some(Found { what: What::Link { title, site, own, .. }, name, .. }) => format!("{name} \"{title}\" to {site}{}", if *own { "" } else { ", not the sender's" }),
            };
            if let Some(found) = found {
                said += &found.expires.map(|t| format!(", {} minutes", t / MINUTE)).unwrap_or_default();
                said += &if found.origin.is_empty() { String::new() } else { format!(", from {}", found.origin) };
            }
            count += 1;
            if said != field("Find:") {
                wrong.push(format!("{}: found {said}, not {}", path.file_name().unwrap().to_string_lossy(), field("Find:")));
            }
        }
        assert!(count >= 20 && wrong.is_empty(), "{count} emails\n{}", wrong.join("\n"));
    }

    #[test]
    fn domains_are_compared_by_who_registered_them() {
        for (host, owner) in [("accounts.github.com", "github.com"), ("GitHub.com", "github.com"), ("mail.bbc.co.uk", "bbc.co.uk"), ("notion.so.evil.com", "evil.com"), ("a.github.io", "a.github.io"),
            ("x.a.github.io", "a.github.io"), ("bank.com.lk", "bank.com.lk"), ("10.0.0.1", "10.0.0.1"), ("localhost", "localhost")] {
            assert_eq!(registrable(host), owner);
        }
    }

    #[test]
    fn only_gmails_own_check_of_the_sender_counts() {
        let good = "mx.google.com; dkim=pass header.i=@github.com header.s=x; spf=pass (google.com: domain of a@github.com) smtp.mailfrom=noreply@github.com; dmarc=pass (p=REJECT) header.from=github.com";
        assert_eq!(verified(good, "noreply@github.com"), "github.com");
        assert_eq!(verified("mx.google.com; dkim=pass header.i=@mail.github.com", "noreply@github.com"), "github.com");
        for (results, from) in [
            (good, "noreply@bank.test"),
            ("mx.evil.test; dkim=pass header.i=@github.com", "noreply@github.com"),
            ("mx.google.com; dkim=fail header.i=@github.com; dmarc=fail header.from=github.com", "noreply@github.com"),
            ("mx.google.com; dkim=pass header.i=@evil.test; spf=pass smtp.mailfrom=evil.test", "noreply@github.com"),
            ("", "noreply@github.com"),
        ] {
            assert_eq!(verified(results, from), "", "{results}");
        }
    }

    #[test]
    fn the_code_is_marked_in_the_text_only() {
        let html = "<style>.x{color:#482913}</style><a title=\"482913\">9482913</a><b>482913</b>";
        assert_eq!(highlight(html, "482913"), html.replace("<b>482913", "<b><mark class=\"kite-code\">482913</mark>"));
        assert_eq!(highlight("<p>nothing</p>", "482913"), "<p>nothing</p>");
    }

    #[test]
    fn the_inbox_reads_only_new_confirmed_mail() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("kite.sqlite3")).unwrap();
        let account = store.add_account("me@x.test").unwrap();
        let mail = |id: &str, date: i64, label: &str, verified: Option<&str>| Mail {
            gmail_id: id.into(), thread_id: id.into(), date, labels: vec![label.into()], verified: verified.map(String::from), subject: "Your code is 482913".into(), ..Mail::default()
        };
        store.save(account, &[mail("old", 1_000, "INBOX", Some("x.test")), mail("new", 9_000, "INBOX", Some("x.test")), mail("forged", 9_100, "INBOX", Some("")),
            mail("unknown", 9_200, "INBOX", None), mail("archived", 9_300, "Label_1", Some("x.test"))]).unwrap();
        let found = store.recent_mail(5_000).unwrap();
        assert_eq!(found.iter().map(|r| r.mail.gmail_id.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(find(&found[0].mail).unwrap().until, 9_000 + 10 * MINUTE);
        let thread = store.thread(found[0].thread).unwrap().unwrap();
        assert_eq!(thread.messages[0].mail.verified.as_deref(), Some("x.test"));
    }
}
