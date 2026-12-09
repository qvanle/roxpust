//! What a doc says about its body (a story's description answers in `task::description`): who may read and change it, and what a change to it does to the doc.
use super::{doc, mentions};
use crate::blocks::{Owner, OwnerKind};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::project::access::{self, Action};
use crate::task::description as story;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

/// Who last edited is stamped at most this often while someone types.
const STAMP_EVERY: Duration = Duration::seconds(30);

/// The status before and after, the version and the parent.
type Stamped = (Option<String>, Option<String>, i64, Option<Uuid>);

pub struct Opened {
    pub owner: Owner,
    pub can_edit: bool,
    pub title: String,
}

/// The doc by id, for a caller who may read it.
pub async fn open(db: &mut PgConnection, actor: &Actor, key: &str, id: Uuid) -> Result<Opened> {
    let project = access::resolve(&mut *db, actor, key).await?;
    project.require(actor, Action::Read)?;
    let found = doc::by_id(db, project.id, id)
        .await?
        .filter(|d| !d.deleted())
        .ok_or_else(ApiError::not_found)?;
    Ok(Opened {
        can_edit: !found.archived() && project.require(actor, Action::EditContent).is_ok(),
        owner: Owner::doc(project.id, project.key, found.id),
        title: found.title,
    })
}

/// Whether the caller may still change the body.
pub async fn can_edit(db: &mut PgConnection, actor: &Actor, owner: &Owner) -> Result<bool> {
    if owner.kind == OwnerKind::Story {
        return story::can_edit(db, actor, owner).await;
    }
    match open(db, actor, &owner.key, owner.id).await {
        Ok(opened) => Ok(opened.can_edit),
        Err(e) if e.status.is_client_error() => Ok(false),
        Err(e) => Err(e),
    }
}

/// Locks the doc for a change to the structure of its body; the lock holds until the transaction ends.
pub async fn lock_for_edit(db: &mut PgConnection, actor: &Actor, owner: &Owner) -> Result<()> {
    if owner.kind == OwnerKind::Story {
        return story::lock_for_edit(db, actor, owner).await;
    }
    let project = access::resolve(&mut *db, actor, &owner.key).await?;
    let found = doc::lock(&mut *db, owner.project, owner.id).await?;
    if found.deleted() {
        return Err(ApiError::not_found());
    }
    project.require(actor, Action::EditContent)?;
    if found.archived() {
        return Err(doc::archived_error());
    }
    Ok(())
}

/// The body changed: the doc remembers who did it, and a ratified doc goes back to Draft.
pub async fn changed(db: &mut PgConnection, owner: &Owner, by: &Actor, now: DateTime<Utc>) -> Result<()> {
    if owner.kind == OwnerKind::Story {
        return story::changed(db, owner, by, now).await;
    }
    let stamped: Option<Stamped> = sqlx::query_as(
        "update docs set updated_at = $3, updated_by = $4, updated_via = $5,
             drafted_by = case when status = 'ratified' then $4 else drafted_by end,
             drafted_at = case when status = 'ratified' then $3 else drafted_at end,
             ratified_by = case when status = 'ratified' then null else ratified_by end,
             ratified_at = case when status = 'ratified' then null else ratified_at end,
             version = version + case when status = 'ratified' then 1 else 0 end,
             status = case when status = 'ratified' then 'draft' else status end
         where project_id = $1 and id = $2 and (status = 'ratified' or updated_by is distinct from $4
             or updated_via is distinct from $5 or updated_at < $6)
         returning (select o.status from docs o where o.id = docs.id), status, version, parent_id",
    )
    .bind(owner.project)
    .bind(owner.id)
    .bind(now)
    .bind(by.user_id)
    .bind(doc::via(by))
    .bind(now - STAMP_EVERY)
    .fetch_optional(&mut *db)
    .await?;
    let Some((was, status, version, parent)) = stamped else {
        return Ok(());
    };
    let payload = json!({"id": owner.id, "parentId": parent, "version": version});
    events::publish(db, Some(owner.project), "doc", "doc.updated", payload).await?;
    if was.as_deref() == Some("ratified") {
        let payload = json!({"id": owner.id, "status": status, "by": by.user_id});
        events::publish(db, Some(owner.project), "doc", "doc.status", payload).await?;
    }
    Ok(())
}

/// The body was compacted, so what it says has settled: its mentions are rebuilt.
pub async fn saved(db: &mut PgConnection, owner: &Owner, now: DateTime<Utc>) -> Result<()> {
    match owner.kind {
        OwnerKind::Doc => mentions::rebuild_doc(db, owner, now).await,
        OwnerKind::Story => mentions::rebuild_story(db, owner, now).await,
    }
}
