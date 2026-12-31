//! Keeps each account under Google's limits: for Gmail, 6,000 units a minute.

use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

const MINUTE: Duration = Duration::from_secs(60);

pub struct Quota {
    /// Units that can be spent at once.
    burst: f64,
    per_second: f64,
    level: Mutex<(f64, Instant)>,
    /// After Google refused something, background work stops this long: the limits are per minute.
    rest: Duration,
    resting: Mutex<Option<Instant>>,
}

impl Quota {
    /// A full burst plus a minute of refill comes to exactly 6,000.
    /// It starts half full, because Kite may have been running, and spending, until a moment ago.
    pub fn gmail() -> Self {
        Self { level: Mutex::new((500.0, Instant::now())), rest: MINUTE, ..Self::new(1000.0, 5000.0 / 60.0) }
    }

    /// Google Calendar allows 600 requests a minute. Every one counts the same.
    pub fn calendar() -> Self {
        Self { rest: MINUTE, ..Self::new(100.0, 500.0 / 60.0) }
    }

    pub fn new(burst: f64, per_second: f64) -> Self {
        Self { burst, per_second, level: Mutex::new((burst, Instant::now())), rest: Duration::ZERO, resting: Mutex::new(None) }
    }

    /// Waits until `units` are available. Background work leaves 40% for the user.
    pub async fn spend(&self, units: u32, background: bool) {
        if background {
            let until = *self.resting.lock().unwrap();
            if let Some(until) = until {
                tokio::time::sleep_until(until).await;
            }
        }
        let units = f64::from(units);
        let needed = (units + if background { self.burst * 0.4 } else { 0.0 }).min(self.burst);
        while let Some(wait) = self.try_spend(units, needed) {
            tokio::time::sleep(wait).await;
        }
    }

    /// Google said to slow down.
    pub fn refused(&self) {
        *self.resting.lock().unwrap() = Some(Instant::now() + self.rest);
        let mut state = self.level.lock().unwrap();
        state.0 = state.0.min(0.0);
    }

    fn try_spend(&self, units: f64, needed: f64) -> Option<Duration> {
        let mut state = self.level.lock().unwrap();
        let now = Instant::now();
        let level = (state.0 + (now - state.1).as_secs_f64() * self.per_second).min(self.burst);
        *state = (level, now);
        if level >= needed {
            state.0 -= units;
            return None;
        }
        Some(Duration::from_secs_f64((needed - level) / self.per_second + 0.001))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn never_exceeds_the_limit_in_any_minute() {
        let quota = Quota::gmail();
        tokio::time::advance(MINUTE).await;
        let start = Instant::now();
        let mut spent = 0;
        loop {
            quota.spend(60, false).await;
            if start.elapsed() > Duration::from_secs(60) {
                break;
            }
            spent += 60;
        }
        assert!((5800..=6000).contains(&spent), "{spent}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_stops_background_work_for_a_minute() {
        let quota = Quota::gmail();
        quota.refused();
        let start = Instant::now();
        quota.spend(60, false).await;
        assert!(start.elapsed() < Duration::from_secs(2), "you can go on");
        quota.spend(60, true).await;
        assert!(start.elapsed() >= MINUTE);
    }

    #[tokio::test(start_paused = true)]
    async fn background_work_leaves_room_for_the_user() {
        let quota = Quota::gmail();
        while quota.try_spend(60.0, 460.0).is_none() {}
        let start = Instant::now();
        quota.spend(60, false).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
}
