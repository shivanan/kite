//! Reads calendar files (iCalendar, RFC 5545), enough to show what an invitation says.

use crate::agenda::wall;
use crate::links::{meeting_in, Link};
use crate::mail::{html_to_text, split_address};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};

/// Bigger files are whole calendars rather than invitations.
pub const MAX_SIZE: i64 = 2_000_000;

/// What the card for an invitation shows. The times are in your own time zone.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub title: String,
    /// For the little calendar page, such as "Dec" and 30.
    pub month: String,
    pub date: i8,
    /// `Wed, Dec 30`, or both days of a longer event.
    pub day: String,
    /// `10:00 – 10:30 AM`, or `All day`.
    pub time: String,
    /// When it is for whoever made it, if their clock differs: `9:00 PM in New York`.
    pub there: String,
    /// `Every week on Mon, Wed`
    pub repeats: String,
    pub place: String,
    pub notes: String,
    pub organizer: String,
    pub guests: Vec<Guest>,
    /// The address of its video meeting.
    pub join: Option<String>,
    /// `Zoom meeting`
    pub service: String,
    /// `Cancelled`, `Updated` or `Reply`.
    pub state: &'static str,
    /// It is over.
    pub past: bool,
    /// `2026-12-29T10:00` on your own clock, or `2026-12-29` for whole days. The end is just after it.
    pub start: String,
    pub end: String,
    /// How many other events the file has.
    pub more: usize,
    pub about: About,
}

/// Which event a calendar file is about.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct About {
    /// Its name in every calendar program.
    pub uid: String,
    /// The date, if it is only about one of them.
    pub date: Option<String>,
    /// When it starts, if Kite is sure.
    pub start: Option<String>,
}

/// Starts the note about a time Kite can't place.
pub(crate) const UNKNOWN_ZONE: &str = "In the time zone";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Guest {
    pub name: String,
    /// `yes`, `no`, `maybe`, or empty.
    pub answer: &'static str,
}

pub(crate) struct Line {
    pub(crate) name: String,
    params: Vec<(String, String)>,
    pub(crate) value: String,
}

/// Something between BEGIN and END.
#[derive(Default)]
struct Part {
    name: String,
    lines: Vec<Line>,
    parts: Vec<Part>,
}

impl Part {
    fn line(&self, name: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.name == name)
    }

    fn raw(&self, name: &str) -> &str {
        self.line(name).map_or("", |l| l.value.trim())
    }

    fn text(&self, name: &str, most: usize) -> String {
        unescape(self.raw(name)).trim().chars().take(most).collect()
    }
}

impl Line {
    pub(crate) fn param(&self, name: &str) -> &str {
        self.params.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v)
    }
}

/// When something starts or ends.
#[derive(Clone, Debug)]
pub(crate) enum Moment {
    Day(Date),
    /// With the name of the time zone the file gives it in, if Kite must say so.
    At(ZonedDateTime, String),
}

/// `None` if there is no event in it.
pub fn read(file: &[u8], now: i64) -> Option<Event> {
    read_in(file, now, &TimeZone::system())
}

