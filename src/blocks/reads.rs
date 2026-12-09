//! What others ask about a body: whom it mentions, and whether commented text is still there.
use super::{Owner, store, yjs};
use crate::platform::error::{ApiError, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use sqlx::PgConnection;
use uuid::Uuid;

/// Commented text: a block and the Yjs relative positions (base64) of its start and end.
pub struct Anchor<'a> {
    pub block: Uuid,
    pub start: &'a str,
    pub end: &'a str,
}

/// The kind and id of every mention in the live text.
pub async fn mentions(db: &mut PgConnection, owner: &Owner) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    for row in store::live(db, owner).await? {
        if row.stored().is_empty() {
            continue;
        }
        let body =
            yjs::Body::load(&row.stored()).map_err(|_| ApiError::server(format!("block {} has unreadable text", row.id)))?;
        for op in body.delta() {
            let mention = &op.insert["mention"];
            if let (Some(kind), Some(id)) = (mention["kind"].as_str(), mention["id"].as_str()) {
                found.push((kind.to_string(), id.to_string()));
            }
        }
    }
    Ok(found)
}

pub async fn is_live(db: &mut PgConnection, owner: &Owner, block: Uuid) -> Result<bool> {
    Ok(store::one(db, owner, block).await?.is_some_and(|row| !row.deleted()))
}

/// For each anchor, whether the text it was on has gone: its block, or every character between the two positions.
pub async fn detached(db: &mut PgConnection, owner: &Owner, anchors: &[Anchor<'_>]) -> Result<Vec<bool>> {
    if anchors.is_empty() {
        return Ok(vec![]);
    }
    let rows = store::live(db, owner).await?;
    Ok(anchors
        .iter()
        .map(|anchor| {
            let held = || {
                let row = rows.iter().find(|r| r.id == anchor.block)?;
                let body = yjs::Body::load(&row.stored()).ok()?;
                let start = STANDARD.decode(anchor.start).ok()?;
                let end = STANDARD.decode(anchor.end).ok()?;
                body.holds(&start, &end).then_some(())
            };
            held().is_none()
        })
        .collect())
}
