//! The files' scheduled work: uploads never completed, files nothing names (FR-2.7.10, AC-2.7.9), and objects in
//! storage with no row.
use crate::platform::error::Result;
use crate::platform::state::AppState;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashSet;
use uuid::Uuid;

/// An orphaned file is erased this long after it was let go of.
pub const KEEP: Duration = Duration::days(30);
/// A file just uploaded may not be in its block yet.
pub const GRACE: Duration = Duration::hours(1);

/// A doc's file is in use while a live block of the project, or a stored version or snapshot, names it.
const IN_USE: &str = "(exists (select 1 from blocks b where b.project_id = a.project_id and b.deleted_at is null
        and b.attrs ->> 'attachmentId' = a.id::text)
    or exists (select 1 from doc_versions v where v.project_id = a.project_id and position(a.id::text in v.content::text) > 0)
    or exists (select 1 from doc_snapshots s where s.project_id = a.project_id and position(a.id::text in s.content::text) > 0))";

/// Uploads whose 15 minutes passed without a complete: the row goes, with any object that did arrive.
pub async fn upload_expiry(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let due: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, storage_key from attachments where state = 'pending' and expires_at <= $1 order by expires_at limit 1000",
    )
    .bind(now)
    .fetch_all(&state.pool)
    .await?;
    let mut gone = 0;
    for (id, key) in due {
        if let Some(store) = &state.storage {
            store.delete(&key).await?;
        }
        gone += sqlx::query("delete from attachments where id = $1 and state = 'pending' and expires_at <= $2")
            .bind(id)
            .bind(now)
            .execute(&state.pool)
            .await?
            .rows_affected();
    }
    Ok(gone)
}

/// Marks the doc files nothing names, clears the mark from those named again, and erases what has been orphaned for
/// 30 days. Story files are let go of by detaching them or erasing the story. Then removes objects with no row.
pub async fn orphan_files(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    sqlx::query(&format!(
        "update attachments a set orphaned_at = null where a.owner_type = 'doc' and a.state = 'ready'
         and a.orphaned_at is not null and {IN_USE}"
    ))
    .execute(&state.pool)
    .await?;
    let marked = sqlx::query(&format!(
        "update attachments a set orphaned_at = $1 where a.owner_type = 'doc' and a.state = 'ready'
         and a.orphaned_at is null and a.created_at <= $2 and not {IN_USE}"
    ))
    .bind(now)
    .bind(now - GRACE)
    .execute(&state.pool)
    .await?
    .rows_affected();
    let Some(store) = state.storage.clone() else {
        if marked > 0 {
            tracing::info!(marked, "orphan files: storage is not set, nothing erased");
        }
        return Ok(0);
    };
    let due: Vec<(Uuid, String)> =
        sqlx::query_as("select id, storage_key from attachments where orphaned_at <= $1 order by orphaned_at")
            .bind(now - KEEP)
            .fetch_all(&state.pool)
            .await?;
    let mut erased = 0;
    for (id, key) in due {
        store.delete(&key).await?;
        erased += sqlx::query("delete from attachments where id = $1 and orphaned_at <= $2")
            .bind(id)
            .bind(now - KEEP)
            .execute(&state.pool)
            .await?
            .rows_affected();
    }
    let strays = strays(&state, Utc::now()).await?;
    if marked + erased + strays > 0 {
        tracing::info!(marked, erased, strays, "orphan files");
    }
    Ok(erased + strays)
}

/// Objects under `p/` that no row names and that storage has held for over an hour. Storage stamps them with its own
/// clock, so the wall clock is compared, not the app's.
pub async fn strays(state: &AppState, wall: DateTime<Utc>) -> Result<u64> {
    let Some(store) = &state.storage else {
        return Ok(0);
    };
    let objects = store.list("p/").await?;
    let mut removed = 0;
    for chunk in objects.chunks(1000) {
        let keys: Vec<String> = chunk.iter().map(|(k, _)| k.clone()).collect();
        let known: HashSet<String> =
            sqlx::query_scalar::<_, String>("select storage_key from attachments where storage_key = any($1)")
                .bind(&keys)
                .fetch_all(&state.pool)
                .await?
                .into_iter()
                .collect();
        for (key, at) in chunk {
            if !known.contains(key) && *at <= wall - GRACE {
                store.delete(key).await?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}
