//! Sub-tasks (FR-3.1.3) and links between stories (FR-3.1.6, FR-3.1.11). Each change is an edit of its story.
use super::store::{self, Scope, StoryRow};
use super::{Work, context, stories};
use crate::api::{StoryLink, StoryLinkCreate, StoryLinkKind, Subtask, SubtaskCreate};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::sort_keys;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{Action, ProjectRef};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct SubtaskRow {
    id: Uuid,
    story_id: Uuid,
    title: String,
    assignee_id: Option<Uuid>,
    done: bool,
    sort_key: String,
}

const SUBTASK: &str = "select id, story_id, title, assignee_id, done, sort_key from subtasks";

async fn subtasks(db: &mut PgConnection, story: Uuid) -> Result<Vec<SubtaskRow>> {
    Ok(
        sqlx::query_as(&format!("{SUBTASK} where story_id = $1 order by sort_key, id"))
            .bind(story)
            .fetch_all(db)
            .await?,
    )
}

async fn subtask_api(db: &mut PgConnection, rows: Vec<SubtaskRow>) -> Result<Vec<Subtask>> {
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.assignee_id).collect();
    let people = users::briefs(&mut *db, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|r| Subtask {
            assignee: r.assignee_id.and_then(|a| people.get(&a).cloned()),
            done: r.done,
            id: r.id,
            title: r.title,
        })
        .collect())
}

pub async fn subtasks_api(db: &mut PgConnection, story: Uuid) -> Result<Vec<Subtask>> {
    let rows = subtasks(db, story).await?;
    subtask_api(db, rows).await
}

async fn one(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<SubtaskRow> {
    sqlx::query_as(&format!("{SUBTASK} where project_id = $1 and id = $2"))
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn one_api(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Subtask> {
    let row = one(db, project, id).await?;
    Ok(subtask_api(db, vec![row]).await?.remove(0))
}

/// The story, locked, if it may still be changed.
async fn editable(work: &mut Work, reference: &str) -> Result<StoryRow> {
    let row = store::require(&mut work.tx, work.project.id, reference, Scope::Live, true, work.now).await?;
    stories::require_editable(&mut work.tx, &row).await?;
    Ok(row)
}

/// A part changed: the story's version rises, so boards and drawers fetch it again (FR-3.6.2).
async fn touched(work: &mut Work, row: &StoryRow, kind: &str, data: Value) -> Result<()> {
    let after = store::update(&mut work.tx, row, Vec::new(), &work.actor, work.now).await?;
    work.history(row.id, kind, data).await?;
    stories::publish(&mut work.tx, work.project.id, "story.updated", &after).await
}

fn unknown(field: &str) -> ApiError {
    ApiError::rule("validation.unknown_field")
        .detail(format!("Unknown field {field}"))
        .field(field, "validation.unknown_field")
}

// ---- sub-tasks

pub async fn add_subtask(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    StrictJson(input): StrictJson<SubtaskCreate>,
) -> Result<(StatusCode, Json<Subtask>)> {
    super::sized("title", &input.title, 1, stories::TITLE_MAX)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let row = editable(&mut work, &reference).await?;
    let title = stories::title(Some(&Value::String(input.title.clone())))?;
    if let Some(user) = input.assignee_id {
        stories::require_member(&mut work.tx, work.project.id, user).await?;
    }
    let last: Option<String> = sqlx::query_scalar("select max(sort_key) from subtasks where story_id = $1")
        .bind(row.id)
        .fetch_one(&mut *work.tx)
        .await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into subtasks (id, project_id, story_id, title, assignee_id, done, sort_key) values ($1, $2, $3, $4, $5, false, $6)",
    )
    .bind(id)
    .bind(work.project.id)
    .bind(row.id)
    .bind(&title)
    .bind(input.assignee_id)
    .bind(sort_keys::between(last.as_deref(), None))
    .execute(&mut *work.tx)
    .await?;
    touched(&mut work, &row, "subtask.added", json!({"subtask": id, "title": title})).await?;
    let made = one_api(&mut work.tx, work.project.id, id).await?;
    work.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(made)))
}

