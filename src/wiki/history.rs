//! Versions and snapshots of a doc: save, list, read, compare and restore. A restore replaces the live blocks for
//! everyone at once and keeps what was there as "Before restore".
use super::commands::Change;
use super::doc::{self, Doc};
use super::{diff, mentions, owner};
use crate::api;
use crate::blocks;
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action, ProjectRef};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Value, json};
use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, Postgres};
use std::collections::HashMap;
use uuid::Uuid;

/// What a version is called.
pub struct Label<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub note: Option<&'a str>,
}

impl<'a> Label<'a> {
    /// A version the app keeps by itself.
    pub fn automatic(kind: &'a str, name: &'a str) -> Label<'a> {
        Label { kind, name, note: None }
    }
}

/// Stores the doc as it is now: its body, its title and who saved it.
pub async fn keep(db: &mut PgConnection, of: &Doc, key: &str, label: Label<'_>, by: &Actor, now: DateTime<Utc>) -> Result<Uuid> {
    let content = blocks::copy(db, &owner(of, key)).await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into doc_versions (id, project_id, doc_id, kind, name, note, title, content, created_by, created_via,
                                   created_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(of.project_id)
    .bind(of.id)
    .bind(label.kind)
    .bind(label.name)
    .bind(label.note)
    .bind(&of.title)
    .bind(content)
    .bind(by.user_id)
    .bind(doc::via(by))
    .bind(now)
    .execute(db)
    .await?;
    Ok(id)
}

/// The day's snapshot of a doc; at most one a day. Returns whether one was taken.
pub async fn snapshot(db: &mut PgConnection, of: &Doc, key: &str, day: NaiveDate, now: DateTime<Utc>) -> Result<bool> {
    let content = blocks::copy(db, &owner(of, key)).await?;
    let taken = sqlx::query(
        "insert into doc_snapshots (id, project_id, doc_id, day, title, content, created_at)
         values ($1, $2, $3, $4, $5, $6, $7) on conflict (doc_id, day) do nothing",
    )
    .bind(Uuid::new_v4())
    .bind(of.project_id)
    .bind(of.id)
    .bind(day)
    .bind(&of.title)
    .bind(content)
    .bind(now)
    .execute(db)
    .await?;
    Ok(taken.rows_affected() > 0)
}

#[derive(sqlx::FromRow)]
struct Version {
    id: Uuid,
    kind: String,
    name: String,
    note: Option<String>,
    title: String,
    created_by: Option<Uuid>,
    created_via: Option<String>,
    created_at: DateTime<Utc>,
}

/// The doc's versions, newest first; only one when `id` is given.
async fn versions(db: &mut PgConnection, of: &Doc, id: Option<Uuid>) -> Result<Vec<api::DocVersion>> {
    let rows: Vec<Version> = sqlx::query_as(
        "select id, kind, name, note, title, created_by, created_via, created_at from doc_versions
         where project_id = $1 and doc_id = $2 and ($3::uuid is null or id = $3) order by created_at desc, id desc",
    )
    .bind(of.project_id)
    .bind(of.id)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.created_by).collect();
    let people = users::briefs(db, &ids).await?;
    rows.into_iter()
        .map(|r| {
            Ok(api::DocVersion {
                id: r.id,
                kind: doc::parse(&r.kind)?,
                name: r.name,
                note: r.note,
                title: r.title,
                created_by: r.created_by.and_then(|id| people.get(&id).cloned()),
                created_via: r.created_via,
                created_at: r.created_at,
            })
        })
        .collect()
}

async fn version(db: &mut PgConnection, of: &Doc, id: Uuid) -> Result<api::DocVersion> {
    versions(db, of, Some(id)).await?.pop().ok_or_else(ApiError::not_found)
}

/// The stored body of a version or a snapshot of this doc.
async fn stored(db: &mut PgConnection, table: &str, of: &Doc, id: Uuid) -> Result<Value> {
    sqlx::query_scalar(&format!(
        "select content from {table} where project_id = $1 and doc_id = $2 and id = $3"
    ))
    .bind(of.project_id)
    .bind(of.id)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)
}

#[derive(sqlx::FromRow)]
struct Snapshot {
    id: Uuid,
    day: NaiveDate,
    title: String,
    created_at: DateTime<Utc>,
}

async fn snapshots(db: &mut PgConnection, of: &Doc, id: Option<Uuid>) -> Result<Vec<api::DocSnapshot>> {
    let rows: Vec<Snapshot> = sqlx::query_as(
        "select id, day, title, created_at from doc_snapshots
         where project_id = $1 and doc_id = $2 and ($3::uuid is null or id = $3) order by day desc",
    )
    .bind(of.project_id)
    .bind(of.id)
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| api::DocSnapshot {
            id: r.id,
            day: r.day,
            title: r.title,
            created_at: r.created_at,
        })
        .collect())
}

/// The doc, for someone who may do `action` in its project.
async fn read(
    state: &AppState,
    actor: &Actor,
    key: &str,
    name: &str,
    action: Action,
) -> Result<(PoolConnection<Postgres>, ProjectRef, Doc)> {
    let project = access::resolve(&state.pool, actor, key).await?;
    project.require(actor, action)?;
    let mut db = state.pool.acquire().await?;
    let found = doc::resolve(&mut db, project.id, name).await?;
    Ok((db, project, found))
}

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
) -> Result<Json<api::DocVersionList>> {
    let (mut db, _, found) = read(&state, &actor, &key, &name, Action::Read).await?;
    let items = versions(&mut db, &found, None).await?;
    Ok(Json(api::DocVersionList { items }))
}

