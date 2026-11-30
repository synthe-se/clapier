//! How often something may be tried: a sliding window per key (an
//! address, a login, a rabbit). Kept in memory: a restart forgets it,
//! which only ever gives an attacker back what one window allowed.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Limiter {
    seen: Mutex<HashMap<String, VecDeque<Instant>>>,
}

/// A rule: at most `max` within `window`.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub max: usize,
    pub window: Duration,
}

impl Rule {
    pub const fn per_minutes(max: usize, minutes: u64) -> Self {
        Self {
            max,
            window: Duration::from_secs(minutes * 60),
        }
    }
}

impl Limiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `key` may be tried again; `Err` carries how long until it
    /// may. Asking does not count: `hit` does.
    pub fn check(&self, key: &str, rule: Rule) -> Result<(), Duration> {
        self.check_at(key, rule, Instant::now())
    }

    fn check_at(&self, key: &str, rule: Rule, now: Instant) -> Result<(), Duration> {
        let mut seen = self.seen.lock().expect("limiter lock");
        let Some(times) = seen.get_mut(key) else {
            return Ok(());
        };
        while times
            .front()
            .is_some_and(|t| now.duration_since(*t) >= rule.window)
        {
            times.pop_front();
        }
        if times.len() < rule.max {
            return Ok(());
        }
        let oldest = *times.front().expect("full");
        Err(rule.window.saturating_sub(now.duration_since(oldest)))
    }

    /// One try of `key`, counted.
    pub fn hit(&self, key: &str) {
        let mut seen = self.seen.lock().expect("limiter lock");
        // a bounded memory: an old address that never comes back goes
        if seen.len() > 50_000 {
            let hour = Duration::from_secs(24 * 3600);
            seen.retain(|_, t| t.back().is_some_and(|t| t.elapsed() < hour));
        }
        let times = seen.entry(key.to_string()).or_default();
        times.push_back(Instant::now());
        if times.len() > 1000 {
            times.pop_front();
        }
    }

    /// Checks, then counts: for what is limited whether it succeeds or not.
    pub fn take(&self, key: &str, rule: Rule) -> Result<(), Duration> {
        self.check(key, rule)?;
        self.hit(key);
        Ok(())
    }

    /// Forgets `key` (a success clears the failures behind it).
    pub fn clear(&self, key: &str) {
        self.seen.lock().expect("limiter lock").remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_fills_then_empties() {
        let limits = Limiter::new();
        let rule = Rule {
            max: 2,
            window: Duration::from_secs(60),
        };
        assert!(limits.take("ip", rule).is_ok());
        assert!(limits.take("ip", rule).is_ok());
        let wait = limits.take("ip", rule).unwrap_err();
        assert!(wait <= Duration::from_secs(60) && wait > Duration::from_secs(50));
        assert!(limits.take("other", rule).is_ok(), "keys are apart");
        let later = Instant::now() + Duration::from_secs(61);
        assert!(limits.check_at("ip", rule, later).is_ok());
        limits.clear("ip");
        assert!(limits.check("ip", rule).is_ok());
    }
}
