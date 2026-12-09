//! A story's description: co-edited like a doc's body (FR-3.6.2, TD-4), and read and written as Markdown through the API
//! (FR-3.7.4). The story row is the structure lock; a story in Trash or in a closed sprint takes no text (FR-3.4.12).
use super::store::{self, Scope, StoryRow};
use super::{Work, context, stories};
use crate::api::{DocContentWrite, DocContentWriteSkippedItem};
use crate::blocks::{self, Owner};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action};
use crate::wiki::content::Opened;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::PgConnection;

/// Who last edited is stamped at most this often while someone types.
const STAMP_EVERY: Duration = Duration::seconds(30);

async fn closed(db: &mut PgConnection, row: &StoryRow) -> Result<bool> {
    Ok(stories::require_editable(db, row).await.is_err())
}

/// The story for the editing socket, for a caller who may read it.
pub async fn open(db: &mut PgConnection, actor: &Actor, key: &str, reference: &str, now: DateTime<Utc>) -> Result<Opened> {
    let project = access::resolve(&mut *db, actor, key).await?;
    project.require(actor, Action::Read)?;
    let row = store::require(db, project.id, reference, Scope::Live, false, now).await?;
    let can_edit = project.require(actor, Action::EditContent).is_ok() && !closed(db, &row).await?;
    Ok(Opened {
        title: format!("{}: {}", context::reference(&project.key, row.number), row.title()),
        owner: stories::owner(&project, &row),
        can_edit,
    })
}

/// Whether the caller may still change the description.
pub async fn can_edit(db: &mut PgConnection, actor: &Actor, owner: &Owner) -> Result<bool> {
    let Ok(project) = access::resolve(&mut *db, actor, &owner.key).await else {
        return Ok(false);
    };
    if project.require(actor, Action::EditContent).is_err() {
        return Ok(false);
    }
    match store::by_id(db, owner.project, owner.id).await {
        Ok(row) if !row.deleted() => Ok(!closed(db, &row).await?),
        Ok(_) => Ok(false),
        Err(e) if e.status.is_client_error() => Ok(false),
        Err(e) => Err(e),
    }
}

/// Locks the story for a change to the structure of its description; the lock holds until the transaction ends.
pub async fn lock_for_edit(db: &mut PgConnection, actor: &Actor, owner: &Owner) -> Result<()> {
    let project = access::resolve(&mut *db, actor, &owner.key).await?;
    let row = store::find(db, owner.project, &owner.id.to_string(), Scope::Any, true, Utc::now())
        .await?
        .ok_or_else(ApiError::not_found)?;
    if row.deleted() {
        return Err(ApiError::not_found());
    }
    project.require(actor, Action::EditContent)?;
    stories::require_editable(db, &row).await
}

/// Stamps the last editor, without touching the version that field edits and moves quote (FR-3.4.15), and tells open
/// views; only when something visible changes: another editor, or 30 seconds since the last stamp.
pub async fn changed(db: &mut PgConnection, owner: &Owner, by: &Actor, now: DateTime<Utc>) -> Result<()> {
    let via = by.token.as_ref().map(|t| t.name.clone());
    let stamped = sqlx::query(
        "update stories set updated_at = $3, updated_by = $4, updated_via = $5
         where project_id = $1 and id = $2
           and (updated_by is distinct from $4 or updated_via is distinct from $5 or updated_at < $6)",
    )
    .bind(owner.project)
    .bind(owner.id)
    .bind(now)
    .bind(by.user_id)
    .bind(&via)
    .bind(now - STAMP_EVERY)
    .execute(&mut *db)
    .await?
    .rows_affected();
    if stamped > 0 {
        let payload = json!({"id": owner.id, "description": true});
        events::publish(db, Some(owner.project), "story", "story.updated", payload).await?;
    }
    Ok(())
}

fn tagged(etag: &str) -> [(header::HeaderName, String); 1] {
    [(header::ETAG, format!("\"{etag}\""))]
}

pub async fn read(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, reference)): Path<(String, String)>,
) -> Result<Response> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let now = state.clock.now();
    let row = store::require(&mut db, project.id, &reference, Scope::Live, false, now).await?;
    let (text, etag) = blocks::read_markdown(&mut db, &stories::owner(&project, &row), now).await?;
    let kind = (header::CONTENT_TYPE, "text/markdown;charset=UTF-8".to_string());
    Ok(([kind], tagged(&etag), text).into_response())
}

pub async fn write(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    headers: HeaderMap,
    text: String,
) -> Result<Response> {
    let sent = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    if sent.is_some_and(|t| !t.to_ascii_lowercase().starts_with("text/markdown")) {
        return Err(ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "media.unsupported").detail("Send text/markdown"));
    }
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    stories::require_editable(&mut work.tx, &row).await?;
    let owner = stories::owner(&work.project, &row);
    let etag = headers.get(header::IF_MATCH).and_then(|v| v.to_str().ok());
    let written = blocks::write_markdown(&mut work.tx, &owner, &work.actor, etag, &text, work.now).await?;
    if written.applied > 0 {
        // an open editor stamps the story at most every 30 s; a write through the API always counts as an edit
        sqlx::query("update stories set updated_at = $3, updated_by = $4, updated_via = $5 where project_id = $1 and id = $2")
            .bind(project)
            .bind(row.id)
            .bind(work.now)
            .bind(work.actor.user_id)
            .bind(work.via())
            .execute(&mut *work.tx)
            .await?;
        let data = json!({"changes": {"description": {"edits": written.applied}}});
        work.history(row.id, "updated", data).await?;
        let payload = json!({"id": row.id, "description": true});
        events::publish(&mut work.tx, Some(project), "story", "story.updated", payload).await?;
        crate::wiki::rebuild_story_mentions(&mut work.tx, &owner, work.now).await?;
    }
    work.tx.commit().await?;
    let skipped = written
        .skipped
        .iter()
        .map(|(block, reason)| {
            Ok(DocContentWriteSkippedItem {
                block_id: block.to_string(),
                reason: reason.parse().map_err(|_| ApiError::server("an unknown skip reason"))?,
            })
        })
        .collect::<Result<_>>()?;
    let body = DocContentWrite {
        markdown: written.markdown,
        etag: written.etag.clone(),
        skipped,
    };
    Ok((tagged(&written.etag), Json(body)).into_response())
}