pub async fn save(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    StrictJson(body): StrictJson<api::VersionCreate>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let found = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    let title = body.name.trim();
    if title.is_empty() {
        return Err(ApiError::rule("validation.required").detail("Name the version"));
    }
    if title.chars().count() > 200 {
        return Err(ApiError::rule("validation.too_long").detail("A version name has at most 200 characters"));
    }
    let note = body.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.chars().count() > 2000) {
        return Err(ApiError::rule("validation.too_long").detail("A note has at most 2,000 characters"));
    }
    let (key, now) = (change.project.key.clone(), change.now);
    let id = keep(
        &mut change.tx,
        &found,
        &key,
        Label {
            kind: "named",
            name: title,
            note,
        },
        &change.actor,
        now,
    )
    .await?;
    change.record("doc.version_saved", found.id, json!({"name": title})).await?;
    let saved = version(&mut change.tx, &found, id).await?;
    change.tx.commit().await?;
    let location = [(header::LOCATION, format!("versions/{id}"))];
    Ok((StatusCode::CREATED, location, Json(saved)).into_response())
}

pub async fn get(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name, id)): Path<(String, String, Uuid)>,
) -> Result<Json<api::DocVersionContent>> {
    let (mut db, _, found) = read(&state, &actor, &key, &name, Action::Read).await?;
    let version = version(&mut db, &found, id).await?;
    let markdown = blocks::markdown_of_copy(&stored(&mut db, "doc_versions", &found, id).await?)?;
    Ok(Json(api::DocVersionContent { version, markdown }))
}

/// One side of a compare: a version of the doc, or "live".
async fn side(db: &mut PgConnection, of: &Doc, key: &str, which: Option<&String>) -> Result<String> {
    let which = which
        .map(|w| w.trim())
        .filter(|w| !w.is_empty())
        .ok_or_else(|| ApiError::rule("validation.required").detail("Name both sides: a version ID or live"))?;
    if which == "live" {
        return blocks::markdown_of(db, &owner(of, key)).await;
    }
    let id = Uuid::parse_str(which).map_err(|_| ApiError::rule("validation.version").detail("A side is a version ID or live"))?;
    blocks::markdown_of_copy(&stored(db, "doc_versions", of, id).await?)
}

pub async fn compare(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<api::DocDiff>> {
    let (mut db, project, found) = read(&state, &actor, &key, &name, Action::Read).await?;
    let from = side(&mut db, &found, &project.key, query.get("from")).await?;
    let to = side(&mut db, &found, &project.key, query.get("to")).await?;
    Ok(Json(api::DocDiff {
        parts: diff::words(&from, &to),
    }))
}

pub async fn list_snapshots(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
) -> Result<Json<api::DocSnapshotList>> {
    let (mut db, _, found) = read(&state, &actor, &key, &name, Action::ManageContent).await?;
    let items = snapshots(&mut db, &found, None).await?;
    Ok(Json(api::DocSnapshotList { items }))
}

async fn one_snapshot(db: &mut PgConnection, of: &Doc, id: Uuid) -> Result<api::DocSnapshot> {
    snapshots(db, of, Some(id)).await?.pop().ok_or_else(ApiError::not_found)
}

pub async fn get_snapshot(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name, id)): Path<(String, String, Uuid)>,
) -> Result<Json<api::DocSnapshotContent>> {
    let (mut db, _, found) = read(&state, &actor, &key, &name, Action::ManageContent).await?;
    let snapshot = one_snapshot(&mut db, &found, id).await?;
    let markdown = blocks::markdown_of_copy(&stored(&mut db, "doc_snapshots", &found, id).await?)?;
    Ok(Json(api::DocSnapshotContent { snapshot, markdown }))
}

/// "Before restore" first, then the stored blocks replace the live ones; a restore is an edit.
async fn put_back(change: &mut Change, of: &Doc, content: &Value) -> Result<()> {
    let (key, by, now) = (change.project.key.clone(), change.actor.user_id, change.now);
    keep(
        &mut change.tx,
        of,
        &key,
        Label::automatic("before_restore", "Before restore"),
        &change.actor,
        now,
    )
    .await?;
    blocks::restore(&mut change.tx, &owner(of, &key), content, by, now).await?;
    let drafted = change.edit(of).await?;
    mentions::rebuild_doc(&mut change.tx, &owner(of, &key), now).await?;
    let after = change.reread(of.id).await?;
    doc::publish(&mut change.tx, &after, "doc.updated").await?;
    if drafted {
        doc::publish_status(&mut change.tx, &after, by).await?;
    }
    Ok(())
}

pub async fn restore(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name, id)): Path<(String, String, Uuid)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let found = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    let wanted = version(&mut change.tx, &found, id).await?;
    let content = stored(&mut change.tx, "doc_versions", &found, id).await?;
    put_back(&mut change, &found, &content).await?;
    let data = json!({"version": wanted.name, "versionId": id});
    change.record("doc.version_restored", found.id, data).await?;
    change.finish(found.id).await
}

pub async fn restore_snapshot(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name, id)): Path<(String, String, Uuid)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let found = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    let wanted = one_snapshot(&mut change.tx, &found, id).await?;
    let content = stored(&mut change.tx, "doc_snapshots", &found, id).await?;
    put_back(&mut change, &found, &content).await?;
    let data = json!({"day": wanted.day});
    change.record("doc.snapshot_restored", found.id, data).await?;
    change.finish(found.id).await
}
