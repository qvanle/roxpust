//! Archive and Trash. A doc goes with every doc under it, and each remembers the doc the action started from, so
//! bringing that one back brings the same set. A doc archived or deleted earlier on its own keeps its own root.
use super::commands::Change;
use super::{doc, guard};
use crate::api::{BinItem, BinItemKind, BinList};
use crate::blocks;
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// Trash keeps a doc this long.
pub const PURGE_AFTER: Duration = Duration::days(7);

pub async fn archive(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.id;
    let found = doc::lock_editable(&mut change.tx, project, &name).await?;
    if found.fixed_subdoc() {
        return Err(guard::fixed_subdoc(
            "Fixed cycle sub-docs go with their cycle and cannot be archived on their own",
        ));
    }
    let tree = super::subtree(&mut change.tx, project, found.id).await?;
    crate::task::sprints::guard(&mut change.tx, project, &tree, "archive").await?;
    let taken = sqlx::query(
        "update docs set state = 'archived', archive_root = $1, archived_by = $2, archived_at = $3,
             version = version + case when id = $1 then 1 else 0 end
         where project_id = $4 and id = any($5) and state = 'active' and deleted_at is null",
    )
    .bind(found.id)
    .bind(change.actor.user_id)
    .bind(change.now)
    .bind(project)
    .bind(&tree)
    .execute(&mut *change.tx)
    .await?
    .rows_affected();
    let data = json!({"title": found.title, "children": taken.saturating_sub(1)});
    change.record("doc.archived", found.id, data).await?;
    let archived = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &archived, "doc.archived").await?;
    change.finish(found.id).await
}

pub async fn unarchive(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.id;
    let found = doc::resolve(&mut change.tx, project, &name).await?;
    let found = doc::lock(&mut change.tx, project, found.id).await?;
    if !found.archived() {
        return change.finish(found.id).await;
    }
    if let Some(root) = found.archive_root.filter(|root| *root != found.id) {
        let title = doc::by_id(&mut change.tx, project, root)
            .await?
            .map_or_else(|| "its parent".to_string(), |d| d.title);
        return Err(
            ApiError::conflict("doc.not_archive_root").detail(format!("It was archived with \"{title}\"; unarchive that doc"))
        );
    }
    if let Some(parent) = found.parent_id
        && doc::by_id(&mut change.tx, project, parent)
            .await?
            .is_some_and(|p| p.archived())
    {
        return Err(ApiError::conflict("doc.parent_archived").detail("Its parent is archived; unarchive the parent first"));
    }
    let back = sqlx::query(
        "update docs set state = 'active', archive_root = null, archived_by = null, archived_at = null,
             version = version + case when id = $2 then 1 else 0 end
         where project_id = $1 and archive_root = $2",
    )
    .bind(project)
    .bind(found.id)
    .execute(&mut *change.tx)
    .await?
    .rows_affected();
    let data = json!({"title": found.title, "children": back.saturating_sub(1)});
    change.record("doc.unarchived", found.id, data).await?;
    let unarchived = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &unarchived, "doc.unarchived").await?;
    change.finish(found.id).await
}

/// To Trash, with everything under it.
pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.id;
    let found = doc::resolve(&mut change.tx, project, &name).await?;
    let found = doc::lock(&mut change.tx, project, found.id).await?;
    if found.deleted() {
        return Err(ApiError::not_found());
    }
    if found.fixed_subdoc() {
        return Err(guard::fixed_subdoc(
            "Fixed cycle sub-docs go with their cycle and cannot be deleted on their own",
        ));
    }
    let tree = super::subtree(&mut change.tx, project, found.id).await?;
    crate::task::sprints::guard(&mut change.tx, project, &tree, "delete").await?;
    let taken = sqlx::query(
        "update docs set delete_root = $1, deleted_by = $2, deleted_at = $3,
             version = version + case when id = $1 then 1 else 0 end
         where project_id = $4 and id = any($5) and deleted_at is null",
    )
    .bind(found.id)
    .bind(change.actor.user_id)
    .bind(change.now)
    .bind(project)
    .bind(&tree)
    .execute(&mut *change.tx)
    .await?
    .rows_affected();
    let data = json!({"title": found.title, "children": taken.saturating_sub(1)});
    change.record("doc.deleted", found.id, data).await?;
    let deleted = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &deleted, "doc.deleted").await?;
    change.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    title: String,
    slug: Option<String>,
    at: DateTime<Utc>,
    by: Option<Uuid>,
    children: i64,
}