fn read_in(file: &[u8], now: i64, here: &TimeZone) -> Option<Event> {
    let calendar = parse(&String::from_utf8_lossy(file));
    let events: Vec<&Part> = calendar.parts.iter().filter(|p| p.name == "VEVENT").collect();
    // The others with its ID are changes to single dates of an event that repeats.
    let event = *events.iter().find(|e| e.line("RECURRENCE-ID").is_none()).or(events.first())?;
    let others: std::collections::HashSet<&str> = events.iter().map(|e| e.raw("UID")).filter(|id| *id != event.raw("UID")).collect();

    let start = moment(event.line("DTSTART")?, &calendar, here)?;
    let end = event.line("DTEND").and_then(|l| moment(l, &calendar, here)).or_else(|| lasting(&start, event.raw("DURATION")));
    let first = match &start {
        Moment::Day(day) => *day,
        Moment::At(at, _) => at.date(),
    };
    let today = Timestamp::from_millisecond(now).ok()?.to_zoned_datetime(here.clone());
    let (day, time, there, over) = when(&start, end.as_ref(), &today, here);
    let repeats = repeats(event.raw("RRULE"));

    // Google and Microsoft say where the meeting is in lines of their own. Zoom writes it in the place or the notes.
    let texts = ["X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "LOCATION", "URL", "DESCRIPTION"];
    let link: Option<Link> = texts.iter().find_map(|name| meeting_in(&unescape(event.raw(name))));
    let place = event.text("LOCATION", 200);
    let place = if place.starts_with("https://") || meeting_in(&place).is_some() { String::new() } else { place.replace('\n', ", ") };
    let guests: Vec<Guest> = event.lines.iter().filter(|l| l.name == "ATTENDEE" && !matches!(l.param("CUTYPE"), "ROOM" | "RESOURCE")).map(guest).collect();

    let state = if calendar.raw("METHOD").eq_ignore_ascii_case("CANCEL") || event.raw("STATUS").eq_ignore_ascii_case("CANCELLED") {
        "Cancelled"
    } else if calendar.raw("METHOD").eq_ignore_ascii_case("REPLY") {
        "Reply"
    } else if event.raw("SEQUENCE").parse::<i64>().is_ok_and(|n| n > 0) {
        "Updated"
    } else {
        ""
    };
    let title = event.text("SUMMARY", 200);
    Some(Event {
        title: if title.is_empty() { "Event without a title".into() } else { title },
        month: first.strftime("%b").to_string(),
        date: first.day(),
        day, time, there, place,
        notes: notes(&unescape(event.raw("DESCRIPTION"))),
        organizer: event.line("ORGANIZER").map(|l| guest(l).name).unwrap_or_default(),
        guests: guests.into_iter().take(200).collect(),
        service: link.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        join: link.map(|l| l.url),
        state,
        past: over && repeats.is_empty(),
        end: end.as_ref().map_or_else(|| wall(&start), wall),
        start: wall(&start),
        repeats,
        more: others.len(),
        about: About::new(event.raw("UID"), event.line("RECURRENCE-ID").and_then(|l| moment(l, &calendar, here)), &start),
    })
}

fn parse(text: &str) -> Part {
    // Long lines go on in the next one, after a space.
    let text = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut open = vec![Part::default()];
    for line in text.lines().filter_map(split) {
        if line.name == "BEGIN" {
            open.push(Part { name: line.value.trim().to_uppercase(), ..Part::default() });
        } else if line.name == "END" {
            if open.len() > 1 {
                close(&mut open);
            }
        } else if let Some(part) = open.last_mut() {
            part.lines.push(line);
        }
    }
    // A file that was cut short still counts.
    while open.len() > 1 {
        close(&mut open);
    }
    let mut outer = open.pop().unwrap_or_default();
    match outer.parts.iter().position(|p| p.name == "VCALENDAR") {
        Some(i) => outer.parts.swap_remove(i),
        None => outer,
    }
}

fn close(open: &mut Vec<Part>) {
    if let (Some(part), Some(parent)) = (open.pop(), open.last_mut()) {
        parent.parts.push(part);
    }
}

/// `NAME;PARAM="a:b";OTHER=c:value`
pub(crate) fn split(line: &str) -> Option<Line> {
    let mut quoted = false;
    let mut pieces = vec![];
    let mut from = 0;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' | ':' if !quoted => {
                pieces.push(&line[from..i]);
                from = i + 1;
                if c == ':' {
                    let params = pieces[1..].iter().filter_map(|p| p.split_once('='));
                    let params = params.map(|(k, v)| (k.to_uppercase(), v.trim_matches('"').to_string())).collect();
                    return Some(Line { name: pieces[0].trim().to_uppercase(), params, value: line[from..].into() });
                }
            }
            _ => {}
        }
    }
    None
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

