//! Token expiry warnings, and the removal of sessions that have run out.
use super::session::{ABSOLUTE_DAYS, IDLE_HOURS};
use crate::notify;
use crate::platform::error::Result;
use crate::platform::state::AppState;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use uuid::Uuid;

/// One notice, 7 days before a token expires.
pub async fn token_warnings(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    // marking first means that a token is warned about once, whoever runs this
    let due: Vec<(Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "update api_tokens set warned_at = $1
         where revoked_at is null and warned_at is null and expires_at > $1 and expires_at <= $2
         returning id, user_id, name, expires_at",
    )
    .bind(now)
    .bind(now + Duration::days(7))
    .fetch_all(&mut *tx)
    .await?;
    for (id, user, name, expires_at) in &due {
        let text = format!("Your API token \"{name}\" expires on {}", expires_at.date_naive());
        notify::create(&mut tx, &[*user], None, "token_expiry", &text, json!({"tokenId": id}), now).await?;
    }
    tx.commit().await?;
    Ok(due.len() as u64)
}

pub async fn session_sweep(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let done = sqlx::query("delete from sessions where last_seen_at < $1 or created_at <= $2")
        .bind(now - Duration::hours(IDLE_HOURS))
        .bind(now - Duration::days(ABSOLUTE_DAYS))
        .execute(&state.pool)
        .await?;
    Ok(done.rows_affected())
}