/// The docs an archive or a delete started from, newest first.
async fn items(db: &PgPool, project: Uuid, trash: bool) -> Result<BinList> {
    let (root, at, by, extra) = if trash {
        ("delete_root", "deleted_at", "deleted_by", "")
    } else {
        ("archive_root", "archived_at", "archived_by", "and d.deleted_at is null")
    };
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select d.id, d.title, s.slug::text as slug, d.{at} as at, d.{by} as by,
                (select count(*) from docs c where c.project_id = d.project_id and c.{root} = d.id and c.id <> d.id)
                    as children
         from docs d left join doc_slugs s on s.doc_id = d.id and s.is_current
         where d.project_id = $1 and d.{root} = d.id {extra} order by d.{at} desc, d.id"
    ))
    .bind(project)
    .fetch_all(db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.by).collect();
    let people = users::briefs(db, &ids).await?;
    Ok(BinList {
        items: rows
            .into_iter()
            .map(|r| BinItem {
                id: r.id,
                kind: BinItemKind::Doc,
                title: r.title,
                slug: r.slug,
                ref_: None,
                at: r.at,
                by: r.by.and_then(|id| people.get(&id).cloned()),
                children: r.children,
                purge_at: trash.then(|| r.at + PURGE_AFTER),
            })
            .collect(),
    })
}

pub async fn archived(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<BinList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    Ok(Json(items(&state.pool, found.id, false).await?))
}

pub async fn trash(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<BinList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageContent)?;
    let mut list = items(&state.pool, found.id, true).await?;
    let mut db = state.pool.acquire().await?;
    list.items
        .extend(crate::task::trash::items(&mut db, found.id, &found.key).await?);
    list.items.sort_by_key(|i| std::cmp::Reverse(i.at));
    Ok(Json(list))
}

pub async fn restore(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let project = change.project.id;
    let found = doc::lock(&mut change.tx, project, id).await?;
    if !found.deleted() || found.delete_root != Some(found.id) {
        return Err(ApiError::not_found());
    }
    if let Some(parent) = found.parent_id
        && doc::by_id(&mut change.tx, project, parent)
            .await?
            .is_some_and(|p| p.deleted())
    {
        return Err(ApiError::conflict("trash.parent_deleted").detail("Its parent is in Trash too; restore the parent first"));
    }
    let back = sqlx::query(
        "update docs set delete_root = null, deleted_by = null, deleted_at = null,
             version = version + case when id = $2 then 1 else 0 end
         where project_id = $1 and delete_root = $2",
    )
    .bind(project)
    .bind(found.id)
    .execute(&mut *change.tx)
    .await?
    .rows_affected();
    let data = json!({"title": found.title, "children": back.saturating_sub(1)});
    change.record("doc.restored", found.id, data).await?;
    let restored = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &restored, "doc.restored").await?;
    change.finish(found.id).await
}

/// Erases a doc in Trash and everything under it, and returns how many docs went. With `deleted_before`, only while it
/// has been in Trash since before then: the row is locked and checked again, so a restore that lands first wins.
pub async fn purge(
    db: &mut PgConnection,
    project: Uuid,
    root: Uuid,
    deleted_before: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<u64> {
    let still: Option<Uuid> = sqlx::query_scalar(
        "select id from docs where project_id = $1 and id = $2 and delete_root = id
         and ($3::timestamptz is null or deleted_at <= $3) for update",
    )
    .bind(project)
    .bind(root)
    .bind(deleted_before)
    .fetch_optional(&mut *db)
    .await?;
    if still.is_none() {
        return Ok(0);
    }
    let tree = super::subtree(&mut *db, project, root).await?;
    let gone: Vec<Uuid> =
        sqlx::query_scalar("delete from docs where project_id = $1 and id = any($2) and deleted_at is not null returning id")
            .bind(project)
            .bind(&tree)
            .fetch_all(&mut *db)
            .await?;
    blocks::purge(db, project, &gone).await?;
    crate::files::orphan_all(db, project, "doc", &gone, now).await?;
    sqlx::query(
        "delete from mentions where project_id = $1 and (source_type = 'doc' and source_id = any($2)
             or source_type = 'comment' and source_id in (
                 select c.id from comments c join comment_threads t on t.id = c.thread_id
                 where t.project_id = $1 and t.target_type = 'doc' and t.target_id = any($2)))",
    )
    .bind(project)
    .bind(&gone)
    .execute(&mut *db)
    .await?;
    sqlx::query("delete from comment_threads where project_id = $1 and target_type = 'doc' and target_id = any($2)")
        .bind(project)
        .bind(&gone)
        .execute(&mut *db)
        .await?;
    Ok(gone.len() as u64)
}

pub async fn empty(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
) -> Result<StatusCode> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageContent)?;
    let mut tx = state.pool.begin().await?;
    let roots: Vec<Uuid> = sqlx::query_scalar("select id from docs where project_id = $1 and delete_root = id")
        .bind(found.id)
        .fetch_all(&mut *tx)
        .await?;
    let mut docs = 0;
    for root in roots {
        docs += purge(&mut tx, found.id, root, None, state.clock.now()).await?;
    }
    crate::task::trash::empty(&mut tx, found.id, &actor, state.clock.now()).await?;
    audit::Entry::new(Some(&actor), "trash.emptied")
        .project(found.id)
        .data(json!({"docs": docs}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    if docs > 0 {
        events::publish(&mut tx, Some(found.id), "doc", "doc.purged", json!({"count": docs})).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
