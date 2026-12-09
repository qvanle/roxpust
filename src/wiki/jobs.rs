//! The wiki's scheduled work: the daily snapshot, snapshot expiry and the Trash purge.
use super::{bin, doc, history};
use crate::blocks;
use crate::platform::audit;
use crate::platform::error::Result;
use crate::platform::state::AppState;
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde_json::json;
use uuid::Uuid;

const KEEP_DAYS: i64 = 30;

fn zone(name: &str) -> Tz {
    name.parse().unwrap_or(Tz::UTC)
}

/// When the day began there; where clocks jump over midnight, the first time that exists.
fn start_of(day: NaiveDate, zone: Tz, now: DateTime<Utc>) -> DateTime<Utc> {
    (0..4)
        .filter_map(|hour| NaiveTime::from_hms_opt(hour, 0, 0))
        .find_map(|time| zone.from_local_datetime(&day.and_time(time)).earliest())
        .map_or(now - Duration::days(1), |at| at.with_timezone(&Utc))
}

/// Just past midnight, project time: a snapshot of every doc that changed during the day that ended. It is scheduled
/// hourly and takes the projects where it is now that hour.
pub async fn daily_snapshot(state: AppState) -> Result<u64> {
    snapshot_projects(state, true).await
}

/// Run on demand: every project, and where it is not just past midnight, today so far.
pub async fn snapshot_now(state: AppState) -> Result<u64> {
    snapshot_projects(state, false).await
}

async fn snapshot_projects(state: AppState, only_midnight: bool) -> Result<u64> {
    let now = state.clock.now();
    let projects: Vec<(Uuid, String, String)> = sqlx::query_as(
        "select p.id, k.key::text, p.time_zone from projects p
         join project_keys k on k.project_id = p.id and k.is_current where p.state = 'active'",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut taken = 0;
    for (project, key, name) in projects {
        let zone = zone(&name);
        let local = now.with_timezone(&zone);
        let past_midnight = local.hour() == 0;
        if only_midnight && !past_midnight {
            continue;
        }
        let day = if past_midnight {
            local.date_naive() - Duration::days(1)
        } else {
            local.date_naive()
        };
        let mut db = state.pool.acquire().await?;
        let changed = blocks::changed_since(&mut db, project, start_of(day, zone, now)).await?;
        drop(db);
        for id in changed {
            let mut tx = state.pool.begin().await?;
            let found = doc::by_id(&mut tx, project, id).await?.filter(|d| !d.deleted());
            if let Some(found) = found
                && history::snapshot(&mut tx, &found, &key, day, now).await?
            {
                taken += 1;
            }
            tx.commit().await?;
        }
    }
    Ok(taken)
}

/// A snapshot's day is in its project's time zone, so its age is counted there too.
pub async fn snapshot_expiry(state: AppState) -> Result<u64> {
    let projects: Vec<(Uuid, String)> = sqlx::query_as("select id, time_zone from projects")
        .fetch_all(&state.pool)
        .await?;
    let mut gone = 0;
    for (project, name) in projects {
        let today = state.clock.now().with_timezone(&zone(&name)).date_naive();
        gone += sqlx::query("delete from doc_snapshots where project_id = $1 and day < $2")
            .bind(project)
            .bind(today - Duration::days(KEEP_DAYS))
            .execute(&state.pool)
            .await?
            .rows_affected();
    }
    Ok(gone)
}

/// Docs are erased 7 days after their delete, with everything that belongs to them.
pub async fn trash_purge(state: AppState) -> Result<u64> {
    let before = state.clock.now() - bin::PURGE_AFTER;
    let due: Vec<(Uuid, Uuid, String)> =
        sqlx::query_as("select project_id, id, title from docs where delete_root = id and deleted_at <= $1")
            .bind(before)
            .fetch_all(&state.pool)
            .await?;
    let mut erased = 0;
    for (project, root, title) in due {
        let mut tx = state.pool.begin().await?;
        // nothing goes if it was restored meanwhile
        let docs = bin::purge(&mut tx, project, root, Some(before), state.clock.now()).await?;
        if docs > 0 {
            audit::Entry::new(None, "doc.purged")
                .project(project)
                .target("doc", root)
                .data(json!({"title": title, "docs": docs}))
                .record(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        erased += docs;
    }
    Ok(erased)
}
