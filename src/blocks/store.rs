//! The block rows. Text is appended without a lock; every change to the structure happens under the owner's row lock.
use super::Owner;
use super::yjs::Stored;
use crate::platform::access::Actor;
use crate::platform::error::Result;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Row {
    pub id: Uuid,
    pub parent_block_id: Option<Uuid>,
    pub sort_key: String,
    #[sqlx(rename = "type")]
    pub kind: String,
    pub attrs: Value,
    pub ytext: Option<Vec<u8>>,
    pub updates: Vec<Vec<u8>>,
    pub version: i64,
    pub deleted_at: Option<DateTime<Utc>>,
    pub deleted_by: Option<Uuid>,
    pub merged_into: Option<Uuid>,
    pub merged_pos: Option<Vec<u8>>,
}

impl Row {
    pub fn deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn attributes(&self) -> Map<String, Value> {
        self.attrs.as_object().cloned().unwrap_or_default()
    }

    pub fn stored(&self) -> Stored {
        Stored {
            state: self.ytext.clone(),
            updates: self.updates.clone(),
        }
    }

    /// The block's shape, as editors get it; its text travels apart.
    pub fn meta(&self) -> Value {
        let mut meta = json!({
            "id": self.id,
            "parentId": self.parent_block_id,
            "sortKey": self.sort_key,
            "type": self.kind,
            "attrs": self.attrs,
            "version": self.version,
        });
        if self.deleted() {
            meta["deleted"] = true.into();
        }
        if let Some(into) = self.merged_into {
            meta["mergedInto"] = json!(into);
        }
        meta
    }
}

const SELECT: &str = "select id, parent_block_id, sort_key, type, attrs, ytext,
    array(select u.update from block_updates u where u.block_id = blocks.id order by u.seq) as updates,
    version, deleted_at, deleted_by, merged_into, merged_pos from blocks";

pub async fn all(db: &mut PgConnection, owner: &Owner) -> Result<Vec<Row>> {
    Ok(sqlx::query_as(&format!(
        "{SELECT} where project_id = $1 and owner_id = $2 order by sort_key, id"
    ))
    .bind(owner.project)
    .bind(owner.id)
    .fetch_all(db)
    .await?)
}

pub async fn live(db: &mut PgConnection, owner: &Owner) -> Result<Vec<Row>> {
    Ok(sqlx::query_as(&format!(
        "{SELECT} where project_id = $1 and owner_id = $2 and deleted_at is null order by sort_key, id"
    ))
    .bind(owner.project)
    .bind(owner.id)
    .fetch_all(db)
    .await?)
}

pub async fn one(db: &mut PgConnection, owner: &Owner, id: Uuid) -> Result<Option<Row>> {
    Ok(
        sqlx::query_as(&format!("{SELECT} where project_id = $1 and owner_id = $2 and id = $3"))
            .bind(owner.project)
            .bind(owner.id)
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

/// Whether any doc anywhere already has a block with this id.
pub async fn taken(db: &mut PgConnection, id: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar("select exists(select 1 from blocks where id = $1)")
        .bind(id)
        .fetch_one(db)
        .await?)
}

/// Holds the row until the transaction ends. Text appends still go through.
pub async fn lock(db: &mut PgConnection, id: Uuid) -> Result<()> {
    sqlx::query("select 1 from blocks where id = $1 for no key update")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn count_live(db: &mut PgConnection, owner: &Owner) -> Result<i64> {
    Ok(
        sqlx::query_scalar("select count(*) from blocks where project_id = $1 and owner_id = $2 and deleted_at is null")
            .bind(owner.project)
            .bind(owner.id)
            .fetch_one(db)
            .await?,
    )
}

pub struct New<'a> {
    pub id: Uuid,
    pub parent: Option<Uuid>,
    pub sort_key: &'a str,
    pub kind: &'a str,
    pub attrs: Value,
    pub ytext: Option<&'a [u8]>,
    pub plain: &'a str,
}

pub async fn insert(db: &mut PgConnection, owner: &Owner, block: New<'_>, now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "insert into blocks (id, project_id, owner_type, owner_id, parent_block_id, sort_key, type, attrs, ytext,
                             plain_text, created_at, updated_at)
         values ($1, $2, $11, $3, $4, $5, $6, $7, $8, $9, $10, $10)",
    )
    .bind(block.id)
    .bind(owner.project)
    .bind(owner.id)
    .bind(block.parent)
    .bind(block.sort_key)
    .bind(block.kind)
    .bind(block.attrs)
    .bind(block.ytext)
    .bind(block.plain)
    .bind(now)
    .bind(owner.kind.as_str())
    .execute(db)
    .await?;
    Ok(())
}

