//! Stories in the project Trash (FR-3.1.10): listed and emptied with docs, erased 7 days after deletion. Erasing keeps
//! the row's number, so it is never reused and links to it show "deleted" (FR-3.1.11).
use super::context;
use crate::api::{BinItem, BinItemKind};
use crate::blocks;
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::Result;
use crate::platform::events;
use crate::platform::state::AppState;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

pub const PURGE_AFTER: Duration = Duration::days(7);

/// id, number, title, when and by whom.
type Trashed = (Uuid, i32, Option<String>, DateTime<Utc>, Option<Uuid>);

/// The stories in a project's Trash, as Trash lists them.
pub async fn items(db: &mut PgConnection, project: Uuid, key: &str) -> Result<Vec<BinItem>> {
    let rows: Vec<Trashed> = sqlx::query_as(
        "select id, number, title, deleted_at, deleted_by from stories
         where project_id = $1 and deleted_at is not null and erased_at is null order by deleted_at desc, id",
    )
    .bind(project)
    .fetch_all(&mut *db)
    .await?;
    let by: Vec<Uuid> = rows.iter().filter_map(|r| r.4).collect();
    let people = users::briefs(&mut *db, &by).await?;
    Ok(rows
        .into_iter()
        .map(|(id, number, title, at, by)| BinItem {
            at,
            by: by.and_then(|u| people.get(&u).cloned()),
            children: 0,
            id,
            kind: BinItemKind::Story,
            purge_at: Some(at + PURGE_AFTER),
            ref_: Some(context::reference(key, number)),
            slug: None,
            title: title.unwrap_or_default(),
        })
        .collect())
}

/// Erases one story in Trash: its description, sub-tasks, labels, approvals, history, comments and mentions. The row
/// is locked and checked first, so a restore that lands meanwhile wins. Returns 1, or 0 if it was restored.
pub async fn erase(
    db: &mut PgConnection,
    project: Uuid,
    id: Uuid,
    deleted_before: Option<DateTime<Utc>>,
    by: Option<&Actor>,
    now: DateTime<Utc>,
) -> Result<u64> {
    let row: Option<(i32, Option<String>)> = sqlx::query_as(
        "select number, title from stories where project_id = $1 and id = $2 and deleted_at is not null and erased_at is null
         and ($3::timestamptz is null or deleted_at <= $3) for update",
    )
    .bind(project)
    .bind(id)
    .bind(deleted_before)
    .fetch_optional(&mut *db)
    .await?;
    let Some((number, title)) = row else {
        return Ok(0);
    };
    blocks::purge(db, project, &[id]).await?;
    crate::files::orphan_all(db, project, "story", &[id], now).await?;
    sqlx::query(
        "delete from mentions where project_id = $1 and (source_type = 'story' and source_id = $2
             or source_type = 'comment' and source_id in (
                 select c.id from comments c join comment_threads t on t.id = c.thread_id
                 where t.project_id = $1 and t.target_type = 'story' and t.target_id = $2))",
    )
    .bind(project)
    .bind(id)
    .execute(&mut *db)
    .await?;
    for sql in [
        "delete from comment_threads where project_id = $1 and target_type = 'story' and target_id = $2",
        "delete from subtasks where project_id = $1 and story_id = $2",
        "delete from story_labels where project_id = $1 and story_id = $2",
        "delete from approvals where project_id = $1 and story_id = $2",
        "delete from story_activity where project_id = $1 and story_id = $2",
    ] {
        sqlx::query(sql).bind(project).bind(id).execute(&mut *db).await?;
    }
    sqlx::query(
        "update stories set title = null, erased_at = $2, assignee_id = null, tactic_doc_id = null, due_date = null,
             sprint_id = null, version = version + 1
         where id = $1",
    )
    .bind(id)
    .bind(now)
    .execute(&mut *db)
    .await?;
    audit::Entry::new(by, "story.purged")
        .project(project)
        .target("story", id)
        .data(json!({"number": number, "title": title}))
        .record(&mut *db)
        .await?;
    events::publish(db, Some(project), "story", "story.purged", json!({"id": id})).await?;
    Ok(1)
}

/// Empties the stories out of a project's Trash, in the caller's transaction.
pub async fn empty(db: &mut PgConnection, project: Uuid, by: &Actor, now: DateTime<Utc>) -> Result<u64> {
    let ids: Vec<Uuid> =
        sqlx::query_scalar("select id from stories where project_id = $1 and deleted_at is not null and erased_at is null")
            .bind(project)
            .fetch_all(&mut *db)
            .await?;
    let mut n = 0;
    for id in ids {
        n += erase(db, project, id, None, Some(by), now).await?;
    }
    Ok(n)
}

/// Stories in Trash are erased 7 days after deletion (FR-3.1.10), each in its own transaction.
pub async fn purge(state: AppState) -> Result<u64> {
    let now = state.clock.now();
    let cutoff = now - PURGE_AFTER;
    let due: Vec<(Uuid, Uuid)> =
        sqlx::query_as("select project_id, id from stories where deleted_at <= $1 and erased_at is null")
            .bind(cutoff)
            .fetch_all(&state.pool)
            .await?;
    let mut n = 0;
    for (project, id) in due {
        let mut tx = state.pool.begin().await?;
        n += erase(&mut tx, project, id, Some(cutoff), None, now).await?;
        tx.commit().await?;
    }
    Ok(n)
}
