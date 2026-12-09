//! In-app notices (the bell). Each carries its own short text, so reading them needs no joins.
use crate::api::{MarkRead, Notification, NotificationList};
use crate::platform::access::Actor;
use crate::platform::error::Result;
use crate::platform::json::StrictJson;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use crate::platform::{events, hub, sse};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// One notice for each user, and one event that tells their open pages to fetch again.
pub async fn create(
    db: &mut PgConnection,
    users: &[Uuid],
    project: Option<Uuid>,
    kind: &str,
    text: &str,
    data: Value,
    now: DateTime<Utc>,
) -> std::result::Result<(), sqlx::Error> {
    if users.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "insert into notifications (user_id, project_id, kind, data, created_at)
         select user_id, $2, $3, $4, $5 from unnest($1::uuid[]) as user_id",
    )
    .bind(users)
    .bind(project)
    .bind(kind)
    .bind(json!({"text": text, "data": data}))
    .bind(now)
    .execute(&mut *db)
    .await?;
    events::publish(db, project, "notification", kind, json!({"forUsers": users})).await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    kind: String,
    read: bool,
    created_at: DateTime<Utc>,
    project_key: Option<String>,
    text: Option<String>,
    path: Option<String>,
}

fn me(actor: &Actor) -> Result<Uuid> {
    actor.user("The bootstrap admin has no notices")
}

/// The newest 100 notices. The link is the project's current key and the notice's path, so a new key breaks none.
async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<NotificationList>> {
    let user = me(&actor)?;
    let unread_only = query.get("unread").is_some_and(|v| v == "true");
    let rows: Vec<Row> = sqlx::query_as(
        "select n.id, n.kind, n.read_at is not null as read, n.created_at, k.key::text as project_key,
                n.data->>'text' as text, n.data->'data'->>'path' as path
         from notifications n left join project_keys k on k.project_id = n.project_id and k.is_current
         where n.user_id = $1 and (not $2 or n.read_at is null)
         order by n.created_at desc limit 100",
    )
    .bind(user)
    .bind(unread_only)
    .fetch_all(&state.pool)
    .await?;
    let unread: i64 = sqlx::query_scalar("select count(*) from notifications where user_id = $1 and read_at is null")
        .bind(user)
        .fetch_one(&state.pool)
        .await?;
    let items = rows
        .into_iter()
        .map(|row| Notification {
            link: row
                .project_key
                .as_ref()
                .zip(row.path)
                .map(|(key, path)| format!("/{key}{path}")),
            id: row.id,
            kind: row.kind,
            read: row.read,
            created_at: row.created_at,
            project_key: row.project_key,
            text: row.text,
        })
        .collect();
    Ok(Json(NotificationList {
        items,
        unread,
        approvals_waiting: crate::task::approvals::waiting_on(&state.pool, user).await?,
    }))
}

async fn mark_read(State(state): State<AppState>, actor: Actor, StrictJson(request): StrictJson<MarkRead>) -> Result<StatusCode> {
    let user = me(&actor)?;
    let all = request.all.unwrap_or(false);
    let mut tx = state.pool.begin().await?;
    let changed =
        sqlx::query("update notifications set read_at = $1 where user_id = $2 and read_at is null and ($3 or id = any($4))")
            .bind(state.clock.now())
            .bind(user)
            .bind(all)
            .bind(request.ids)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if changed > 0 {
        // the user's other tabs clear their badge too
        events::publish(
            &mut tx,
            None,
            "notification",
            "notification.read",
            json!({"forUsers": [user]}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The user's own stream: their notices and approvals, from every project or none.
async fn my_events(State(state): State<AppState>, actor: Actor, headers: HeaderMap) -> Result<Response> {
    let user = me(&actor)?;
    let live = state.hub.subscribe();
    let past = match sse::last_event_id(&headers) {
        Some(after) => hub::replay_user(&state.pool, user, after).await?,
        None => Vec::new(),
    };
    Ok(sse::stream(&state, live, past, move |e| e.names(user)))
}

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/me/notifications", list)
        .on(Method::POST, "/v1/me/notifications/read", mark_read)
        .on(Method::GET, "/v1/me/events", my_events)
}
