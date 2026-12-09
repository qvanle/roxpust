//! What every task service shares: the fixed statuses and priorities, story references and the project's day.
use crate::platform::error::Result;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::PgExecutor;
use uuid::Uuid;

/// The seven fixed statuses, in order (FR-3.2.1).
pub const STATUSES: [&str; 7] = ["idea", "refining", "ready", "specifying", "implementing", "review", "done"];
pub const PRIORITIES: [&str; 4] = ["urgent", "high", "medium", "low"];

/// The status's place in the flow; unknown ones sort first.
pub fn order(status: &str) -> usize {
    STATUSES.iter().position(|s| *s == status).unwrap_or(0)
}

/// The gate a story crosses into each status after Idea: one per forward step; Gate 5 covers both specifying →
/// implementing and implementing → review (FR-3.2.2).
pub const GATE: [i64; 6] = [2, 3, 4, 5, 5, 6];

/// The gate crossed to enter `status`; 0 for Idea.
pub fn gate_into(status: &str) -> i64 {
    match order(status) {
        0 => 0,
        i => GATE[i - 1],
    }
}

/// `<KEY>-<n>` with the project's current key (FR-3.1).
pub fn reference(key: &str, number: i32) -> String {
    format!("{}-{number}", key.to_uppercase())
}

/// Today in the project's time zone: due dates, days left, burndown days (FR-3.5.8).
pub async fn today(db: impl PgExecutor<'_>, project: Uuid, now: DateTime<Utc>) -> Result<NaiveDate> {
    Ok(now.with_timezone(&zone(db, project).await?).date_naive())
}

pub async fn zone(db: impl PgExecutor<'_>, project: Uuid) -> Result<chrono_tz::Tz> {
    let name: Option<String> = sqlx::query_scalar("select time_zone from projects where id = $1")
        .bind(project)
        .fetch_optional(db)
        .await?;
    Ok(name.and_then(|n| n.parse().ok()).unwrap_or(chrono_tz::UTC))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_use_the_key_in_capitals() {
        assert_eq!(reference("alpha", 12), "ALPHA-12");
        assert_eq!(order("ready"), 2);
        assert_eq!(order("done"), 6);
        assert_eq!(gate_into("idea"), 0);
        assert_eq!(gate_into("refining"), 2);
        assert_eq!(gate_into("implementing"), 5);
        assert_eq!(gate_into("review"), 5);
        assert_eq!(gate_into("done"), 6);
    }
}
