//! A body as one stored value, for versions and snapshots, and back again.
use super::{Owner, markdown, store, yjs};
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::sort_keys;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

fn unreadable(what: impl std::fmt::Display) -> ApiError {
    ApiError::server(format!("{what} has unreadable text"))
}

/// The live blocks as they are now, pending updates folded in.
pub async fn copy(db: &mut PgConnection, owner: &Owner) -> Result<Value> {
    let mut blocks = Vec::new();
    for row in store::live(db, owner).await? {
        let stored = row.stored();
        let (state, plain) = if stored.is_empty() {
            (None, String::new())
        } else {
            let body = yjs::Body::load(&stored).map_err(|_| unreadable(row.id))?;
            (Some(STANDARD.encode(body.state())), body.plain())
        };
        blocks.push(json!({"type": row.kind, "attrs": row.attrs, "state": state, "plain": plain}));
    }
    Ok(json!({"blocks": blocks}))
}

struct Copied<'a> {
    kind: &'a str,
    attrs: Map<String, Value>,
    state: Option<Vec<u8>>,
    plain: &'a str,
}

fn read(copy: &Value) -> Result<Vec<Copied<'_>>> {
    copy["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|block| {
            let state = block["state"].as_str().map(|s| STANDARD.decode(s)).transpose();
            Ok(Copied {
                kind: block["type"].as_str().ok_or_else(|| unreadable("a stored block"))?,
                attrs: block["attrs"].as_object().cloned().unwrap_or_default(),
                state: state.map_err(|_| unreadable("a stored block"))?,
                plain: block["plain"].as_str().unwrap_or(""),
            })
        })
        .collect()
}

/// A stored copy as Markdown.
pub fn markdown_of_copy(copy: &Value) -> Result<String> {
    let mut blocks = Vec::new();
    for block in read(copy)? {
        let text = match &block.state {
            Some(state) if markdown::has_text(block.kind) => {
                let stored = yjs::Stored {
                    state: Some(state.clone()),
                    updates: vec![],
                };
                yjs::Body::load(&stored).map_err(|_| unreadable("a stored block"))?.delta()
            }
            _ => vec![],
        };
        blocks.push(markdown::Block {
            kind: block.kind.to_string(),
            attrs: block.attrs,
            text,
        });
    }
    Ok(markdown::render_markdown(&blocks))
}

/// Replaces the live blocks with fresh ones made from the copy. Open editors are told to load again, as their Yjs
/// history no longer matches.
pub async fn restore(db: &mut PgConnection, owner: &Owner, copy: &Value, by: Option<Uuid>, now: DateTime<Utc>) -> Result<()> {
    let gone: Vec<Uuid> = store::live(db, owner).await?.into_iter().map(|r| r.id).collect();
    store::mark_deleted(db, &gone, by, now).await?;
    let mut key: Option<String> = None;
    for block in read(copy)? {
        let sort_key = sort_keys::between(key.as_deref(), None);
        let new = store::New {
            id: Uuid::new_v4(),
            parent: None,
            sort_key: &sort_key,
            kind: block.kind,
            attrs: block.attrs.into(),
            ytext: block.state.as_deref(),
            plain: block.plain,
        };
        store::insert(db, owner, new, now).await?;
        key = Some(sort_key);
    }
    let payload = json!({"owner": owner.id, "by": by});
    events::publish(db, Some(owner.project), "blocks", "reset", payload).await?;
    Ok(())
}

/// The docs of a project whose body changed since then.
pub async fn changed_since(db: &mut PgConnection, project: Uuid, since: DateTime<Utc>) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "select distinct b.owner_id from blocks b
         where b.project_id = $1 and b.owner_type = 'doc' and (b.updated_at >= $2 or exists (
             select 1 from block_updates u where u.block_id = b.id and u.at >= $2))",
    )
    .bind(project)
    .bind(since)
    .fetch_all(db)
    .await?)
}
