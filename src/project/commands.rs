//! Projects: create, read, rename, re-key, archive, delete, and their audit log.
use super::access::{self, Action, ProjectRef};
use super::keys;
use crate::api::{
    AdminProject, AdminProjectList, AuditEntry, AuditPage, Project, ProjectCreate, ProjectDelete, ProjectList, ProjectPrefs,
    ProjectState, ProjectSummary, ProjectUpdate, Role,
};
use crate::identity::users;
use crate::notify;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::{self, StrictJson};
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::platform::{audit, events};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgExecutor};
use std::collections::HashMap;
use uuid::Uuid;

/// A project is erased this long after its deletion was asked for.
pub const PURGE_AFTER: Duration = Duration::days(7);

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    state: String,
    time_zone: String,
    version: i64,
    created_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
    deletion_requested_at: Option<DateTime<Utc>>,
}

const BY_ID: &str = "select name, state, time_zone, version, created_at, archived_at, deletion_requested_at
                     from projects where id = $1";

async fn load(db: impl PgExecutor<'_>, id: Uuid) -> Result<Row> {
    sqlx::query_as(BY_ID)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The row, held until the transaction ends.
async fn lock(db: &mut PgConnection, id: Uuid) -> Result<Row> {
    sqlx::query_as(&format!("{BY_ID} for update"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(ApiError::not_found)
}

fn view(row: Row, key: String, role: Option<Role>, last_tab: Option<String>) -> Result<Project> {
    Ok(Project {
        key,
        name: row.name,
        state: access::state(&row.state)?,
        role,
        site_admin_view: Some(role.is_none()),
        last_tab,
        time_zone: row.time_zone,
        version: row.version,
        created_at: row.created_at,
        archived_at: row.archived_at,
        purge_at: row.deletion_requested_at.map(|at| at + PURGE_AFTER),
    })
}

type Params = Query<HashMap<String, String>>;

/// Id, key, name, state, the caller's role and last visit.
type Mine = (Uuid, String, String, String, String, Option<DateTime<Utc>>);

pub async fn list(State(state): State<AppState>, actor: Actor, Query(query): Params) -> Result<Json<ProjectList>> {
    let Some(user) = actor.user_id else {
        return Ok(Json(ProjectList { items: Vec::new() }));
    };
    let archived = query.get("archived").is_some_and(|v| v == "true");
    let rows: Vec<Mine> = sqlx::query_as(
        "select p.id, k.key::text, p.name, p.state, m.role, pr.last_visited_at
         from memberships m
         join projects p on p.id = m.project_id
         join project_keys k on k.project_id = p.id and k.is_current
         left join user_project_prefs pr on pr.user_id = m.user_id and pr.project_id = p.id
         where m.user_id = $1 and p.state <> 'deletion_pending' and ($2 or p.state = 'active')
         order by pr.last_visited_at desc nulls last, p.name",
    )
    .bind(user)
    .bind(archived)
    .fetch_all(&state.pool)
    .await?;
    let items = rows
        .into_iter()
        .filter(|row| actor.token_reaches(row.0))
        .map(|(_, key, name, project_state, role, last_visited_at)| {
            Ok(ProjectSummary {
                key,
                name,
                state: access::state(&project_state)?,
                role: access::role(&role)?,
                last_visited_at,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Json(ProjectList { items }))
}

fn project_name(name: &str) -> Result<&str> {
    if name.chars().count() > 100 || name.is_empty() {
        return Err(ApiError::invalid_field("name", "size"));
    }
    Ok(name.trim())
}

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    StrictJson(request): StrictJson<ProjectCreate>,
) -> Result<Response> {
    let user = actor.user("The bootstrap admin cannot create projects")?;
    let name = project_name(&request.name)?;
    if name.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
            .detail("A name is required")
            .field("name", "validation.required"));
    }
    let key = request.key.as_str();
    keys::check(key)?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let id: Uuid = sqlx::query_scalar("insert into projects (name, created_by, created_at) values ($1, $2, $3) returning id")
        .bind(name)
        .bind(user)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
    keys::claim(&mut tx, key, id, now).await?;
    sqlx::query("insert into memberships (project_id, user_id, role, added_by, added_at) values ($1, $2, 'owner', $2, $3)")
        .bind(id)
        .bind(user)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("insert into gates (project_id, gate_no) select $1, n from generate_series(0, 6) as n")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::Entry::new(Some(&actor), "project.created")
        .project(id)
        .target("project", key)
        .data(json!({"name": name}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    let project = view(load(&mut *tx, id).await?, key.to_string(), Some(Role::Owner), None)?;
    tx.commit().await?;
    let location = format!("projects/{}", project.key);
    Ok((StatusCode::CREATED, [(header::LOCATION, location)], Json(project)).into_response())
}

pub async fn get(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
) -> Result<Json<Project>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    if found.role.is_none() {
        audit::Entry::new(Some(&actor), "project.visited_by_site_admin")
            .project(found.id)
            .target("project", &found.key)
            .ip(ip)
            .record(&state.pool)
            .await?;
    }
    let last_tab: Option<Option<String>> =
        sqlx::query_scalar("select last_tab from user_project_prefs where user_id = $1 and project_id = $2")
            .bind(actor.user_id)
            .bind(found.id)
            .fetch_optional(&state.pool)
            .await?;
    let row = load(&state.pool, found.id).await?;
    Ok(Json(view(row, found.key, found.role, last_tab.flatten())?))
}

pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    headers: HeaderMap,
    StrictJson(change): StrictJson<ProjectUpdate>,
) -> Result<Response> {
    let expected = json::if_match(&headers)?;
    let name = change.name.as_deref().map(project_name).transpose()?;
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::RenameProject)?;
    let mut tx = state.pool.begin().await?;
    let row = lock(&mut tx, found.id).await?;
    if expected.is_some_and(|v| v != row.version) {
        return Err(json::stale());
    }
    let mut current = found.key.clone();
    let renamed = name.filter(|n| !n.is_empty() && *n != row.name);
    if let Some(new) = renamed {
        audit::Entry::new(Some(&actor), "project.renamed")
            .project(found.id)
            .target("project", &current)
            .data(json!({"from": row.name, "to": new}))
            .ip(ip)
            .record(&mut *tx)
            .await?;
    }
    let zone = change.time_zone.as_deref().filter(|z| *z != row.time_zone);
    if zone.is_some_and(|z| z.parse::<chrono_tz::Tz>().is_err()) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
            .detail("Unknown time zone")
            .field("timeZone", "timezone.invalid"));
    }
    if renamed.is_some() || zone.is_some() {
        sqlx::query(
            "update projects set name = coalesce($2, name), time_zone = coalesce($3, time_zone), version = version + 1
             where id = $1",
        )
        .bind(found.id)
        .bind(renamed)
        .bind(zone)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(new_key) = change.key.as_deref().filter(|k| *k != current) {
        keys::check(new_key)?;
        let now = state.clock.now();
        // the old key keeps redirecting, and nobody else may take it while it is reserved
        sqlx::query("update project_keys set is_current = false, reserved_until = $2 where project_id = $1 and is_current")
            .bind(found.id)
            .bind(now + keys::RESERVED_FOR)
            .execute(&mut *tx)
            .await?;
        keys::claim(&mut tx, new_key, found.id, now).await?;
        audit::Entry::new(Some(&actor), "project.key_changed")
            .project(found.id)
            .target("project", new_key)
            .data(json!({"from": current, "to": new_key}))
            .ip(ip)
            .record(&mut *tx)
            .await?;
        current = new_key.to_string();
    }
    events::publish(&mut tx, Some(found.id), "project", "project.updated", json!({"key": current})).await?;
    let row = load(&mut *tx, found.id).await?;
    tx.commit().await?;
    let tag = json::etag(row.version);
    Ok(([tag], Json(view(row, current, found.role, None)?)).into_response())
}

/// Remembers where the caller was. Nothing is kept for the bootstrap admin, or for a site admin's visit.
pub async fn put_prefs(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    StrictJson(prefs): StrictJson<ProjectPrefs>,
) -> Result<StatusCode> {
    let Some(user) = actor.user_id else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let found = access::resolve(&state.pool, &actor, &key).await?;
    if found.role.is_some() {
        sqlx::query(
            "insert into user_project_prefs (user_id, project_id, last_tab, last_visited_at) values ($1, $2, $3, $4)
             on conflict (user_id, project_id) do update set last_tab = excluded.last_tab,
             last_visited_at = excluded.last_visited_at",
        )
        .bind(user)
        .bind(found.id)
        .bind(prefs.last_tab.to_string())
        .bind(state.clock.now())
        .execute(&state.pool)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A change of state, from the one state that allows it.
struct Step {
    action: Action,
    from: ProjectState,
    refused: (&'static str, &'static str),
    /// `$2` is now.
    set: &'static str,
    audit: &'static str,
    /// What the owners are told, if anything.
    notice: Option<&'static str>,
}

const ARCHIVE: Step = Step {
    action: Action::ArchiveProject,
    from: ProjectState::Active,
    refused: ("project.not_active", "Only an active project can be archived"),
    set: "state = 'archived', archived_at = $2",
    audit: "project.archived",
    notice: Some("archived"),
};
const RESTORE: Step = Step {
    action: Action::ArchiveProject,
    from: ProjectState::Archived,
    refused: ("project.not_archived", "Only an archived project can be restored"),
    set: "state = 'active', archived_at = null",
    audit: "project.restored",
    notice: None,
};
const DELETE: Step = Step {
    action: Action::DeleteProject,
    from: ProjectState::Archived,
    refused: ("project.not_archived", "Archive the project first"),
    set: "state = 'deletion_pending', deletion_requested_at = $2",
    audit: "project.deletion_requested",
    notice: Some("set for deletion; it is erased in 7 days"),
};
const CANCEL_DELETION: Step = Step {
    action: Action::DeleteProject,
    from: ProjectState::DeletionPending,
    refused: ("project.not_pending", "The project is not pending deletion"),
    set: "state = 'archived', deletion_requested_at = null",
    audit: "project.deletion_cancelled",
    notice: None,
};

async fn step(
    state: &AppState,
    actor: &Actor,
    ip: std::net::IpAddr,
    key: &str,
    step: &Step,
    confirm_key: Option<&str>,
) -> Result<Json<Project>> {
    let found: ProjectRef = access::resolve(&state.pool, actor, key).await?;
    found.require(actor, step.action)?;
    let mut tx = state.pool.begin().await?;
    let row = lock(&mut tx, found.id).await?;
    if access::state(&row.state)? != step.from {
        return Err(ApiError::conflict(step.refused.0).detail(step.refused.1));
    }
    if confirm_key.is_some_and(|k| k != found.key) {
        return Err(ApiError::rule("confirm.mismatch").detail(format!("Type the project key \"{}\" to confirm", found.key)));
    }
    let now = state.clock.now();
    // `$2` stays in the statement even when a step does not set a time
    let sql = format!(
        "update projects set {}, version = version + 1 where id = $1 and $2::timestamptz is not null",
        step.set
    );
    sqlx::query(&sql).bind(found.id).bind(now).execute(&mut *tx).await?;
    let row = load(&mut *tx, found.id).await?;
    audit::Entry::new(Some(actor), step.audit)
        .project(found.id)
        .target("project", &found.key)
        .ip(ip)
        .record(&mut *tx)
        .await?;
    let payload = json!({"key": found.key, "state": row.state});
    events::publish(&mut tx, Some(found.id), "project", step.audit, payload).await?;
    if let Some(what) = step.notice {
        let owners: Vec<Uuid> = sqlx::query_scalar("select user_id from memberships where project_id = $1 and role = 'owner'")
            .bind(found.id)
            .fetch_all(&mut *tx)
            .await?;
        let text = format!("Project {} ({}) was {what}", row.name, found.key);
        let data = json!({"event": step.audit});
        notify::create(&mut tx, &owners, Some(found.id), "project_lifecycle", &text, data, now).await?;
    }
    tx.commit().await?;
    Ok(Json(view(row, found.key, found.role, None)?))
}

pub async fn archive(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
) -> Result<Json<Project>> {
    step(&state, &actor, ip, &key, &ARCHIVE, None).await
}

pub async fn restore(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
) -> Result<Json<Project>> {
    step(&state, &actor, ip, &key, &RESTORE, None).await
}

pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(request): StrictJson<ProjectDelete>,
) -> Result<Json<Project>> {
    step(&state, &actor, ip, &key, &DELETE, Some(&request.confirm_key)).await
}

pub async fn cancel_deletion(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
) -> Result<Json<Project>> {
    step(&state, &actor, ip, &key, &CANCEL_DELETION, None).await
}

#[derive(sqlx::FromRow)]
struct Logged {
    id: i64,
    at: DateTime<Utc>,
    actor_type: String,
    actor_user_id: Option<Uuid>,
    via_token: Option<String>,
    action: String,
    target_type: Option<String>,
    target_id: Option<String>,
    data: Value,
    source_ip: Option<String>,
}

/// Newest first; the cursor is the id of the last entry given.
pub async fn audit_log(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Params,
) -> Result<Json<AuditPage>> {
    let limit: i64 = match query.get("limit") {
        None => 50,
        Some(text) => text
            .parse()
            .ok()
            .filter(|n| (1..=200).contains(n))
            .ok_or_else(|| ApiError::invalid_field("limit", "range"))?,
    };
    let before: Option<i64> = query.get("cursor").and_then(|c| c.parse().ok());
    let found = access::resolve(&state.pool, &actor, &key).await?;
    if !(actor.site_admin && found.role.is_none()) {
        found.require(&actor, Action::ManageMembersAndGuests)?;
    }
    let rows: Vec<Logged> = sqlx::query_as(
        "select a.id, a.at, a.actor_type, a.actor_user_id, t.name as via_token, a.action, a.target_type, a.target_id,
                a.data, host(a.source_ip) as source_ip
         from audit_log a left join api_tokens t on t.id = a.token_id
         where a.project_id = $1 and ($2::bigint is null or a.id < $2) order by a.id desc limit $3",
    )
    .bind(found.id)
    .bind(before)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.actor_user_id).collect();
    let people = users::briefs(&state.pool, &ids).await?;
    let next_cursor = (rows.len() as i64 == limit)
        .then(|| rows.last().map(|r| r.id.to_string()))
        .flatten();
    let items = rows
        .into_iter()
        .map(|r| {
            Ok(AuditEntry {
                id: r.id,
                at: r.at,
                actor_type: r.actor_type.parse().map_err(|_| ApiError::server("unknown actor type"))?,
                actor: r.actor_user_id.and_then(|id| people.get(&id).cloned()),
                via_token: r.via_token,
                action: r.action,
                target_type: r.target_type,
                target_id: r.target_id,
                data: r.data.as_object().cloned().unwrap_or_default(),
                source_ip: r.source_ip,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Json(AuditPage { items, next_cursor }))
}

pub async fn list_all(State(state): State<AppState>, actor: Actor) -> Result<Json<AdminProjectList>> {
    actor.require_not_token()?;
    if !actor.site_admin {
        return Err(ApiError::forbidden().detail("Only site admins can list every project"));
    }
    let rows: Vec<(String, String, String, i64, DateTime<Utc>)> = sqlx::query_as(
        "select k.key::text, p.name, p.state, (select count(*) from memberships m where m.project_id = p.id), p.created_at
         from projects p join project_keys k on k.project_id = p.id and k.is_current order by p.name",
    )
    .fetch_all(&state.pool)
    .await?;
    let items = rows
        .into_iter()
        .map(|(key, name, project_state, members, created_at)| {
            Ok(AdminProject {
                key,
                name,
                state: access::state(&project_state)?,
                members,
                created_at,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Json(AdminProjectList { items }))
}