/// A new place, type or attributes, and with them a new version.
pub async fn restructure(db: &mut PgConnection, row: &Row, now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "update blocks set parent_block_id = $2, sort_key = $3, type = $4, attrs = $5, version = version + 1,
             updated_at = $6 where id = $1",
    )
    .bind(row.id)
    .bind(row.parent_block_id)
    .bind(&row.sort_key)
    .bind(&row.kind)
    .bind(&row.attrs)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn mark_deleted(db: &mut PgConnection, ids: &[Uuid], by: Option<Uuid>, now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "update blocks set deleted_at = $2, deleted_by = $3, version = version + 1, updated_at = $2
         where id = any($1)",
    )
    .bind(ids)
    .bind(now)
    .bind(by)
    .execute(db)
    .await?;
    Ok(())
}

/// Deleted, but its text lives on in another block from `at`.
pub async fn mark_joined(
    db: &mut PgConnection,
    id: Uuid,
    into: Uuid,
    at: &[u8],
    by: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(
        "update blocks set deleted_at = $2, deleted_by = $3, merged_into = $4, merged_pos = $5, version = version + 1,
             updated_at = $2 where id = $1",
    )
    .bind(id)
    .bind(now)
    .bind(by)
    .bind(into)
    .bind(at)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn undelete(db: &mut PgConnection, ids: &[Uuid], now: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "update blocks set deleted_at = null, deleted_by = null, merged_into = null, merged_pos = null,
             version = version + 1, updated_at = $2 where id = any($1)",
    )
    .bind(ids)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn bump(db: &mut PgConnection, id: Uuid, now: DateTime<Utc>) -> Result<()> {
    sqlx::query("update blocks set version = version + 1, updated_at = $2 where id = $1")
        .bind(id)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn append(
    db: &mut PgConnection,
    owner: &Owner,
    id: Uuid,
    update: &[u8],
    actor: Option<&Actor>,
    now: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(
        "insert into block_updates (project_id, block_id, update, actor_user_id, token_id, at)
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(owner.project)
    .bind(id)
    .bind(update)
    .bind(actor.and_then(|a| a.user_id))
    .bind(actor.and_then(|a| a.token.as_ref().map(|t| t.id)))
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_plain(db: &mut PgConnection, id: Uuid, plain: &str) -> Result<()> {
    sqlx::query("update blocks set plain_text = $2 where id = $1")
        .bind(id)
        .bind(plain)
        .execute(db)
        .await?;
    Ok(())
}

/// Folds exactly the updates numbered `folded` into the block's state. An update that committed after they were
/// read, whatever its number, stays for the next round.
pub async fn compacted(db: &mut PgConnection, id: Uuid, state: &[u8], plain: &str, folded: &[i64]) -> Result<()> {
    sqlx::query(
        "update blocks set ytext = $2, plain_text = $3, updated_at = greatest(updated_at,
             (select max(at) from block_updates where block_id = $1 and seq = any($4)))
         where id = $1",
    )
    .bind(id)
    .bind(state)
    .bind(plain)
    .bind(folded)
    .execute(&mut *db)
    .await?;
    sqlx::query("delete from block_updates where block_id = $1 and seq = any($2)")
        .bind(id)
        .bind(folded)
        .execute(db)
        .await?;
    Ok(())
}

/// Everything the doc's body left behind, when the doc is erased.
pub async fn purge(db: &mut PgConnection, project: Uuid, docs: &[Uuid]) -> Result<()> {
    sqlx::query("delete from blocks where project_id = $1 and owner_id = any($2)")
        .bind(project)
        .bind(docs)
        .execute(&mut *db)
        .await?;
    sqlx::query("delete from content_etags where project_id = $1 and owner_id = any($2)")
        .bind(project)
        .bind(docs)
        .execute(db)
        .await?;
    Ok(())
}
