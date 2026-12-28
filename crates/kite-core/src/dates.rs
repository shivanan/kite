//! Dates in words, in local time.

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn local(ms: i64) -> libc::tm {
    let seconds: libc::time_t = ms.div_euclid(1000);
    // SAFETY: both pointers are valid for the call, and an all-zero `tm` is a valid value.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut t);
        t
    }
}

/// `2026-12-28 14:05`
pub(crate) fn when(ms: i64) -> String {
    let t = local(ms);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min)
}

/// `Today`, `Dec 22`, or `Nov 3, 2025` in another year.
pub fn day(ms: i64, now: i64) -> String {
    let (t, n) = (local(ms), local(now));
    if (t.tm_year, t.tm_yday) == (n.tm_year, n.tm_yday) {
        return "Today".into();
    }
    let day = format!("{} {}", MONTHS[t.tm_mon as usize], t.tm_mday);
    if t.tm_year == n.tm_year { day } else { format!("{day}, {}", t.tm_year + 1900) }
}

/// `Wed, Mar 4`: the same with its weekday, except for today.
pub fn weekday(ms: i64, now: i64) -> String {
    match day(ms, now) {
        today if today == "Today" => today,
        day => format!("{}, {day}", DAYS[local(ms).tm_wday as usize]),
    }
}

/// `9:56 AM`
pub fn time(ms: i64) -> String {
    let t = local(ms);
    format!("{}:{:02} {}", (t.tm_hour + 11) % 12 + 1, t.tm_min, if t.tm_hour < 12 { "AM" } else { "PM" })
}

/// `Dec 22, 11:20 AM`
pub fn day_and_time(ms: i64, now: i64) -> String {
    format!("{}, {}", day(ms, now), time(ms))
}

/// `Tue, Dec 22, 2026, 11:20 AM`
pub fn full(ms: i64) -> String {
    let t = local(ms);
    format!("{}, {} {}, {}, {}", DAYS[t.tm_wday as usize], MONTHS[t.tm_mon as usize], t.tm_mday, t.tm_year + 1900, time(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> i64 {
        // SAFETY: `mktime` only reads and tidies the value it is given.
        unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            (t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_isdst) = (year - 1900, month - 1, day, hour, minute, -1);
            libc::mktime(&mut t) * 1000
        }
    }

    #[test]
    fn dates_are_short_when_they_are_close() {
        let now = at(2026, 12, 28, 16, 0);
        assert_eq!(day_and_time(at(2026, 12, 28, 0, 5), now), "Today, 12:05 AM");
        assert_eq!(day_and_time(at(2026, 12, 22, 12, 20), now), "Dec 22, 12:20 PM");
        assert_eq!(day(at(2025, 11, 3, 9, 0), now), "Nov 3, 2025");
        assert_eq!(weekday(at(2026, 3, 4, 9, 0), now), "Wed, Mar 4");
        assert_eq!(full(at(2026, 12, 22, 23, 9)), "Tue, Dec 22, 2026, 11:09 PM");
    }
}
