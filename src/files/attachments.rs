//! The attachments table and its endpoints. An upload is a pending row with a signed PUT URL; completing it checks
//! storage has the object and makes the row ready. Only ready rows are listed or served. A detached file stays readable
//! for its 30 days, so undo and old versions keep working, then the Orphan files job erases it (FR-2.7.10).
use super::storage::{self, Storage};
use crate::api::{Attachment, AttachmentList, FileOwnerType, UploadSlot, UploadSlotCreate, UploadSlotMethod};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use crate::task::Work;
use crate::task::reading;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgConnection;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

/// Types a browser may show inline; anything else (SVG and HTML included) is a download.
const INLINE: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "application/pdf",
];

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    owner_type: String,
    owner_id: Uuid,
    file_name: String,
    mime: String,
    size_bytes: i64,
    storage_key: String,
    state: String,
    expires_at: Option<DateTime<Utc>>,
    created_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    orphaned_at: Option<DateTime<Utc>>,
}

const SELECT: &str = "select id, owner_type, owner_id, file_name, mime, size_bytes, storage_key, state, expires_at,
    created_by, created_at, orphaned_at from attachments";

fn the_storage(state: &AppState) -> Result<Arc<Storage>> {
    state
        .storage
        .clone()
        .ok_or_else(|| storage::unavailable("ROX_STORAGE_ENDPOINT is not set"))
}

/// The last path part, without control characters, at most 255 characters; `file` when nothing is left.
pub fn clean_name(name: &str) -> String {
    let n = name.replace('\\', "/");
    let last = n.rsplit('/').next().unwrap_or("");
    let n: String = last.chars().filter(|c| !c.is_control()).collect();
    let n = n.trim();
    if n.is_empty() {
        return "file".into();
    }
    let count = n.chars().count();
    n.chars().skip(count.saturating_sub(255)).collect()
}

fn clean_mime(mime: Option<&str>) -> String {
    match mime.map(str::trim) {
        Some(m) if !m.is_empty() && m.is_ascii() && !m.chars().any(|c| c.is_ascii_control()) => m.to_ascii_lowercase(),
        _ => "application/octet-stream".into(),
    }
}

fn owner_type(text: &str) -> Option<FileOwnerType> {
    text.parse().ok()
}

/// Whether the owner can be read: a doc or story out of Trash. Import uploads and other owners are never served.
async fn owner_exists(db: &mut PgConnection, project: Uuid, kind: FileOwnerType, id: Uuid) -> Result<bool> {
    let sql = match kind {
        FileOwnerType::Doc => "select exists (select 1 from docs where project_id = $1 and id = $2 and deleted_at is null)",
        FileOwnerType::Story => {
            "select exists (select 1 from stories where project_id = $1 and id = $2 and deleted_at is null and erased_at is null)"
        }
    };
    Ok(sqlx::query_scalar(sql).bind(project).bind(id).fetch_one(db).await?)
}

/// Whether a file may be added now: a doc only while active, a story while out of Trash.
async fn owner_takes(db: &mut PgConnection, project: Uuid, kind: FileOwnerType, id: Uuid) -> Result<bool> {
    match kind {
        FileOwnerType::Doc => Ok(sqlx::query_scalar(
            "select exists (select 1 from docs where project_id = $1 and id = $2 and deleted_at is null and state = 'active')",
        )
        .bind(project)
        .bind(id)
        .fetch_one(db)
        .await?),
        FileOwnerType::Story => owner_exists(db, project, kind, id).await,
    }
}

fn topic(kind: &str) -> &'static str {
    if kind == "doc" { "doc" } else { "story" }
}

async fn find(db: &mut PgConnection, project: Uuid, id: Uuid, lock: bool) -> Result<Option<Row>> {
    let sql = format!(
        "{SELECT} where project_id = $1 and id = $2{}",
        if lock { " for update" } else { "" }
    );
    Ok(sqlx::query_as(&sql).bind(project).bind(id).fetch_optional(db).await?)
}

async fn view(db: &mut PgConnection, rows: Vec<Row>) -> Result<Vec<Attachment>> {
    let by: Vec<Uuid> = rows.iter().filter_map(|r| r.created_by).collect();
    let people = users::briefs(&mut *db, &by).await?;
    rows.into_iter()
        .map(|r| {
            Ok(Attachment {
                id: r.id,
                owner_type: owner_type(&r.owner_type).ok_or_else(|| ApiError::server(format!("owner {}", r.owner_type)))?,
                owner_id: r.owner_id,
                name: r.file_name,
                mime: r.mime,
                size: r.size_bytes,
                created_at: r.created_at,
                created_by: r.created_by.and_then(|u| people.get(&u).cloned()),
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    owner_type: FileOwnerType,
    owner_id: Uuid,
}

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    Query(owner): Query<Owner>,
) -> Result<Json<AttachmentList>> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    if !owner_exists(&mut db, project.id, owner.owner_type, owner.owner_id).await? {
        return Err(ApiError::not_found());
    }
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} where project_id = $1 and owner_type = $2 and owner_id = $3 and state = 'ready' and orphaned_at is null
         order by created_at desc, id desc"
    ))
    .bind(project.id)
    .bind(owner.owner_type.to_string())
    .bind(owner.owner_id)
    .fetch_all(&mut *db)
    .await?;
    Ok(Json(AttachmentList {
        items: view(&mut db, rows).await?,
    }))
}

