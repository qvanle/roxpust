//! The body of a doc: block rows whose text is a small Yjs document each, edited live over a socket.
pub mod compaction;
mod content;
mod copies;
pub mod markdown;
mod ops;
mod plan;
mod reads;
mod store;
pub mod sync;
mod yjs;

use crate::platform::error::{ApiError, Result};
use crate::platform::sort_keys;
use chrono::{DateTime, Utc};
pub use content::{Written, read_markdown, write_markdown};
pub use copies::{changed_since, copy, markdown_of_copy, restore};
pub use reads::{Anchor, detached, is_live, mentions};
use sqlx::PgConnection;
pub use store::purge;
use uuid::Uuid;

/// What a body belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    Doc,
    Story,
}

impl OwnerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OwnerKind::Doc => "doc",
            OwnerKind::Story => "story",
        }
    }
}

/// Whose body: one doc or one story of one project.
#[derive(Clone, Debug)]
pub struct Owner {
    pub project: Uuid,
    pub key: String,
    pub kind: OwnerKind,
    pub id: Uuid,
}

impl Owner {
    pub fn doc(project: Uuid, key: impl Into<String>, id: Uuid) -> Owner {
        Owner {
            project,
            key: key.into(),
            kind: OwnerKind::Doc,
            id,
        }
    }

    pub fn story(project: Uuid, key: impl Into<String>, id: Uuid) -> Owner {
        Owner {
            project,
            key: key.into(),
            kind: OwnerKind::Story,
            id,
        }
    }
}

/// Adds the Markdown as blocks after what is there.
pub async fn append_markdown(db: &mut PgConnection, owner: &Owner, text: &str, now: DateTime<Utc>) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let mut key = store::live(db, owner).await?.pop().map(|r| r.sort_key);
    for block in markdown::parse_markdown(text) {
        let sort_key = sort_keys::between(key.as_deref(), None);
        let state = markdown::has_text(&block.kind).then(|| yjs::Body::from_delta(&block.text).state());
        let new = store::New {
            id: Uuid::new_v4(),
            parent: None,
            sort_key: &sort_key,
            kind: &block.kind,
            attrs: block.attrs.into(),
            ytext: state.as_deref(),
            plain: &markdown::plain_text(&block.text),
        };
        store::insert(db, owner, new, now).await?;
        key = Some(sort_key);
    }
    Ok(())
}

/// The body as Markdown.
pub async fn markdown_of(db: &mut PgConnection, owner: &Owner) -> Result<String> {
    let blocks = blocks_of(&store::live(db, owner).await?)?;
    Ok(markdown::render_markdown(&blocks))
}

fn body_of(row: &store::Row) -> Result<yjs::Body> {
    yjs::Body::load(&row.stored()).map_err(|_| ApiError::server(format!("block {} has unreadable text", row.id)))
}

/// The rows as the Markdown code sees them.
fn blocks_of(rows: &[store::Row]) -> Result<Vec<markdown::Block>> {
    rows.iter()
        .map(|row| {
            let text = if markdown::has_text(&row.kind) && !row.stored().is_empty() {
                body_of(row)?.delta()
            } else {
                vec![]
            };
            Ok(markdown::Block {
                attrs: row.attributes(),
                kind: row.kind.clone(),
                text,
            })
        })
        .collect()
}
