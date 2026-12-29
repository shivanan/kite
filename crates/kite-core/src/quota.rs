//! Keeps each account under Google's limits: for Gmail, 6,000 units a minute.

use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

pub struct Quota {
    /// Units that can be spent at once.
    burst: f64,
    per_second: f64,
    level: Mutex<(f64, Instant)>,
}

impl Quota {
    /// A full burst plus a minute of refill comes to exactly 6,000.
    pub fn gmail() -> Self {
        Self::new(1000.0, 5000.0 / 60.0)
    }

    /// Google Calendar allows 600 requests a minute. Every one counts the same.
    pub fn calendar() -> Self {
        Self::new(100.0, 500.0 / 60.0)
    }

    pub fn new(burst: f64, per_second: f64) -> Self {
        Self { burst, per_second, level: Mutex::new((burst, Instant::now())) }
    }

    /// Waits until `units` are available. Background work leaves 40% for the user.
    pub async fn spend(&self, units: u32, background: bool) {
        let units = f64::from(units);
        let needed = (units + if background { self.burst * 0.4 } else { 0.0 }).min(self.burst);
        while let Some(wait) = self.try_spend(units, needed) {
            tokio::time::sleep(wait).await;
        }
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
    async fn background_work_leaves_room_for_the_user() {
        let quota = Quota::gmail();
        while quota.try_spend(60.0, 460.0).is_none() {}
        let start = Instant::now();
        quota.spend(60, false).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
}
