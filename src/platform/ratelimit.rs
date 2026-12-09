//! Calls per token: a bucket of 300 that refills over a minute.
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

pub const CAPACITY: f64 = 300.0;
const PER_SECOND: f64 = CAPACITY / 60.0;

#[derive(Default)]
pub struct RateLimiter {
    /// token → (calls left, when counted)
    buckets: Mutex<HashMap<Uuid, (f64, DateTime<Utc>)>>,
}

impl RateLimiter {
    /// Takes one call, or says how many seconds until there is one.
    pub fn take(&self, key: Uuid, now: DateTime<Utc>) -> Result<(), u64> {
        let mut buckets = self.buckets.lock().expect("never poisoned");
        if buckets.len() > 10_000 {
            buckets.retain(|_, (_, at)| (now - *at).num_minutes() < 10);
        }
        let (left, at) = buckets.entry(key).or_insert((CAPACITY, now));
        let elapsed = (now - *at).num_milliseconds().max(0) as f64 / 1000.0;
        *left = (*left + elapsed * PER_SECOND).min(CAPACITY);
        *at = now;
        if *left >= 1.0 {
            *left -= 1.0;
            Ok(())
        } else {
            Err((((1.0 - *left) / PER_SECOND).ceil() as u64).max(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn refuses_after_the_capacity_and_refills() {
        let (limiter, key, start) = (RateLimiter::default(), Uuid::new_v4(), Utc::now());
        for _ in 0..300 {
            limiter.take(key, start).unwrap();
        }
        assert_eq!(limiter.take(key, start), Err(1));
        assert!(limiter.take(Uuid::new_v4(), start).is_ok());
        assert!(limiter.take(key, start + Duration::seconds(1)).is_ok());
        // five tokens a second, never above the capacity
        let later = start + Duration::hours(1);
        for _ in 0..300 {
            limiter.take(key, later).unwrap();
        }
        assert!(limiter.take(key, later).is_err());
    }
}