fn moment(line: &Line, calendar: &Part, here: &TimeZone) -> Option<Moment> {
    let value = line.value.trim();
    if let Some(at) = value.strip_suffix('Z') {
        return Some(Moment::At(civil(at)?.to_zoned_datetime(TimeZone::UTC).ok()?.with_time_zone(here.clone()), String::new()));
    }
    let Some(at) = civil(value) else { return day(value).map(Moment::Day) };
    let name = line.param("TZID");
    if name.is_empty() {
        // The same time everywhere.
        return Some(Moment::At(at.to_zoned_datetime(here.clone()).ok()?, String::new()));
    }
    // Some programs write a path before the usual name.
    let short = name.rsplitn(3, '/').take(2).collect::<Vec<_>>();
    let known = TimeZone::get(name).or_else(|_| TimeZone::get(&short.iter().rev().copied().collect::<Vec<_>>().join("/"))).ok();
    let city = short[0].replace('_', " ");
    Some(match known.or_else(|| zone(calendar, name, at)) {
        Some(zone) => {
            let there = at.to_zoned_datetime(zone).ok()?;
            let own = there.with_time_zone(here.clone());
            let note = if own.datetime() == at { String::new() } else { format!("{} in {city}", clock(at.time())) };
            Moment::At(own, note)
        }
        // Kite can't tell when that is here, so it says so.
        None => Moment::At(at.to_zoned_datetime(here.clone()).ok()?, format!("{UNKNOWN_ZONE} “{city}”")),
    })
}

/// `20261230T100000`
pub(crate) fn civil(value: &str) -> Option<DateTime> {
    let (date, time) = value.split_once('T')?;
    let part = |range| time.get(range).and_then(|n: &str| n.parse::<i8>().ok());
    // A leap second would be the 60th.
    Some(DateTime::from_parts(day(date)?, Time::new(part(0..2)?, part(2..4)?, part(4..6).unwrap_or(0).min(59), 0).ok()?))
}

pub(crate) fn day(value: &str) -> Option<Date> {
    Date::new(value.get(..4)?.parse().ok()?, value.get(4..6)?.parse().ok()?, value.get(6..8)?.parse().ok()?).ok()
}

/// A time zone the file describes itself, as Outlook does with names such as "Singapore Standard Time".
/// The rules are turned into the short form Unix uses.
fn zone(calendar: &Part, name: &str, at: DateTime) -> Option<TimeZone> {
    let own = calendar.parts.iter().find(|p| p.name == "VTIMEZONE" && p.raw("TZID") == name)?;
    // The latest rule of each kind that had begun by then.
    let rule = |kind: &str| {
        let begun = own.parts.iter().filter(|p| p.name == kind).filter_map(|p| Some((civil(p.raw("DTSTART"))?, p)));
        begun.filter(|(from, p)| *from <= at && until(p.raw("RRULE")).is_none_or(|end| end >= at.date())).max_by_key(|(from, _)| *from)
    };
    let (standard, summer) = (rule("STANDARD"), rule("DAYLIGHT"));
    let (_, usual) = standard.or(summer)?;
    let fixed = format!("STD{}", offset(usual.raw("TZOFFSETTO"))?);
    let change = |(from, part): (DateTime, &Part)| {
        let (month, day) = (field(part.raw("RRULE"), "BYMONTH")?.parse::<i8>().ok()?, field(part.raw("RRULE"), "BYDAY")?);
        let (week, day) = day.split_at(day.len().checked_sub(2)?);
        let week = match week.parse::<i8>().ok()? {
            -1 => 5,
            week @ 1..=4 => week,
            _ => return None,
        };
        let day = DAYS.iter().position(|(short, _)| *short == day)?;
        Some(format!("M{month}.{week}.{day}/{}", from.time().strftime("%H:%M:%S")))
    };
    let rules = match (standard, summer) {
        (Some(back), Some(on)) if !on.1.raw("RRULE").is_empty() =>
            format!("{fixed}DST{},{},{}", offset(on.1.raw("TZOFFSETTO"))?, change(on)?, change(back)?),
        _ => fixed,
    };
    TimeZone::posix(&rules).ok()
}

/// `+0530` as Unix writes it, which counts the other way.
fn offset(value: &str) -> Option<String> {
    let (sign, digits) = value.split_at_checked(1)?;
    let sign = match sign {
        "+" => "-",
        "-" => "+",
        _ => return None,
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!("{sign}{}:{}", digits.get(..2)?, digits.get(2..4)?))
}

fn field<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').filter_map(|f| f.split_once('=')).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
}

fn until(rule: &str) -> Option<Date> {
    day(field(rule, "UNTIL")?)
}