pub async fn change_subtask(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    StrictJson(body): StrictJson<Map<String, Value>>,
) -> Result<Json<Subtask>> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    if let Some(field) = body
        .keys()
        .find(|f| !["title", "assigneeId", "done", "after"].contains(&f.as_str()))
    {
        return Err(unknown(field));
    }
    let sub = one(&mut work.tx, work.project.id, id).await?;
    let row = editable(&mut work, &sub.story_id.to_string()).await?;
    let mut data = json!({"subtask": id});
    if body.contains_key("title") {
        let t = stories::title(body.get("title"))?;
        sqlx::query("update subtasks set title = $2 where id = $1")
            .bind(id)
            .bind(&t)
            .execute(&mut *work.tx)
            .await?;
        data["title"] = json!(t);
    }
    if let Some(value) = body.get("assigneeId") {
        let a = match value {
            Value::Null => None,
            Value::String(s) => Some(
                Uuid::parse_str(s).map_err(|_| ApiError::rule("validation.assigneeId").detail("assigneeId must be a UUID"))?,
            ),
            _ => return Err(ApiError::rule("validation.assigneeId").detail("assigneeId must be a UUID")),
        };
        if let Some(user) = a {
            stories::require_member(&mut work.tx, work.project.id, user).await?;
        }
        sqlx::query("update subtasks set assignee_id = $2 where id = $1")
            .bind(id)
            .bind(a)
            .execute(&mut *work.tx)
            .await?;
        data["assignee"] = json!(a);
    }
    if let Some(value) = body.get("done") {
        let Value::Bool(done) = value else {
            return Err(ApiError::rule("validation.done").detail("done is true or false"));
        };
        sqlx::query("update subtasks set done = $2 where id = $1")
            .bind(id)
            .bind(done)
            .execute(&mut *work.tx)
            .await?;
        data["done"] = json!(done);
    }
    if let Some(value) = body.get("after") {
        let key = match value {
            Value::Null => first_key(&mut work.tx, row.id, id).await?,
            Value::String(s) if s == "top" => first_key(&mut work.tx, row.id, id).await?,
            Value::String(s) => {
                let above_id =
                    Uuid::parse_str(s).map_err(|_| ApiError::rule("validation.after").detail("after must be a UUID"))?;
                let above = one(&mut work.tx, work.project.id, above_id).await?;
                if above.story_id != row.id || above.id == id {
                    return Err(ApiError::rule("subtask.after").detail("after names another sub-task of this story"));
                }
                let next: Option<String> =
                    sqlx::query_scalar("select min(sort_key) from subtasks where story_id = $1 and sort_key > $2 and id <> $3")
                        .bind(row.id)
                        .bind(&above.sort_key)
                        .bind(id)
                        .fetch_one(&mut *work.tx)
                        .await?;
                sort_keys::between(Some(&above.sort_key), next.as_deref())
            }
            _ => return Err(ApiError::rule("validation.after").detail("after must be a UUID")),
        };
        sqlx::query("update subtasks set sort_key = $2 where id = $1")
            .bind(id)
            .bind(key)
            .execute(&mut *work.tx)
            .await?;
        data["moved"] = json!(true);
    }
    touched(&mut work, &row, "subtask.changed", data).await?;
    let changed = one_api(&mut work.tx, work.project.id, id).await?;
    work.tx.commit().await?;
    Ok(Json(changed))
}

async fn first_key(db: &mut PgConnection, story: Uuid, except: Uuid) -> Result<String> {
    let first: Option<String> = sqlx::query_scalar("select min(sort_key) from subtasks where story_id = $1 and id <> $2")
        .bind(story)
        .bind(except)
        .fetch_one(db)
        .await?;
    Ok(sort_keys::between(None, first.as_deref()))
}