pub async fn create_slot(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(input): StrictJson<UploadSlotCreate>,
) -> Result<(StatusCode, Json<UploadSlot>)> {
    crate::task::sized("name", &input.name, 1, 1024)?;
    if input.size < 0 {
        return Err(ApiError::invalid_field("size", "minimum"));
    }
    if input.mime.as_ref().is_some_and(|m| m.encode_utf16().count() > 255) {
        return Err(ApiError::invalid_field("mime", "size"));
    }
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let (project, kind, owner) = (work.project.id, input.owner_type, input.owner_id);
    if !owner_exists(&mut work.tx, project, kind, owner).await? {
        return Err(ApiError::not_found());
    }
    if !owner_takes(&mut work.tx, project, kind, owner).await? {
        return Err(ApiError::conflict("file.owner_locked").detail("Files cannot be added here now"));
    }
    let store = the_storage(&state)?;
    let id = Uuid::new_v4();
    let storage_key = format!("p/{project}/{id}");
    let mime = clean_mime(input.mime.as_deref());
    let expires_at = work.now + storage::UPLOAD_FOR;
    sqlx::query(
        "insert into attachments (id, project_id, owner_type, owner_id, file_name, mime, size_bytes, storage_key, state,
             expires_at, created_by, created_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'pending', $9, $10, $11)",
    )
    .bind(id)
    .bind(project)
    .bind(kind.to_string())
    .bind(owner)
    .bind(clean_name(&input.name))
    .bind(&mime)
    .bind(input.size)
    .bind(&storage_key)
    .bind(expires_at)
    .bind(work.actor.user_id)
    .bind(work.now)
    .execute(&mut *work.tx)
    .await?;
    // the bucket is made before the browser needs it
    store.ensure_bucket().await?;
    work.tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(UploadSlot {
            id,
            url: store.upload_url(&storage_key, &mime, Utc::now()),
            method: UploadSlotMethod::Put,
            headers: HashMap::from([("Content-Type".to_string(), mime)]),
            expires_at,
        }),
    ))
}

pub async fn complete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, file)): Path<(String, Uuid)>,
) -> Result<Json<Attachment>> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let store = the_storage(&state)?;
    let project = work.project.id;
    let row = find(&mut work.tx, project, file, true)
        .await?
        .filter(|r| r.created_by.is_some() && r.created_by == work.actor.user_id)
        .ok_or_else(ApiError::not_found)?;
    if row.state == "pending" && row.expires_at.is_some_and(|at| at <= work.now) {
        return Err(ApiError::not_found());
    }
    let kind = owner_type(&row.owner_type).ok_or_else(ApiError::not_found)?;
    if !owner_exists(&mut work.tx, project, kind, row.owner_id).await? {
        return Err(ApiError::not_found());
    }
    if row.state == "ready" {
        return Ok(Json(view(&mut work.tx, vec![row]).await?.remove(0)));
    }
    let Some((size, _)) = store.head(&row.storage_key).await? else {
        return Err(ApiError::conflict("file.not_uploaded").detail("The file has not reached storage yet"));
    };
    let ready: Row = sqlx::query_as(
        "update attachments set state = 'ready', expires_at = null, size_bytes = $3 where project_id = $1 and id = $2
         returning id, owner_type, owner_id, file_name, mime, size_bytes, storage_key, state, expires_at, created_by,
             created_at, orphaned_at",
    )
    .bind(project)
    .bind(file)
    .bind(size)
    .fetch_one(&mut *work.tx)
    .await?;
    work.audit(
        "file.attached",
        "file",
        file,
        json!({"ownerType": ready.owner_type, "ownerId": ready.owner_id, "name": ready.file_name, "size": size}),
    )
    .await?;
    events::publish(
        &mut work.tx,
        Some(project),
        topic(&ready.owner_type),
        "file.attached",
        json!({"id": file, "ownerId": ready.owner_id}),
    )
    .await?;
    let out = view(&mut work.tx, vec![ready]).await?.remove(0);
    work.tx.commit().await?;
    Ok(Json(out))
}

pub async fn download(State(state): State<AppState>, actor: Actor, Path((key, file)): Path<(String, Uuid)>) -> Result<Response> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let row = find(&mut db, project.id, file, false)
        .await?
        .filter(|r| r.state == "ready")
        .ok_or_else(ApiError::not_found)?;
    let kind = owner_type(&row.owner_type).ok_or_else(ApiError::not_found)?;
    if !owner_exists(&mut db, project.id, kind, row.owner_id).await? {
        return Err(ApiError::not_found());
    }
    let store = the_storage(&state)?;
    let inline = INLINE.contains(&row.mime.as_str());
    let to = store.download_url(&row.storage_key, &row.file_name, &row.mime, inline, Utc::now());
    Ok((
        StatusCode::FOUND,
        [
            (header::LOCATION, to),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
    )
        .into_response())
}

