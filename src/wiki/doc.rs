//! A doc row: how it is found, locked, announced, and shown to one caller. The body is in blocks; reading a doc never
//! loads it. The row is also the lock for changes to the doc's place and structure.
use super::{guard, slugs};
use crate::api::{self, CycleFields, DocCrumb, DocType};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json;
use crate::project::access::{Action, ProjectRef};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Doc {
    pub id: Uuid,
    pub project_id: Uuid,
    pub area: String,
    pub parent_id: Option<Uuid>,
    #[sqlx(rename = "type")]
    pub kind: String,
    pub subdoc_kind: Option<String>,
    pub number: Option<i32>,
    pub title: String,
    pub status: Option<String>,
    pub ratified_by: Option<Uuid>,
    pub ratified_at: Option<DateTime<Utc>>,
    pub drafted_by: Option<Uuid>,
    pub drafted_at: Option<DateTime<Utc>>,
    pub state: String,
    pub archived_at: Option<DateTime<Utc>>,
    pub archive_root: Option<Uuid>,
    pub deleted_at: Option<DateTime<Utc>>,
    pub delete_root: Option<Uuid>,
    pub version: i64,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_by: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
    pub updated_via: Option<String>,
    pub cycle_start: Option<chrono::NaiveDate>,
    pub cycle_end: Option<chrono::NaiveDate>,
    pub goal: Option<String>,
}

const SELECT: &str = "select id, project_id, area, parent_id, type, subdoc_kind, number, title, status, ratified_by,
    ratified_at, drafted_by, drafted_at, state, archived_at, archive_root, deleted_at, delete_root, version, created_by,
    created_at, updated_by, updated_at, updated_via, cycle_start, cycle_end, goal from docs";

pub fn parse<T: std::str::FromStr>(text: &str) -> Result<T> {
    text.parse().map_err(|_| ApiError::server(format!("unknown value {text}")))
}

impl Doc {
    pub fn doc_type(&self) -> Result<DocType> {
        parse(&self.kind)
    }

    pub fn archived(&self) -> bool {
        self.state == "archived"
    }

    pub fn deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// A fixed cycle sub-doc (all but the dailies) goes only with its cycle.
    pub fn fixed_subdoc(&self) -> bool {
        self.kind == "subdoc" && self.subdoc_kind.as_deref() != Some("daily")
    }
}

pub async fn by_id(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Option<Doc>> {
    Ok(sqlx::query_as(&format!("{SELECT} where project_id = $1 and id = $2"))
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?)
}

/// The row, locked until the transaction ends.
pub async fn lock(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Doc> {
    sqlx::query_as(&format!("{SELECT} where project_id = $1 and id = $2 for update"))
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// An id, a slug (current or old), or a title path from the root such as `Reliability/Self-serve ops/Runbooks`. A doc
/// in Trash is found too.
pub async fn find(db: &mut PgConnection, project: Uuid, name: &str) -> Result<Option<Doc>> {
    if let Ok(id) = Uuid::parse_str(name) {
        return by_id(db, project, id).await;
    }
    if !name.contains('/')
        && let Some((id, _)) = slugs::find(&mut *db, project, &name.to_lowercase()).await?
    {
        return by_id(db, project, id).await;
    }
    by_path(db, project, name).await
}

async fn by_path(db: &mut PgConnection, project: Uuid, path: &str) -> Result<Option<Doc>> {
    let mut at: Option<Uuid> = None;
    for part in path.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        at = sqlx::query_scalar(
            "select id from docs where project_id = $1 and parent_id is not distinct from $2 and deleted_at is null
             and title = $3 order by sort_key, id limit 1",
        )
        .bind(project)
        .bind(at)
        .bind(part)
        .fetch_optional(&mut *db)
        .await?;
        if at.is_none() {
            return Ok(None);
        }
    }
    match at {
        Some(id) => by_id(db, project, id).await,
        None => Ok(None),
    }
}

/// As [`find`], but a doc in Trash is not there.
pub async fn resolve(db: &mut PgConnection, project: Uuid, name: &str) -> Result<Doc> {
    find(db, project, name)
        .await?
        .filter(|d| !d.deleted())
        .ok_or_else(ApiError::not_found)
}

pub fn archived_error() -> ApiError {
    ApiError::conflict("doc.archived").detail("The doc is archived; unarchive it to make changes")
}

/// The doc locked for a change; archived docs are read-only.
pub async fn lock_editable(db: &mut PgConnection, project: Uuid, name: &str) -> Result<Doc> {
    let found = resolve(&mut *db, project, name).await?;
    let doc = lock(db, project, found.id).await?;
    if doc.deleted() {
        return Err(ApiError::not_found());
    }
    if doc.archived() {
        return Err(archived_error());
    }
    Ok(doc)
}

pub fn check_version(doc: &Doc, wanted: Option<i64>) -> Result<()> {
    match wanted {
        Some(v) if v != doc.version => {
            Err(json::stale().detail(format!("The doc changed since you read it (version {})", doc.version)))
        }
        _ => Ok(()),
    }
}

/// The token name when a change comes through a token.
pub fn via(actor: &Actor) -> Option<String> {
    actor.token.as_ref().map(|t| t.name.clone())
}

pub async fn publish(db: &mut PgConnection, doc: &Doc, kind: &str) -> Result<()> {
    let payload = json!({"id": doc.id, "parentId": doc.parent_id, "version": doc.version});
    events::publish(db, Some(doc.project_id), "doc", kind, payload).await?;
    Ok(())
}

pub async fn publish_status(db: &mut PgConnection, doc: &Doc, by: Option<Uuid>) -> Result<()> {
    let payload = json!({"id": doc.id, "status": doc.status, "by": by});
    events::publish(db, Some(doc.project_id), "doc", "doc.status", payload).await?;
    Ok(())
}

/// The gate whose owner ratifies a doc of this type: Gate 0 for pillars to plans, Gate 1 for cycles.
pub fn gate_for(of: DocType) -> i16 {
    if of == DocType::Cycle { 1 } else { 0 }
}

pub async fn gate_owner(db: &mut PgConnection, project: Uuid, gate: i16) -> Result<Option<Uuid>> {
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("select owner_user_id from gates where project_id = $1 and gate_no = $2")
            .bind(project)
            .bind(gate)
            .fetch_optional(db)
            .await?;
    Ok(owner.flatten())
}

/// The docs above this one, the root first.
async fn path(db: &mut PgConnection, doc: &Doc) -> Result<Vec<DocCrumb>> {
    let rows: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
        "with recursive up(id, parent_id, title, depth) as (
             select id, parent_id, title, 0 from docs where project_id = $1 and id = $2
             union all
             select p.id, p.parent_id, p.title, up.depth + 1 from docs p join up on p.id = up.parent_id
             where p.project_id = $1 and up.depth < 50)
         select up.id, up.title, s.slug::text from up left join doc_slugs s on s.doc_id = up.id and s.is_current
         where up.depth > 0 order by up.depth desc",
    )
    .bind(doc.project_id)
    .bind(doc.id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, slug)| DocCrumb {
            id,
            title,
            slug: slug.unwrap_or_default(),
        })
        .collect())
}

