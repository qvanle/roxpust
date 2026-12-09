//! A story's append-only history (FR-3.2.11, FR-3.6.5): written in the change's transaction, never changed.
use super::{store, stories};
use crate::api::{StoryActivity, StoryActivityPage};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::project::access::Action;
use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

pub async fn add(
    db: &mut PgConnection,
    project: Uuid,
    story: Uuid,
    by: &Actor,
    kind: &str,
    data: Value,
    now: DateTime<Utc>,
) -> Result<()> {
    sqlx::query(
        "insert into story_activity (project_id, story_id, actor_user_id, via, kind, data, at) values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(project)
    .bind(story)
    .bind(by.user_id)
    .bind(by.token.as_ref().map(|t| t.name.clone()))
    .bind(kind)
    .bind(data)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    kind: String,
    at: DateTime<Utc>,
    actor_user_id: Option<Uuid>,
    via: Option<String>,
    data: Value,
    story_id: Uuid,
}

fn before(cursor: Option<&String>) -> Result<i64> {
    match cursor.map(|c| c.trim()).filter(|c| !c.is_empty()) {
        None => Ok(i64::MAX),
        Some(c) => c
            .parse()
            .map_err(|_| ApiError::rule("validation.cursor").detail("The cursor is not one this list gave")),
    }
}

fn limit(query: &HashMap<String, String>, default: i64, clamp: bool) -> Result<i64> {
    match query.get("limit") {
        None => Ok(default),
        Some(text) => {
            let n: i64 = text.parse().map_err(|_| ApiError::invalid_field("limit", "range"))?;
            if clamp {
                Ok(n.clamp(1, 100))
            } else if (1..=200).contains(&n) {
                Ok(n)
            } else {
                Err(ApiError::invalid_field("limit", "range"))
            }
        }
    }
}

async fn page(db: &mut PgConnection, rows: Vec<Row>, limit: i64, briefs: Option<(Uuid, &str)>) -> Result<StoryActivityPage> {
    let mut rows = rows;
    let next = (rows.len() as i64 > limit).then(|| {
        rows.truncate(limit as usize);
        rows.last().map(|r| r.id.to_string()).unwrap_or_default()
    });
    let mut actors: Vec<Uuid> = rows.iter().filter_map(|r| r.actor_user_id).collect();
    actors.sort();
    actors.dedup();
    let people = users::briefs(&mut *db, &actors).await?;
    let stories = match briefs {
        Some((project, _)) => {
            let mut ids: Vec<Uuid> = rows.iter().map(|r| r.story_id).collect();
            ids.sort();
            ids.dedup();
            store::by_ids(db, project, &ids)
                .await?
                .into_iter()
                .map(|s| (s.id, s))
                .collect()
        }
        None => HashMap::new(),
    };
    let items = rows
        .into_iter()
        .map(|r| StoryActivity {
            actor: r.actor_user_id.and_then(|u| people.get(&u).cloned()),
            at: r.at,
            data: match r.data {
                Value::Object(map) => map,
                _ => Default::default(),
            },
            id: r.id,
            kind: r.kind,
            story: briefs.and_then(|(_, key)| stories.get(&r.story_id).map(|s| stories::brief(key, s))),
            via: r.via,
        })
        .collect();
    Ok(StoryActivityPage {
        items,
        next_cursor: next,
    })
}

/// Every live story's history in a project, newest first; the cursor is the last id seen (Task overview).
pub async fn project(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<StoryActivityPage>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let limit = limit(&query, 20, true)?;
    let rows: Vec<Row> = sqlx::query_as(
        "select a.id, a.kind, a.at, a.actor_user_id, a.via, a.data, a.story_id from story_activity a
         join stories s on s.project_id = a.project_id and s.id = a.story_id and s.deleted_at is null
         where a.project_id = $1 and a.id < $2 order by a.id desc limit $3",
    )
    .bind(project.id)
    .bind(before(query.get("cursor"))?)
    .bind(limit + 1)
    .fetch_all(&mut *db)
    .await?;
    Ok(Json(page(&mut db, rows, limit, Some((project.id, &project.key))).await?))
}

/// One story's history, newest first.
pub async fn story(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, reference)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<StoryActivityPage>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let found = store::require(
        &mut db,
        project.id,
        &reference,
        store::Scope::WithDeleted,
        false,
        state.clock.now(),
    )
    .await?;
    let limit = limit(&query, 50, false)?;
    let rows: Vec<Row> = sqlx::query_as(
        "select id, kind, at, actor_user_id, via, data, story_id from story_activity
         where story_id = $1 and id < $2 order by id desc limit $3",
    )
    .bind(found.id)
    .bind(before(query.get("cursor"))?)
    .bind(limit + 1)
    .fetch_all(&mut *db)
    .await?;
    Ok(Json(page(&mut db, rows, limit, None).await?))
}
