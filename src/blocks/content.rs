//! The body as Markdown for the API: a read keeps what it gave out for 24 hours under a fresh ETag, and a write is
//! merged from that read into the live blocks, by the same changes an open editor makes.
use super::ops::{self, Reject};
use super::plan::{self, After, Base, Step};
use super::{Owner, blocks_of, body_of, markdown, store};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use sqlx::types::Json;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const KEEP: Duration = Duration::hours(24);
const MAX_BYTES: usize = 1_048_576;

/// What a write did, and the body afterwards.
pub struct Written {
    pub markdown: String,
    pub etag: String,
    /// (block, why it was left alone)
    pub skipped: Vec<(Uuid, &'static str)>,
    pub applied: usize,
}

/// The body as Markdown, and the ETag that names this read.
pub async fn read_markdown(db: &mut PgConnection, owner: &Owner, now: DateTime<Utc>) -> Result<(String, String)> {
    let rows = store::live(db, owner).await?;
    let blocks = blocks_of(&rows)?;
    let mut base = Vec::with_capacity(rows.len());
    for (row, block) in rows.iter().zip(&blocks) {
        let sv = match markdown::has_text(&row.kind) {
            true => Some(STANDARD.encode(body_of(row)?.vector())),
            false => None,
        };
        base.push(Base {
            id: row.id,
            version: row.version,
            kind: row.kind.clone(),
            attrs: row.attributes(),
            inline: markdown::render_inline(&block.text),
            sv,
        });
    }
    let text = markdown::render_markdown(&blocks);
    let etag = format!("md-{}", Uuid::new_v4());
    sqlx::query("delete from content_etags where created_at < $1")
        .bind(now - KEEP)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "insert into content_etags (etag, project_id, owner_type, owner_id, markdown, base, created_at)
         values ($1, $2, $7, $3, $4, $5, $6)",
    )
    .bind(&etag)
    .bind(owner.project)
    .bind(owner.id)
    .bind(&text)
    .bind(Json(base))
    .bind(now)
    .bind(owner.kind.as_str())
    .execute(db)
    .await?;
    Ok((text, etag))
}

fn refused(reject: Reject) -> ApiError {
    match reject.code.as_str() {
        "too_large" => ApiError::rule("too_large").detail("A part of the change is too large"),
        "server.error" => ApiError::server("a Markdown write failed"),
        other => ApiError::server(format!("a Markdown write was refused: {other}")),
    }
}

/// Merges the Markdown into the live blocks, from the read `etag` names. The caller holds the doc's lock.
pub async fn write_markdown(
    db: &mut PgConnection,
    owner: &Owner,
    actor: &Actor,
    etag: Option<&str>,
    text: &str,
    now: DateTime<Utc>,
) -> Result<Written> {
    let Some(etag) = etag.filter(|e| !e.trim().is_empty()) else {
        return Err(ApiError::new(StatusCode::PRECONDITION_REQUIRED, "etag.required")
            .detail("Send If-Match with the ETag of the Markdown read your change started from"));
    };
    let tag = etag.replace("W/", "").replace('"', "");
    let base: Option<Json<Vec<Base>>> = sqlx::query_scalar(
        "select base from content_etags where etag = $1 and project_id = $2 and owner_id = $3 and created_at >= $4",
    )
    .bind(tag.trim())
    .bind(owner.project)
    .bind(owner.id)
    .bind(now - KEEP)
    .fetch_optional(&mut *db)
    .await?;
    let Some(Json(base)) = base else {
        return Err(ApiError::new(StatusCode::PRECONDITION_FAILED, "etag.expired")
            .detail("That ETag is unknown or older than 24 hours; read the doc again"));
    };
    if text.len() > MAX_BYTES {
        return Err(ApiError::rule("too_large").detail("A doc has at most 1 MB of Markdown"));
    }

    let mut live = HashMap::new();
    for row in store::live(db, owner).await? {
        live.insert(row.id, body_of(&row)?);
    }
    let plan = plan::plan(&base, text, &live)
        .map_err(|_| ApiError::rule("too_large").detail("The change is too large to merge; write it in smaller steps"))?;

    let mut skipped: Vec<(Uuid, &'static str)> = plan.gone.iter().map(|id| (*id, "block.gone")).collect();
    let mut inserted: HashMap<usize, Uuid> = HashMap::new();
    // blocks this write already changed: their version has moved on
    let mut touched = HashSet::new();
    let mut applied = 0;
    let placed = |after: Option<After>, inserted: &HashMap<usize, Uuid>| match after {
        Some(After::Block(id)) => Some(id),
        Some(After::New(n)) => inserted.get(&n).copied(),
        None => None,
    };
    for step in plan.steps {
        let (id, planned) = match &step {
            Step::Insert {
                new,
                after,
                kind,
                attrs,
                state,
            } => {
                let id = Uuid::new_v4();
                let message = json!({"type": "insert", "id": id, "parentId": null, "afterId": placed(*after, &inserted),
                    "blockType": kind, "attrs": attrs, "text": state.as_ref().map(|s| STANDARD.encode(s))});
                ops::structure_in(db, actor, owner, &message, None, now)
                    .await
                    .map_err(refused)?;
                inserted.insert(*new, id);
                touched.insert(id);
                applied += 1;
                continue;
            }
            Step::Text { id, .. } => (*id, None),
            Step::Move { id, version, .. } | Step::Attrs { id, version, .. } | Step::Delete { id, version, .. } => {
                (*id, Some(*version))
            }
        };
        let Some(row) = store::one(db, owner, id).await?.filter(|r| !r.deleted()) else {
            skipped.push((id, "block.gone"));
            continue;
        };
        // a change to the structure is refused when someone else changed the block's structure since the read
        if planned.is_some_and(|v| v != row.version && !touched.contains(&id)) {
            skipped.push((id, "version.conflict"));
            continue;
        }
        let message = match step {
            Step::Text { update, .. } => {
                ops::text_in(db, actor, owner, id, &update, None, now)
                    .await
                    .map_err(refused)?;
                applied += 1;
                continue;
            }
            Step::Attrs { kind, attrs, .. } => {
                let mut patch: Map<String, Value> = row.attributes().keys().map(|k| (k.clone(), Value::Null)).collect();
                patch.extend(attrs);
                patch.insert("type".into(), kind.into());
                json!({"type": "attrs", "id": id, "version": row.version, "patch": patch})
            }
            Step::Move { after, .. } => json!({"type": "move", "id": id, "version": row.version, "parentId": null,
                "afterId": placed(after, &inserted)}),
            Step::Delete { sv, .. } => {
                // typing the reader had not seen keeps the block
                let seen = sv.as_deref().and_then(|s| STANDARD.decode(s).ok()).unwrap_or_default();
                let newer = body_of(&row)?.newer_than(&seen);
                if newer.map_err(|_| ApiError::server("a stored state vector is unreadable"))? {
                    skipped.push((id, "version.conflict"));
                    continue;
                }
                json!({"type": "delete", "id": id, "version": row.version, "sv": sv})
            }
            Step::Insert { .. } => continue,
        };
        ops::structure_in(db, actor, owner, &message, None, now)
            .await
            .map_err(refused)?;
        touched.insert(id);
        applied += 1;
    }
    let (markdown, etag) = read_markdown(db, owner, now).await?;
    Ok(Written {
        markdown,
        etag,
        skipped,
        applied,
    })
}
