//! Works out the dates of events that repeat (RRULE, RFC 5545).
//!
//! Only days are counted here. The time of day stays what it is where the event was made, so clocks going
//! forward or back don't matter until a day becomes a moment.

use jiff::civil::{Date, Weekday};
use jiff::{Span, ToSpan};

/// More than this and the event is treated as going on forever.
const MOST_COUNTED: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    unit: Unit,
    every: i32,
    count: Option<usize>,
    /// The last day, or moment, as the rule has it.
    pub until: Option<String>,
    /// `2TU` is the second Tuesday, `-1FR` the last Friday, `MO` every Monday, with 0.
    days: Vec<(i8, Weekday)>,
    /// Negative ones count from the end.
    month_days: Vec<i8>,
    months: Vec<i8>,
    /// Which of the days found in each period to keep.
    picks: Vec<i32>,
    week_start: Weekday,
}

pub fn weekday(short: &str) -> Option<Weekday> {
    Some(match short {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

impl Rule {
    /// `None` for anything Kite would get wrong, such as an event every hour.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rule = Self { unit: Unit::Day, every: 1, count: None, until: None, days: vec![], month_days: vec![], months: vec![], picks: vec![], week_start: Weekday::Monday };
        let mut unit = None;
        for (name, value) in text.trim().split(';').filter(|f| !f.is_empty()).map(|f| f.split_once('=')).collect::<Option<Vec<_>>>()? {
            match name {
                "FREQ" => unit = Some(match value { "DAILY" => Unit::Day, "WEEKLY" => Unit::Week, "MONTHLY" => Unit::Month, "YEARLY" => Unit::Year, _ => return None }),
                "INTERVAL" => rule.every = value.parse().ok().filter(|n| (1..=1000).contains(n))?,
                "COUNT" => rule.count = Some(value.parse().ok().filter(|n| *n > 0)?),
                "UNTIL" => rule.until = Some(value.into()),
                "BYDAY" => rule.days = value.split(',').map(|day| {
                    let (nth, day) = day.split_at_checked(day.len().checked_sub(2)?)?;
                    Some((if nth.is_empty() { 0 } else { nth.trim_start_matches('+').parse().ok().filter(|n| *n != 0)? }, weekday(day)?))
                }).collect::<Option<_>>()?,
                "BYMONTHDAY" => rule.month_days = numbers(value, 31)?,
                "BYMONTH" => rule.months = numbers(value, 12)?,
                "BYSETPOS" => rule.picks = numbers(value, 366)?,
                "WKST" => rule.week_start = weekday(value)?,
                _ => return None,
            }
        }
        rule.unit = unit?;
        Some(rule)
    }

    pub fn has_count(&self) -> bool {
        self.count.is_some()
    }

    /// The days it falls on from `from` to `to`. The start always counts, whatever the rule says. Ignores `until`.
    pub fn dates(&self, start: Date, from: Date, to: Date) -> Vec<Date> {
        let mut dates = vec![];
        if start > to {
            return dates;
        }
        if start >= from {
            dates.push(start);
        }
        let mut seen = 1;
        // Counting has to begin at the beginning.
        let first = if self.count.is_some() { 0 } else { self.periods_before(start, from) };
        for i in first.. {
            let Some((begins, days)) = self.period(start, i) else { break };
            if begins > to || self.count.is_some_and(|most| seen >= most) {
                break;
            }
            for day in days.into_iter().filter(|d| *d > start) {
                if day > to || self.count.is_some_and(|most| seen >= most) {
                    return dates;
                }
                seen += 1;
                if day >= from {
                    dates.push(day);
                }
            }
        }
        dates
    }

    /// The last day of an event with a count. `None` if it is too far away to matter.
    pub fn last(&self, start: Date) -> Option<Date> {
        self.count.filter(|n| *n <= MOST_COUNTED)?;
        self.dates(start, start, Date::constant(2200, 1, 1)).pop()
    }

    /// How many periods can be skipped without missing any day from `from` on.
    fn periods_before(&self, start: Date, from: Date) -> i32 {
        if from <= start {
            return 0;
        }
        let months = (i32::from(from.year()) - i32::from(start.year())) * 12 + i32::from(from.month()) - i32::from(start.month());
        let days = || start.until(from).map_or(0, |span| span.get_days());
        let units = match self.unit {
            Unit::Day => days(),
            Unit::Week => days() / 7,
            Unit::Month => months,
            Unit::Year => months / 12,
        };
        (units / self.every - 1).max(0)
    }

    /// When period `i` begins, and the days in it.
    fn period(&self, start: Date, i: i32) -> Option<(Date, Vec<Date>)> {
        let ahead = i.checked_mul(self.every)?;
        let add = |date: Date, span: Span| date.checked_add(span).ok();
        let (begins, mut days) = match self.unit {
            Unit::Day => {
                let day = add(start, ahead.days())?;
                (day, vec![day])
            }
            Unit::Week => {
                let monday = start.checked_sub(i32::from(start.weekday().since(self.week_start)).days()).ok()?;
                let monday = add(monday, ahead.checked_mul(7)?.days())?;
                let on = |day: Weekday| add(monday, i32::from(day.since(self.week_start)).days());
                let days = if self.days.is_empty() { vec![on(start.weekday())?] } else { self.days.iter().map(|(_, d)| on(*d)).collect::<Option<_>>()? };
                (monday, days)
            }
            Unit::Month => {
                let month = add(start.first_of_month(), ahead.months())?;
                (month, self.in_month(month, start))
            }
            Unit::Year => {
                let year = Date::new(start.year().checked_add(i16::try_from(ahead).ok()?)?, 1, 1).ok()?;
                let month = |m: i8| Date::new(year.year(), m, 1).ok();
                let days = if !self.months.is_empty() {
                    self.months.iter().filter_map(|m| month(*m)).flat_map(|m| self.in_month(m, start)).collect()
                } else if !self.month_days.is_empty() {
                    (1..=12).filter_map(month).flat_map(|m| self.in_month(m, start)).collect()
                } else if !self.days.is_empty() {
                    nth_days(&self.days, year, year.last_of_year())
                } else {
                    self.in_month(month(start.month())?, start)
                };
                (year, days)
            }
        };
        if !self.months.is_empty() {
            days.retain(|d| self.months.contains(&d.month()));
        }
        if self.unit == Unit::Day {
            days.retain(|d| (self.month_days.is_empty() || self.is_month_day(*d)) && (self.days.is_empty() || self.days.iter().any(|(_, w)| *w == d.weekday())));
        }
        days.sort();
        days.dedup();
        if !self.picks.is_empty() {
            let place = |n: i32| usize::try_from(if n > 0 { n - 1 } else { days.len() as i32 + n }).ok();
            let mut kept: Vec<Date> = self.picks.iter().filter_map(|n| days.get(place(*n)?).copied()).collect();
            kept.sort();
            kept.dedup();
            days = kept;
        }
        Some((begins, days))
    }

    fn is_month_day(&self, date: Date) -> bool {
        self.month_days.iter().any(|n| *n == date.day() || date.days_in_month() + 1 + n == date.day())
    }

    /// Months without the 31st, or years without 29 February, are left out.
    fn in_month(&self, first: Date, start: Date) -> Vec<Date> {
        let days = || (1..=first.days_in_month()).filter_map(|d| Date::new(first.year(), first.month(), d).ok());
        if !self.month_days.is_empty() {
            return days().filter(|d| self.is_month_day(*d) && (self.days.is_empty() || self.days.iter().any(|(_, w)| *w == d.weekday()))).collect();
        }
        if !self.days.is_empty() {
            return nth_days(&self.days, first, first.last_of_month());
        }
        days().filter(|d| d.day() == start.day()).collect()
    }
}

/// Such as every Monday, or the last Friday, between two days.
fn nth_days(wanted: &[(i8, Weekday)], first: Date, last: Date) -> Vec<Date> {
    let mut found = vec![];
    for (nth, day) in wanted {
        let begins = first.checked_add(i32::from(day.since(first.weekday())).days());
        let all: Vec<Date> = begins.map(|d| d.series(1.week()).take_while(|d| *d <= last).collect()).unwrap_or_default();
        match nth {
            0 => found.extend(all),
            n if *n > 0 => found.extend(all.get(*n as usize - 1)),
            n => found.extend(all.len().checked_sub(n.unsigned_abs() as usize).map(|at| all[at])),
        }
    }
    found
}

fn numbers<T: std::str::FromStr + Into<i32> + Copy>(value: &str, most: i32) -> Option<Vec<T>> {
    value.split(',').map(|n| n.trim_start_matches('+').parse::<T>().ok().filter(|n| (1..=most).contains(&(*n).into().abs()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Date {
        text.parse().unwrap()
    }

    /// The days between two others, such as `01-31 03-31`, all in the year the range starts in unless another is said.
    fn check(rule: &str, start: &str, from: &str, to: &str, expected: &str) {
        let got: Vec<String> = Rule::parse(rule).unwrap().dates(day(start), day(from), day(to)).iter().map(|d| {
            let text = d.to_string();
            text.strip_prefix(&from[..5]).map(str::to_string).unwrap_or(text)
        }).collect();
        assert_eq!(got.join(" "), expected, "{rule} from {start}");
    }

    #[test]
    fn known_dates() {
        let year = ("2026-01-01", "2026-12-31");
        check("FREQ=DAILY;INTERVAL=3", "2025-12-30", "2026-01-01", "2026-01-10", "01-02 01-05 01-08");
        check("FREQ=DAILY;COUNT=3", "2026-02-27", year.0, year.1, "02-27 02-28 03-01");
        check("FREQ=DAILY;COUNT=5", "2026-01-01", "2026-01-04", year.1, "01-04 01-05");
        check("FREQ=DAILY;BYDAY=SA,SU;BYMONTH=1", "2026-01-03", "2026-01-10", "2027-01-02", "01-10 01-11 01-17 01-18 01-24 01-25 01-31 2027-01-02");
        check("FREQ=WEEKLY", "2025-01-01", "2026-03-01", "2026-03-20", "03-04 03-11 03-18");
        check("FREQ=WEEKLY;BYDAY=MO,WE,FR", "2026-01-07", "2026-01-01", "2026-01-16", "01-07 01-09 01-12 01-14 01-16");
        // The same days, but a different start of the week moves the weeks that are skipped. Both are from the standard.
        check("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO", "1997-08-05", "1997-01-01", "1997-12-31", "08-05 08-10 08-19 08-24");
        check("FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU", "1997-08-05", "1997-01-01", "1997-12-31", "08-05 08-17 08-19 08-31");
        check("FREQ=MONTHLY", "2025-10-31", year.0, year.1, "01-31 03-31 05-31 07-31 08-31 10-31 12-31");
        check("FREQ=MONTHLY;BYMONTHDAY=-1", "2026-01-31", year.0, "2026-04-30", "01-31 02-28 03-31 04-30");
        check("FREQ=MONTHLY;BYDAY=2TU", "2026-01-13", year.0, "2026-04-30", "01-13 02-10 03-10 04-14");
        check("FREQ=MONTHLY;BYDAY=-1FR", "2026-01-30", year.0, "2026-04-30", "01-30 02-27 03-27 04-24");
        check("FREQ=MONTHLY;BYDAY=5MO", "2026-03-30", year.0, year.1, "03-30 06-29 08-31 11-30");
        check("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "2026-01-30", year.0, "2026-05-31", "01-30 02-27 03-31 04-30 05-29");
        check("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13", "2026-02-13", year.0, year.1, "02-13 03-13 11-13");
        check("FREQ=YEARLY", "2024-02-29", "2025-01-01", "2032-12-31", "2028-02-29 2032-02-29");
        check("FREQ=YEARLY;INTERVAL=2", "2020-06-01", "2025-01-01", "2028-12-31", "2026-06-01 2028-06-01");
        check("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH", "2025-11-27", year.0, "2027-12-31", "11-26 2027-11-25");
        check("FREQ=YEARLY;BYDAY=20MO", "2026-05-18", year.0, "2027-12-31", "05-18 2027-05-17");
        check("FREQ=YEARLY;BYMONTHDAY=1;BYMONTH=1,7", "2026-01-01", year.0, year.1, "01-01 07-01");
    }

    #[test]
    fn jumping_ahead_gives_the_same_days() {
        for rule in ["FREQ=DAILY;INTERVAL=7", "FREQ=WEEKLY;INTERVAL=3;BYDAY=SU,TH", "FREQ=MONTHLY;INTERVAL=5;BYDAY=-1SU", "FREQ=YEARLY;INTERVAL=3;BYMONTH=2,12", "FREQ=MONTHLY;BYMONTHDAY=31,-31"] {
            let (rule, start, end) = (Rule::parse(rule).unwrap(), day("2019-12-29"), day("2031-03-01"));
            let all = rule.dates(start, start, end);
            for from in start.series(17.days()).take_while(|d| *d < end) {
                assert_eq!(rule.dates(start, from, end), all.iter().copied().filter(|d| *d >= from).collect::<Vec<_>>(), "{rule:?} from {from}");
            }
        }
    }

    #[test]
    fn it_never_guesses_and_always_ends() {
        for odd in ["", "FREQ=HOURLY", "FREQ=DAILY;BYHOUR=9,17", "FREQ=YEARLY;BYWEEKNO=20", "FREQ=DAILY;INTERVAL=0", "FREQ=WEEKLY;BYDAY=XX", "FREQ=MONTHLY;BYMONTHDAY=0", "FREQ=DAILY;COUNT=0", "nonsense", "FREQ=WEEKLY;BYDAY=é"] {
            assert_eq!(Rule::parse(odd), None, "{odd}");
        }
        check("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", "2026-01-01", "2026-01-01", "2900-01-01", "01-01");
        assert_eq!(Rule::parse("FREQ=WEEKLY;COUNT=10").unwrap().last(day("2026-01-01")), Some(day("2026-03-05")));
        assert_eq!(Rule::parse("FREQ=WEEKLY").unwrap().last(day("2026-01-01")), None);
    }
}