/// The end of an event that says how long it takes.
fn lasting(start: &Moment, duration: &str) -> Option<Moment> {
    let span: Span = duration.parse().ok()?;
    Some(match start {
        Moment::Day(day) => Moment::Day(day.checked_add(span).ok()?),
        Moment::At(at, note) => Moment::At(at.checked_add(span).ok()?, note.clone()),
    })
}

/// The day, the time, the time elsewhere, and whether it is over.
pub(crate) fn when(start: &Moment, end: Option<&Moment>, today: &ZonedDateTime, here: &TimeZone) -> (String, String, String, bool) {
    let named = |day: Date| {
        let short = day.strftime("%a, %b %-d").to_string();
        if day == today.date() { "Today".into() } else if day.year() == today.year() { short } else { format!("{short}, {}", day.year()) }
    };
    match (start, end) {
        (Moment::Day(first), end) => {
            // The end is the first day after it.
            let last = match end {
                Some(Moment::Day(end)) => end.yesterday().unwrap_or(*first).max(*first),
                _ => *first,
            };
            let day = if last > *first { format!("{} – {}", named(*first), named(last)) } else { named(*first) };
            (day, "All day".into(), String::new(), last < today.date())
        }
        (Moment::At(from, note), end) => {
            let to = match end {
                Some(Moment::At(to, _)) if to > from => Some(to.with_time_zone(here.clone())),
                _ => None,
            };
            let (day, time) = match &to {
                None => (named(from.date()), clock(from.time())),
                Some(to) if to.date() == from.date() => {
                    let (a, b) = (clock(from.time()), clock(to.time()));
                    // "10:00 – 10:30 AM"
                    let a = if a[a.len() - 2..] == b[b.len() - 2..] { a[..a.len() - 3].into() } else { a };
                    (named(from.date()), format!("{a} – {b}"))
                }
                Some(to) => (format!("{} – {}", named(from.date()), named(to.date())), format!("{} – {}", clock(from.time()), clock(to.time()))),
            };
            (day, time, note.clone(), to.as_ref().unwrap_or(from) < today)
        }
    }
}

fn clock(time: Time) -> String {
    time.strftime("%-I:%M %p").to_string()
}

const DAYS: [(&str, &str); 7] = [("SU", "Sun"), ("MO", "Mon"), ("TU", "Tue"), ("WE", "Wed"), ("TH", "Thu"), ("FR", "Fri"), ("SA", "Sat")];

/// `Every 2 weeks on Mon, Wed until Mar 4, 2027`
pub(crate) fn repeats(rule: &str) -> String {
    let unit = match field(rule, "FREQ").unwrap_or_default() {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        _ => return String::new(),
    };
    let days: Vec<&str> = field(rule, "BYDAY").unwrap_or_default().split(',').filter_map(|d| Some(DAYS.iter().find(|(short, _)| *short == d)?.1)).collect();
    let weekdays = unit == "week" && days == ["Mon", "Tue", "Wed", "Thu", "Fri"];
    let mut words = match field(rule, "INTERVAL").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 1) {
        Some(n) => format!("Every {n} {unit}s"),
        None if weekdays => "Every weekday".into(),
        None => format!("Every {unit}"),
    };
    if !days.is_empty() && unit != "day" && words != "Every weekday" {
        words += &format!(" on {}", days.join(", "));
    }
    if let Some(end) = until(rule) {
        words += &format!(" until {}", end.strftime("%b %-d, %Y"));
    } else if let Some(times) = field(rule, "COUNT").and_then(|n| n.parse::<u32>().ok()) {
        words += &format!(", {times} times");
    }
    words
}

fn guest(line: &Line) -> Guest {
    let value = line.value.trim();
    let address = if value.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:")) { &value[7..] } else { value };
    let name = line.param("CN").trim();
    let name = if name.is_empty() { split_address(address).1 } else { name.into() };
    let answer = match line.param("PARTSTAT").to_uppercase().as_str() {
        "ACCEPTED" => "yes",
        "DECLINED" => "no",
        "TENTATIVE" => "maybe",
        _ => "",
    };
    Guest { name: name.chars().take(100).collect(), answer }
}

/// Everything that was written, as plain text.
pub(crate) fn all_notes(text: &str) -> String {
    if text.contains("</") || text.contains("<br") { html_to_text(text) } else { text.into() }
}

