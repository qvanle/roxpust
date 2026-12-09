//! Named filters shared by every member (FR-3.3.5): any member saves, renames and deletes them; everyone reads them.
//! Wiki Task list blocks use them too (FR-2.3.8).
use super::Work;
use super::stories::{self, Filters, reading};
use crate::api::{SavedFilter, SavedFilterCreate, SavedFilterList, SavedFilterPatch, SavedFilterQuery};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

const NAME_MAX: usize = 80;

/// A filter's query: the same fields as the list's own filters (FR-3.3.3).
pub struct Saved {
    pub id: Uuid,
    pub name: String,
    pub statuses: Vec<String>,
    pub priorities: Vec<String>,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub tactics: Vec<String>,
    pub text: Option<String>,
    pub created_by: Option<Uuid>,
}

impl Saved {
    /// As stored: only the fields that narrow anything.
    fn stored(&self) -> Value {
        let mut q = Map::new();
        for (name, list) in [
            ("status", &self.statuses),
            ("priority", &self.priorities),
            ("label", &self.labels),
            ("assignee", &self.assignees),
            ("tactic", &self.tactics),
        ] {
            if !list.is_empty() {
                q.insert(name.into(), json!(list));
            }
        }
        if let Some(t) = self.text.as_deref().filter(|t| !t.trim().is_empty()) {
            q.insert("q".into(), json!(t));
        }
        Value::Object(q)
    }

    fn to_api(&self) -> SavedFilter {
        SavedFilter {
            created_by: None,
            id: self.id,
            name: self.name.clone(),
            query: SavedFilterQuery {
                assignee: self.assignees.clone(),
                label: self.labels.clone(),
                priority: self.priorities.iter().filter_map(|s| s.parse().ok()).collect(),
                q: self.text.clone(),
                status: self.statuses.iter().filter_map(|s| s.parse().ok()).collect(),
                tactic: self.tactics.clone(),
            },
        }
    }
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => items
            .iter()
            .map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string()))
            .collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.clone()],
        _ => Vec::new(),
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    query: Value,
    created_by: Option<Uuid>,
}

fn saved(r: Row) -> Saved {
    let q = r.query;
    Saved {
        id: r.id,
        name: r.name,
        statuses: strings(q.get("status")),
        priorities: strings(q.get("priority")),
        labels: strings(q.get("label")),
        assignees: strings(q.get("assignee")),
        tactics: strings(q.get("tactic")),
        text: q.get("q").and_then(Value::as_str).map(String::from),
        created_by: r.created_by,
    }
}

const SELECT: &str = "select id, name::text as name, query, created_by from saved_filters";

pub async fn require(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Saved> {
    let row: Option<Row> = sqlx::query_as(&format!("{SELECT} where project_id = $1 and id = $2"))
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(saved).ok_or_else(ApiError::not_found)
}

fn name(text: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(ApiError::rule("validation.name").detail("A filter needs a name"));
    }
    if t.chars().count() > NAME_MAX {
        return Err(ApiError::rule("validation.too_long").detail("A filter name has at most 80 characters"));
    }
    Ok(t.to_string())
}

fn contract(query: &SavedFilterQuery) -> Result<()> {
    match &query.q {
        Some(q) => super::sized("query.q", q, 0, 200),
        None => Ok(()),
    }
}

fn taken(name: &str) -> ApiError {
    ApiError::conflict("filter.name_taken").detail(format!("A filter named {name} already exists"))
}

fn from_query(id: Uuid, name: String, q: &SavedFilterQuery, by: Option<Uuid>) -> Saved {
    Saved {
        id,
        name,
        statuses: q.status.iter().map(|s| s.to_string()).collect(),
        priorities: q.priority.iter().map(|p| p.to_string()).collect(),
        labels: q.label.clone(),
        assignees: q.assignee.clone(),
        tactics: q.tactic.clone(),
        text: q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(String::from),
        created_by: by,
    }
}

/// Every label, assignee and tactic the filter names must exist.
async fn check(work: &mut Work, f: &Saved) -> Result<()> {
    let filters = Filters {
        statuses: f.statuses.clone(),
        priorities: f.priorities.clone(),
        labels: f.labels.clone(),
        assignees: f.assignees.clone(),
        tactics: f.tactics.clone(),
        text: f.text.clone(),
        ..Filters::default()
    };
    stories::query(&mut work.tx, work.project.id, filters, work.now).await?;
    Ok(())
}

async fn write(work: &mut Work, f: &Saved, insert: bool) -> Result<()> {
    let query = if insert {
        sqlx::query("insert into saved_filters (id, project_id, name, query, created_by) values ($1, $2, $3, $4, $5)")
    } else {
        sqlx::query("update saved_filters set name = $3, query = $4 where id = $1 and project_id = $2")
    };
    let query = query.bind(f.id).bind(work.project.id).bind(&f.name).bind(f.stored());
    let query = if insert { query.bind(f.created_by) } else { query };
    let done = query.execute(&mut *work.tx).await;
    match done {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(taken(&f.name)),
        other => {
            other?;
            Ok(())
        }
    }
}

pub async fn list(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<SavedFilterList>> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let rows: Vec<Row> = sqlx::query_as(&format!("{SELECT} where project_id = $1 order by name"))
        .bind(project.id)
        .fetch_all(&mut *db)
        .await?;
    let all: Vec<Saved> = rows.into_iter().map(saved).collect();
    let mut by: Vec<Uuid> = all.iter().filter_map(|f| f.created_by).collect();
    by.sort();
    by.dedup();
    let people = users::briefs(&mut *db, &by).await?;
    Ok(Json(SavedFilterList {
        items: all
            .iter()
            .map(|f| SavedFilter {
                created_by: f.created_by.and_then(|u| people.get(&u).cloned()),
                ..f.to_api()
            })
            .collect(),
    }))
}

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(input): StrictJson<SavedFilterCreate>,
) -> Result<(StatusCode, Json<SavedFilter>)> {
    super::sized("name", &input.name, 1, NAME_MAX)?;
    contract(&input.query)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let f = from_query(Uuid::new_v4(), name(&input.name)?, &input.query, work.actor.user_id);
    check(&mut work, &f).await?;
    write(&mut work, &f, true).await?;
    let made = require(&mut work.tx, work.project.id, f.id).await?;
    work.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(made.to_api())))
}

pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    StrictJson(input): StrictJson<SavedFilterPatch>,
) -> Result<Json<SavedFilter>> {
    if let Some(name) = &input.name {
        super::sized("name", name, 1, NAME_MAX)?;
    }
    if let Some(query) = &input.query {
        contract(query)?;
    }
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let old = require(&mut work.tx, work.project.id, id).await?;
    let new_name = match input.name.as_deref() {
        None => old.name.clone(),
        Some(n) => name(n)?,
    };
    let f = match &input.query {
        None => Saved { name: new_name, ..old },
        Some(q) => {
            let f = from_query(id, new_name, q, old.created_by);
            check(&mut work, &f).await?;
            f
        }
    };
    write(&mut work, &f, false).await?;
    let changed = require(&mut work.tx, work.project.id, id).await?;
    work.tx.commit().await?;
    Ok(Json(changed.to_api()))
}

pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    require(&mut work.tx, work.project.id, id).await?;
    sqlx::query("delete from saved_filters where project_id = $1 and id = $2")
        .bind(work.project.id)
        .bind(id)
        .execute(&mut *work.tx)
        .await?;
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
