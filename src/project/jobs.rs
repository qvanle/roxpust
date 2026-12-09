//! The project lifecycle's jobs: erase what is due, warn the owners first, free old keys and drop old invites.
use super::commands::PURGE_AFTER;
use super::keys::RESERVED_FOR;
use crate::notify;
use crate::platform::audit;
use crate::platform::error::Result;
use crate::platform::state::AppState;
use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

/// Erases a project 7 days after its deletion was asked for. Its keys stay reserved 90 days.
pub async fn purge(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let due: Vec<Uuid> =
        sqlx::query_scalar("select id from projects where state = 'deletion_pending' and deletion_requested_at <= $1")
            .bind(now - PURGE_AFTER)
            .fetch_all(&state.pool)
            .await?;
    let mut purged = 0;
    for id in due {
        let mut tx = state.pool.begin().await?;
        // gone, cancelled or taken by another instance since the list was read
        let still: Option<Uuid> =
            sqlx::query_scalar("select id from projects where id = $1 and state = 'deletion_pending' for update skip locked")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if still.is_none() {
            continue;
        }
        let key: Option<String> = sqlx::query_scalar("select key::text from project_keys where project_id = $1 and is_current")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        sqlx::query("update project_keys set is_current = false, reserved_until = $1 where project_id = $2")
            .bind(now + RESERVED_FOR)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // the audit entry outlives the project
        let mut entry = audit::Entry::new(None, "project.purged").project(id);
        if let Some(key) = key {
            entry = entry.target("project", key);
        }
        entry.record(&mut *tx).await?;
        sqlx::query("delete from projects where id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!("project {id} purged");
        purged += 1;
    }
    Ok(purged)
}

/// Tells the owners one day before their project is erased, once.
pub async fn purge_warning(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let due: Vec<(Uuid, String, String)> = sqlx::query_as(
        "select p.id, p.name, k.key::text from projects p
         join project_keys k on k.project_id = p.id and k.is_current
         where p.state = 'deletion_pending' and p.deletion_requested_at <= $1
         and not exists (select 1 from notifications n where n.project_id = p.id
             and n.data->'data'->>'event' = 'purge_tomorrow' and n.created_at >= p.deletion_requested_at)",
    )
    .bind(now - (PURGE_AFTER - Duration::days(1)))
    .fetch_all(&state.pool)
    .await?;
    let warned = due.len() as u64;
    for (id, name, key) in due {
        let mut tx = state.pool.begin().await?;
        let owners: Vec<Uuid> = sqlx::query_scalar("select user_id from memberships where project_id = $1 and role = 'owner'")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
        let text = format!("Project {name} ({key}) will be erased tomorrow");
        let data = json!({"event": "purge_tomorrow"});
        notify::create(&mut tx, &owners, Some(id), "project_lifecycle", &text, data, now).await?;
        tx.commit().await?;
    }
    Ok(warned)
}

/// Frees the keys of erased projects once their reservation ends.
pub async fn key_release(state: AppState) -> Result<u64> {
    let done = sqlx::query("delete from project_keys where project_id is null and reserved_until < $1")
        .bind(state.clock.now())
        .execute(&state.pool)
        .await?;
    Ok(done.rows_affected())
}

/// An expired invite shows as such for 30 days, then goes.
pub async fn invite_expiry(state: AppState) -> Result<u64> {
    let done = sqlx::query("delete from invites where accepted_at is null and expires_at < $1")
        .bind(state.clock.now() - Duration::days(30))
        .execute(&state.pool)
        .await?;
    Ok(done.rows_affected())
}