/// What the organiser wrote, without the joining instructions that Google, Zoom and Teams add.
pub(crate) fn notes(text: &str) -> String {
    let plain = all_notes(text);
    let added = ["-::~:~::~", "______", "──────", "Join Zoom Meeting", "Join with Google Meet", "Microsoft Teams meeting", "is inviting you to a scheduled Zoom meeting"];
    let end = added.iter().filter_map(|mark| plain.find(mark)).min().unwrap_or(plain.len());
    // The line that names whoever is inviting you goes too.
    let end = if plain[end..].starts_with("is inviting") { plain[..end].rfind('\n').unwrap_or(0) } else { end };
    let lines: Vec<&str> = plain[..end].lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.join("\n").chars().take(600).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dec 29, 2026, noon in Singapore.
    const NOW: i64 = 1_798_516_800_000;

    fn event(lines: &str) -> Event {
        let file = format!("BEGIN:VCALENDAR\nMETHOD:REQUEST\nBEGIN:VEVENT\nUID:1\nSUMMARY:Review\n{lines}\nEND:VEVENT\nEND:VCALENDAR\n").replace('\n', "\r\n");
        read_in(file.as_bytes(), NOW, &TimeZone::get("Asia/Singapore").unwrap()).unwrap()
    }

    fn times(lines: &str) -> (String, String, String) {
        let e = event(lines);
        (e.day, e.time, e.there)
    }

    fn is(day: &str, time: &str, there: &str) -> (String, String, String) {
        (day.into(), time.into(), there.into())
    }

    #[test]
    fn an_invitation_says_everything_the_card_needs() {
        let e = event("DTSTART:20261230T020000Z\nDTEND:20261230T023000Z\nSEQUENCE:2\nORGANIZER;CN=\"Silva, Ana\":mailto:ana@team.example\n\
            ATTENDEE;CN=Ben;PARTSTAT=ACCEPTED:mailto:ben@team.example\nATTENDEE;PARTSTAT=NEEDS-ACTION:MAILTO:Chloe@team.example\nATTENDEE;CUTYPE=ROOM;CN=Room 1:mailto:r@team.example\n\
            LOCATION:Room 1\\, Level 2\nDESCRIPTION:Bring the num\n bers\\nand the plan\\n\\n-::~:~::~:~\\nJoin with Google Meet: https://meet.google.com/abc-defg-hij\n\
            BEGIN:VALARM\nDESCRIPTION:not this\nTRIGGER:-PT10M\nEND:VALARM");
        assert_eq!((e.title.as_str(), e.month.as_str(), e.date), ("Review", "Dec", 30));
        assert_eq!((e.day.as_str(), e.time.as_str(), e.state), ("Wed, Dec 30", "10:00 – 10:30 AM", "Updated"));
        assert_eq!((e.organizer.as_str(), e.place.as_str(), e.notes.as_str()), ("Silva, Ana", "Room 1, Level 2", "Bring the numbers\nand the plan"));
        assert_eq!(e.guests, [Guest { name: "Ben".into(), answer: "yes" }, Guest { name: "chloe@team.example".into(), answer: "" }]);
        assert_eq!((e.join.as_deref(), e.service.as_str()), (Some("https://meet.google.com/abc-defg-hij"), "Google Meet"));
        assert!(!e.past);
    }

    #[test]
    fn times_are_yours_and_say_when_theirs_differ() {
        assert_eq!(times("DTSTART;TZID=America/New_York:20261230T210000\nDURATION:PT1H"), is("Thu, Dec 31", "10:00 – 11:00 AM", "9:00 PM in New York"));
        assert_eq!(times("DTSTART;TZID=\"/x.org/2007/Europe/Berlin\":20260701T140000"), is("Wed, Jul 1", "8:00 PM", "2:00 PM in Berlin"));
        assert_eq!(times("DTSTART;TZID=Asia/Kuala_Lumpur:20261230T090000\nDTEND;TZID=Asia/Kuala_Lumpur:20261230T130000"), is("Wed, Dec 30", "9:00 AM – 1:00 PM", ""));
        assert_eq!(times("DTSTART:20261229T170000\nDTEND:20261230T090000"), is("Today – Wed, Dec 30", "5:00 PM – 9:00 AM", ""));
        assert_eq!(times("DTSTART;TZID=Moon:20261230T090000"), is("Wed, Dec 30", "9:00 AM", "In the time zone “Moon”"));
    }

    #[test]
    fn whole_days_end_the_day_before() {
        assert_eq!(times("DTSTART;VALUE=DATE:20270101\nDTEND;VALUE=DATE:20270102"), is("Fri, Jan 1, 2027", "All day", ""));
        assert_eq!(times("DTSTART;VALUE=DATE:20261228\nDTEND;VALUE=DATE:20261231"), is("Mon, Dec 28 – Wed, Dec 30", "All day", ""));
        assert!(event("DTSTART;VALUE=DATE:20261228").past && !event("DTSTART;VALUE=DATE:20261229").past);
        assert!(!event("DTSTART;VALUE=DATE:20260101\nRRULE:FREQ=YEARLY").past, "it comes back");
    }

    #[test]
    fn outlook_describes_its_own_time_zones() {
        let zone = "BEGIN:VTIMEZONE\nTZID:Office Time\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0700\nTZOFFSETTO:-0800\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11\nEND:STANDARD\n\
            BEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:-0800\nTZOFFSETTO:-0700\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n\
            BEGIN:VTIMEZONE\nTZID:India\nBEGIN:STANDARD\nDTSTART:16010101T000000\nTZOFFSETFROM:+0530\nTZOFFSETTO:+0530\nEND:STANDARD\nEND:VTIMEZONE\n";
        let at = |zone_name: &str, time: &str| {
            let file = format!("BEGIN:VCALENDAR\n{zone}BEGIN:VEVENT\nDTSTART;TZID={zone_name}:{time}\nEND:VEVENT\nEND:VCALENDAR");
            let e = read_in(file.as_bytes(), NOW, &TimeZone::UTC).unwrap();
            format!("{} {}", e.day, e.time)
        };
        assert_eq!(at("Office Time", "20260115T090000"), "Thu, Jan 15 5:00 PM", "winter");
        assert_eq!(at("Office Time", "20260715T090000"), "Wed, Jul 15 4:00 PM", "summer");
        assert_eq!(at("Office Time", "20260309T090000"), "Mon, Mar 9 4:00 PM", "the day after the change");
        assert_eq!(at("India", "20260115T090000"), "Thu, Jan 15 3:30 AM");
    }

    #[test]
    fn repeats_are_in_words() {
        for (rule, words) in [
            ("FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;UNTIL=20270304T000000Z", "Every 2 weeks on Mon, Wed until Mar 4, 2027"),
            ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "Every weekday"),
            ("FREQ=DAILY;COUNT=5", "Every day, 5 times"),
            ("FREQ=MONTHLY;BYDAY=2TU", "Every month"),
            ("", ""),
        ] {
            assert_eq!(repeats(rule), words);
        }
    }

    #[test]
    fn other_kinds_of_files() {
        let here = TimeZone::UTC;
        let of = |file: &str| read_in(file.as_bytes(), NOW, &here);
        for broken in ["", "hello", "BEGIN:VCALENDAR\nEND:VCALENDAR", "END:X\nEND:Y", "BEGIN:VEVENT\nDTSTART:2026é", "BEGIN:VEVENT\nDTSTART:20261399T990000", ":\n;:\n=:"] {
            assert_eq!(of(broken), None, "{broken}");
        }
        let cut = of("BEGIN:VCALENDAR\nMETHOD:CANCEL\nBEGIN:VEVENT\nDTSTART:20261230T100000Z\nDESCRIPTION:é\\").unwrap();
        assert_eq!((cut.title.as_str(), cut.state), ("Event without a title", "Cancelled"));
        let many = of("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20260101\nDTSTART:20260102\nEND:VEVENT\nBEGIN:VEVENT\nUID:1\nSUMMARY:Real\nDTSTART:20260101\nEND:VEVENT\nBEGIN:VEVENT\nUID:2\nDTSTART:20260101\nEND:VEVENT").unwrap();
        assert_eq!((many.title.as_str(), many.more), ("Real", 1));
    }
}