/// The doc as this caller's page needs it.
pub async fn view(db: &mut PgConnection, actor: &Actor, project: &ProjectRef, doc: &Doc) -> Result<api::Doc> {
    let open = !doc.archived() && !doc.deleted();
    let can_edit = open && project.require(actor, Action::EditContent).is_ok();
    let doc_type = doc.doc_type()?;
    let mut can_ratify = false;
    if can_edit && guard::has_status(doc_type) && doc.status.as_deref() == Some("draft") && actor.user_id.is_some() {
        can_ratify = gate_owner(&mut *db, project.id, gate_for(doc_type)).await? == actor.user_id;
    }
    let people: Vec<Uuid> = [doc.created_by, doc.updated_by, doc.ratified_by, doc.drafted_by]
        .into_iter()
        .flatten()
        .collect();
    let people = users::briefs(&mut *db, &people).await?;
    let person = |id: Option<Uuid>| id.and_then(|id| people.get(&id).cloned());
    let slug = slugs::current(&mut *db, doc.id).await?.unwrap_or_default();
    Ok(api::Doc {
        id: doc.id,
        parent_id: doc.parent_id,
        area: parse(&doc.area)?,
        type_: doc_type,
        subdoc_kind: doc.subdoc_kind.as_deref().map(parse).transpose()?,
        number: doc.number.map(i64::from),
        title: doc.title.clone(),
        slug,
        status: doc.status.as_deref().map(parse).transpose()?,
        state: parse(if doc.deleted() { "deleted" } else { &doc.state })?,
        version: doc.version,
        path: path(db, doc).await?,
        owner: person(doc.created_by),
        created_at: doc.created_at,
        updated_at: doc.updated_at,
        last_editor: person(doc.updated_by),
        last_edit_via: doc.updated_via.clone(),
        ratified_by: person(doc.ratified_by),
        ratified_at: doc.ratified_at,
        drafted_by: person(doc.drafted_by),
        drafted_at: doc.drafted_at,
        cycle: (doc_type == DocType::Cycle).then(|| CycleFields {
            start: doc.cycle_start,
            end: doc.cycle_end,
            goal: doc.goal.clone(),
        }),
        archived_at: doc.archived_at,
        deleted_at: doc.deleted_at,
        can_edit,
        can_manage: Some(project.require(actor, Action::ManageContent).is_ok()),
        can_ratify: Some(can_ratify),
    })
}

/// The view with its `ETag`.
pub fn respond(view: api::Doc) -> Response {
    ([json::etag(view.version)], axum::Json(view)).into_response()
}

/// `{"from": .., "to": ..}`, for audit data.
pub fn change(from: impl Into<Value>, to: impl Into<Value>) -> Value {
    json!({"from": from.into(), "to": to.into()})
}
