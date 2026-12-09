//! A doc's content as Markdown through the API: read with a front matter of what the doc is, and written as a merge
//! into the live blocks.
use super::commands::Change;
use super::doc::{self, Doc};
use super::{mentions, owner, slugs};
use crate::api::{DocContentWrite, DocContentWriteSkippedItem};
use crate::blocks;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{Action, ProjectRef};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::SecondsFormat;
use serde_json::json;
use sqlx::PgConnection;

/// Whether the caller asks for Markdown ahead of JSON.
pub fn wanted(headers: &HeaderMap) -> bool {
    let (mut markdown, mut other) = (-1.0f32, -1.0f32);
    for part in headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
    {
        let mut pieces = part.split(';').map(str::trim);
        let media = pieces.next().unwrap_or("").to_ascii_lowercase();
        let q = pieces.find_map(|p| p.strip_prefix("q=")?.parse().ok()).unwrap_or(1.0);
        if media == "text/markdown" {
            markdown = markdown.max(q);
        } else if media == "application/json" || (media.starts_with("application/") && media.ends_with("+json")) {
            other = other.max(q);
        }
    }
    markdown > 0.0 && markdown > other
}

/// What the doc is, as YAML front matter; a write may send it back, it is not content.
async fn front_matter(db: &mut PgConnection, of: &Doc) -> Result<String> {
    let slug = slugs::current(db, of.id).await?;
    let or_null = |v: Option<String>| v.unwrap_or_else(|| "null".into());
    Ok(format!(
        "---\nid: {}\nslug: {}\ntitle: {}\ntype: {}\nparent: {}\nstatus: {}\nversion: {}\nupdated: {}\n---\n\n",
        of.id,
        or_null(slug),
        json!(of.title),
        of.kind,
        or_null(of.parent_id.map(|id| id.to_string())),
        or_null(of.status.clone()),
        of.version,
        of.updated_at.to_rfc3339_opts(SecondsFormat::AutoSi, true),
    ))
}

fn tagged(etag: &str) -> [(header::HeaderName, String); 1] {
    [(header::ETAG, format!("\"{etag}\""))]
}

/// The Markdown read of a doc the caller may read.
pub async fn read(state: &AppState, project: &ProjectRef, name: &str) -> Result<Response> {
    let mut tx = state.pool.begin().await?;
    let found = doc::resolve(&mut tx, project.id, name).await?;
    let (text, etag) = blocks::read_markdown(&mut tx, &owner(&found, &project.key), state.clock.now()).await?;
    let all = front_matter(&mut tx, &found).await? + &text;
    tx.commit().await?;
    let kind = (header::CONTENT_TYPE, "text/markdown;charset=UTF-8".to_string());
    Ok(([kind], tagged(&etag), all).into_response())
}

pub async fn write(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    headers: HeaderMap,
    text: String,
) -> Result<Response> {
    let sent = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    if sent.is_some_and(|t| !t.to_ascii_lowercase().starts_with("text/markdown")) {
        return Err(ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "media.unsupported").detail("Send text/markdown"));
    }
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let found = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    let owner = owner(&found, &change.project.key);
    let etag = headers.get(header::IF_MATCH).and_then(|v| v.to_str().ok());
    let written = blocks::write_markdown(&mut change.tx, &owner, &change.actor, etag, &text, change.now).await?;
    if written.applied > 0 {
        // an open editor stamps the doc at most every 30 s; a write through the API always counts as an edit
        let mut after = change.reread(found.id).await?;
        if after.updated_at == found.updated_at {
            sqlx::query("update docs set updated_at = $2, updated_by = $3, updated_via = $4 where id = $1")
                .bind(found.id)
                .bind(change.now)
                .bind(change.actor.user_id)
                .bind(doc::via(&change.actor))
                .execute(&mut *change.tx)
                .await?;
            after = change.reread(found.id).await?;
            doc::publish(&mut change.tx, &after, "doc.updated").await?;
        }
        mentions::rebuild_doc(&mut change.tx, &owner, change.now).await?;
        let data = json!({"edits": written.applied, "skipped": written.skipped.len()});
        change.record("doc.content_written", found.id, data).await?;
    }
    let after = change.reread(found.id).await?;
    let markdown = front_matter(&mut change.tx, &after).await? + &written.markdown;
    change.tx.commit().await?;
    let skipped = written
        .skipped
        .iter()
        .map(|(block, reason)| {
            Ok(DocContentWriteSkippedItem {
                block_id: block.to_string(),
                reason: doc::parse(reason)?,
            })
        })
        .collect::<Result<_>>()?;
    let body = DocContentWrite {
        markdown,
        etag: written.etag.clone(),
        skipped,
    };
    Ok((tagged(&written.etag), Json(body)).into_response())
}

/// Adds `text` at the end of a cycle's Review sub-doc, as a Markdown write from what it says now (FR-2.6.12). A cycle
/// without a live Review is left alone.
pub async fn append_review(
    db: &mut PgConnection,
    project: &ProjectRef,
    actor: &Actor,
    ip: std::net::IpAddr,
    cycle: uuid::Uuid,
    text: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<()> {
    let review: Option<uuid::Uuid> = sqlx::query_scalar(
        "select id from docs where project_id = $1 and parent_id = $2 and deleted_at is null
           and subdoc_kind = 'review' and state = 'active' order by sort_key limit 1",
    )
    .bind(project.id)
    .bind(cycle)
    .fetch_optional(&mut *db)
    .await?;
    let Some(review) = review else {
        return Ok(());
    };
    let found = doc::lock(db, project.id, review).await?;
    let owner = owner(&found, &project.key);
    let (body, etag) = blocks::read_markdown(db, &owner, now).await?;
    let body = body.trim_end();
    let all = format!(
        "{}{}\n",
        if body.is_empty() {
            String::new()
        } else {
            format!("{body}\n\n")
        },
        text.trim()
    );
    let written = blocks::write_markdown(db, &owner, actor, Some(&etag), &all, now).await?;
    if written.applied == 0 {
        return Ok(());
    }
    sqlx::query("update docs set updated_at = $2, updated_by = $3, updated_via = $4 where id = $1")
        .bind(found.id)
        .bind(now)
        .bind(actor.user_id)
        .bind(doc::via(actor))
        .execute(&mut *db)
        .await?;
    let after = doc::by_id(db, project.id, found.id).await?.ok_or_else(ApiError::not_found)?;
    doc::publish(db, &after, "doc.updated").await?;
    mentions::rebuild_doc(db, &owner, now).await?;
    crate::platform::audit::Entry::new(Some(actor), "doc.content_written")
        .project(project.id)
        .target("doc", found.id)
        .data(json!({"edits": written.applied, "skipped": written.skipped.len()}))
        .ip(ip)
        .record(&mut *db)
        .await?;
    Ok(())
}