pub async fn remove_subtask(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let sub = one(&mut work.tx, work.project.id, id).await?;
    let row = editable(&mut work, &sub.story_id.to_string()).await?;
    sqlx::query("delete from subtasks where id = $1")
        .bind(id)
        .execute(&mut *work.tx)
        .await?;
    touched(&mut work, &row, "subtask.removed", json!({"subtask": id, "title": sub.title})).await?;
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- links

fn kind(text: &str) -> StoryLinkKind {
    match text {
        "blocks" => StoryLinkKind::Blocks,
        "blocked_by" => StoryLinkKind::BlockedBy,
        _ => StoryLinkKind::Relates,
    }
}

fn inverse(text: &str) -> &str {
    match text {
        "blocks" => "blocked_by",
        "blocked_by" => "blocks",
        other => other,
    }
}

/// The story's links read from its side: "blocked_by" is the other side of "blocks".
pub async fn links_api(db: &mut PgConnection, project: &ProjectRef, row: &StoryRow) -> Result<Vec<StoryLink>> {
    let raw: Vec<(Uuid, String, Uuid, Uuid)> = sqlx::query_as(
        "select id, kind, from_story_id, to_story_id from story_links where from_story_id = $1 or to_story_id = $1
         order by created_at, id",
    )
    .bind(row.id)
    .fetch_all(&mut *db)
    .await?;
    let others: Vec<Uuid> = raw.iter().map(|(_, _, f, t)| if *f == row.id { *t } else { *f }).collect();
    let others: std::collections::HashMap<Uuid, StoryRow> = store::by_ids(db, project.id, &others)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    Ok(raw
        .into_iter()
        .filter_map(|(id, k, f, t)| {
            let from = f == row.id;
            let k = if k == "blocks" && !from { "blocked_by".to_string() } else { k };
            let other = others.get(if from { &t } else { &f })?;
            Some(StoryLink {
                id,
                kind: kind(&k),
                story: stories::brief(&project.key, other),
            })
        })
        .collect())
}

pub async fn link(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    StrictJson(input): StrictJson<StoryLinkCreate>,
) -> Result<(StatusCode, Json<StoryLink>)> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let row = editable(&mut work, &reference).await?;
    let asked = input.kind.to_string();
    // the other story may be in Trash or erased: the link then shows it deleted (FR-3.1.11)
    let other = store::require(&mut work.tx, work.project.id, &input.to, Scope::Any, false, work.now).await?;
    if other.id == row.id {
        return Err(ApiError::rule("link.self").detail("A story cannot link to itself"));
    }
    let reversed = asked == "blocked_by";
    let (from, to) = if reversed { (other.id, row.id) } else { (row.id, other.id) };
    let stored = if reversed { "blocks" } else { asked.as_str() };
    let id = Uuid::new_v4();
    let inserted = sqlx::query(
        "insert into story_links (id, project_id, from_story_id, to_story_id, kind, created_by) values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(work.project.id)
    .bind(from)
    .bind(to)
    .bind(stored)
    .bind(work.actor.user_id)
    .execute(&mut *work.tx)
    .await;
    match inserted {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(ApiError::conflict("link.exists").detail("These stories are already linked that way"));
        }
        other => other?,
    };
    let key = work.project.key.clone();
    let other_ref = context::reference(&key, other.number);
    touched(&mut work, &row, "link.added", json!({"kind": asked, "story": other_ref})).await?;
    if !other.deleted() {
        let data = json!({"kind": inverse(&asked), "story": context::reference(&key, row.number)});
        work.history(other.id, "link.added", data).await?;
        let now = store::by_id(&mut work.tx, work.project.id, other.id).await?;
        stories::publish(&mut work.tx, work.project.id, "story.updated", &now).await?;
    }
    work.tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(StoryLink {
            id,
            kind: kind(&asked),
            story: stories::brief(&key, &other),
        }),
    ))
}

pub async fn unlink(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let found: Option<(Uuid, Uuid, String)> =
        sqlx::query_as("select from_story_id, to_story_id, kind from story_links where project_id = $1 and id = $2")
            .bind(work.project.id)
            .bind(id)
            .fetch_optional(&mut *work.tx)
            .await?;
    let (from, to, k) = found.ok_or_else(ApiError::not_found)?;
    let row = editable(&mut work, &from.to_string()).await?;
    sqlx::query("delete from story_links where id = $1")
        .bind(id)
        .execute(&mut *work.tx)
        .await?;
    let other = store::by_id(&mut work.tx, work.project.id, to).await?;
    let data = json!({"kind": k, "story": context::reference(&work.project.key, other.number)});
    touched(&mut work, &row, "link.removed", data).await?;
    if !other.deleted() {
        stories::publish(&mut work.tx, work.project.id, "story.updated", &other).await?;
    }
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
