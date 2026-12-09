//! Scheduled work. Every instance with the worker role keeps the schedule; a row lock lets one of them run a job.
//! The schedule follows the real clock (UTC); what a job does follows the application's clock.
use super::error::Result;
use super::state::AppState;
use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use std::future::Future;
use std::pin::Pin;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum When {
    Hourly {
        minute: u32,
    },
    Daily {
        hour: u32,
        minute: u32,
    },
    Every {
        seconds: u32,
    },
    /// `weekday` counts from Monday as 0.
    Weekly {
        weekday: u32,
        hour: u32,
        minute: u32,
    },
}

impl When {
    /// The first time after `now`.
    pub fn next(self, now: DateTime<Utc>) -> DateTime<Utc> {
        let (hour, minute, period) = match self {
            When::Hourly { minute } => (now.hour(), minute, Duration::hours(1)),
            When::Daily { hour, minute } => (hour, minute, Duration::days(1)),
            When::Every { seconds } => return now + Duration::seconds(i64::from(seconds)),
            When::Weekly { weekday, hour, minute } => {
                let mut at = When::Daily { hour, minute }.next(now);
                while at.weekday().num_days_from_monday() != weekday {
                    at += Duration::days(1);
                }
                return at;
            }
        };
        let at = now
            .date_naive()
            .and_hms_opt(hour, minute, 0)
            .expect("a time of day")
            .and_utc();
        if at > now { at } else { at + period }
    }
}

pub type Run = fn(AppState) -> Pin<Box<dyn Future<Output = Result<u64>> + Send>>;

#[derive(Clone, Copy)]
pub struct Job {
    pub name: &'static str,
    pub when: When,
    /// How long the lock holds if its owner dies.
    pub at_most: Duration,
    /// Returns how many rows it changed.
    pub run: Run,
    /// What it does when asked for by hand; the same as `run` for most jobs.
    pub on_demand: Run,
}

/// Runs the job unless another instance holds its lock; `None` when it does.
pub async fn run_locked(state: &AppState, job: &Job) -> Result<Option<u64>> {
    let owner = Uuid::new_v4().to_string();
    let locked = sqlx::query(
        "insert into job_locks (name, lock_until, locked_at, locked_by)
         values ($1, now() + make_interval(secs => $2), now(), $3)
         on conflict (name) do update set lock_until = excluded.lock_until, locked_at = excluded.locked_at,
             locked_by = excluded.locked_by
         where job_locks.lock_until <= now()",
    )
    .bind(job.name)
    .bind(job.at_most.num_seconds() as f64)
    .bind(&owner)
    .execute(&state.pool)
    .await?;
    if locked.rows_affected() == 0 {
        return Ok(None);
    }
    let changed = (job.run)(state.clone()).await;
    sqlx::query("update job_locks set lock_until = now() where name = $1 and locked_by = $2")
        .bind(job.name)
        .bind(&owner)
        .execute(&state.pool)
        .await?;
    changed.map(Some)
}

/// Starts the schedule of every job.
pub fn start(state: &AppState) {
    for job in state.jobs.iter().copied() {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                let now = Utc::now();
                tokio::time::sleep((job.when.next(now) - now).to_std().unwrap_or_default()).await;
                match run_locked(&state, &job).await {
                    Ok(Some(changed)) if changed > 0 => tracing::info!("job {} changed {changed} rows", job.name),
                    Ok(_) => {}
                    Err(e) => tracing::error!("job {} failed: {}", job.name, e.code),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_run() {
        let at = |t: &str| t.parse::<DateTime<Utc>>().unwrap();
        let hourly = When::Hourly { minute: 5 };
        assert_eq!(hourly.next(at("2026-12-08T10:04:59Z")), at("2026-12-08T10:05:00Z"));
        assert_eq!(hourly.next(at("2026-12-08T10:05:00Z")), at("2026-12-08T11:05:00Z"));
        assert_eq!(hourly.next(at("2026-12-08T23:30:00Z")), at("2026-12-09T00:05:00Z"));
        let often = When::Every { seconds: 10 };
        assert_eq!(often.next(at("2026-12-08T23:59:55Z")), at("2026-12-09T00:00:05Z"));
        let daily = When::Daily { hour: 3, minute: 10 };
        assert_eq!(daily.next(at("2026-12-08T01:00:00Z")), at("2026-12-08T03:10:00Z"));
        assert_eq!(daily.next(at("2026-12-08T03:10:00Z")), at("2026-12-09T03:10:00Z"));
        // 8 Dec 2026 is a Tuesday
        let sunday = When::Weekly {
            weekday: 6,
            hour: 4,
            minute: 0,
        };
        assert_eq!(sunday.next(at("2026-12-08T01:00:00Z")), at("2026-12-13T04:00:00Z"));
        assert_eq!(sunday.next(at("2026-12-13T03:59:00Z")), at("2026-12-13T04:00:00Z"));
        assert_eq!(sunday.next(at("2026-12-13T04:00:00Z")), at("2026-12-20T04:00:00Z"));
    }
}