pub async fn detach(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, file)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = work.project.id;
    let row = find(&mut work.tx, project, file, true)
        .await?
        .filter(|r| r.state == "ready" && owner_type(&r.owner_type).is_some())
        .ok_or_else(ApiError::not_found)?;
    if row.orphaned_at.is_none() {
        sqlx::query("update attachments set orphaned_at = $3 where project_id = $1 and id = $2")
            .bind(project)
            .bind(file)
            .bind(work.now)
            .execute(&mut *work.tx)
            .await?;
        work.audit(
            "file.detached",
            "file",
            file,
            json!({"ownerType": row.owner_type, "ownerId": row.owner_id, "name": row.file_name}),
        )
        .await?;
        events::publish(
            &mut work.tx,
            Some(project),
            topic(&row.owner_type),
            "file.detached",
            json!({"id": file, "ownerId": row.owner_id}),
        )
        .await?;
    }
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A file the app reads itself, as an export does.
pub struct Stored {
    pub id: Uuid,
    pub name: String,
    pub mime: String,
    pub storage_key: String,
}

/// The project's ready files among these ids; a detached file still in its 30 days is one, as old links still work.
pub async fn stored(db: &mut PgConnection, project: Uuid, ids: &[Uuid]) -> Result<Vec<Stored>> {
    let rows: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "select id, file_name, mime, storage_key from attachments where project_id = $1 and id = any($2) and state = 'ready'",
    )
    .bind(project)
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, mime, storage_key)| Stored {
            id,
            name,
            mime,
            storage_key,
        })
        .collect())
}

/// Stores bytes the app has itself, as an import's files: the object goes to storage and a ready row is added. The
/// object is written first, so a failed transaction leaves only an object with no row, which the Orphan files job erases.
#[allow(clippy::too_many_arguments)]
pub async fn store(
    storage: &Storage,
    db: &mut PgConnection,
    project: Uuid,
    owner_type: &str,
    owner_id: Uuid,
    name: &str,
    mime: &str,
    bytes: Vec<u8>,
    by: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<Stored> {
    let id = Uuid::new_v4();
    let storage_key = format!("p/{project}/{id}");
    let (name, mime) = (clean_name(name), clean_mime(Some(mime)));
    let size = bytes.len() as i64;
    storage.put(&storage_key, bytes, &mime).await?;
    sqlx::query(
        "insert into attachments (id, project_id, owner_type, owner_id, file_name, mime, size_bytes, storage_key, state,
             created_by, created_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'ready', $9, $10)",
    )
    .bind(id)
    .bind(project)
    .bind(owner_type)
    .bind(owner_id)
    .bind(&name)
    .bind(&mime)
    .bind(size)
    .bind(&storage_key)
    .bind(by)
    .bind(now)
    .execute(db)
    .await?;
    Ok(Stored {
        id,
        name,
        mime,
        storage_key,
    })
}

/// A stored file's name and bytes; `None` when the row or the object is gone.
pub async fn read(storage: &Storage, db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Option<(String, Vec<u8>)>> {
    let Some(file) = stored(db, project, &[id]).await?.pop() else {
        return Ok(None);
    };
    Ok(storage.get(&file.storage_key).await?.map(|bytes| (file.name, bytes)))
}

/// Lets go of every file of these owners, as when they are erased; the Orphan files job erases them 30 days later.
pub async fn orphan_all(
    db: &mut PgConnection,
    project: Uuid,
    owner_type: &str,
    owners: &[Uuid],
    now: DateTime<Utc>,
) -> Result<u64> {
    let done = sqlx::query(
        "update attachments set orphaned_at = $4 where project_id = $1 and owner_type = $2 and owner_id = any($3)
         and orphaned_at is null and state = 'ready'",
    )
    .bind(project)
    .bind(owner_type)
    .bind(owners)
    .bind(now)
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_their_last_part() {
        assert_eq!(clean_name("C:\\Users\\me\\plan.pdf"), "plan.pdf");
        assert_eq!(clean_name("a/b/../c.txt"), "c.txt");
        assert_eq!(clean_name("  \u{7}  "), "file");
        assert_eq!(clean_name("dir/"), "file");
        let long = format!("{}.png", "x".repeat(300));
        assert_eq!(clean_name(&long).chars().count(), 255);
        assert!(clean_name(&long).ends_with(".png"));
    }

    #[test]
    fn types_fall_back_to_bytes() {
        assert_eq!(clean_mime(None), "application/octet-stream");
        assert_eq!(clean_mime(Some(" ")), "application/octet-stream");
        assert_eq!(clean_mime(Some("Image/PNG")), "image/png");
        assert_eq!(clean_mime(Some("text/plain\n")), "text/plain");
    }
}
