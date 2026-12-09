//! Reads of the doc tree: the whole tree, a doc by id, slug or title path, Recent, open nodes and a doc's activity.
use super::doc::{self, parse};
use super::markdown_api;
use crate::api::{AuditEntry, AuditPage, DocIds, DocNode, DocNodeList, DocTree};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::project::access::{self, Action, ProjectRef};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json as Jsonb;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Node {
    id: Uuid,
    parent_id: Option<Uuid>,
    area: String,
    #[sqlx(rename = "type")]
    kind: String,
    subdoc_kind: Option<String>,
    number: Option<i32>,
    title: String,
    slug: Option<String>,
    status: Option<String>,
    state: String,
    sort_key: String,
    version: i64,
}

impl Node {
    fn shown(self) -> Result<DocNode> {
        Ok(DocNode {
            id: self.id,
            parent_id: self.parent_id,
            area: parse(&self.area)?,
            type_: parse(&self.kind)?,
            subdoc_kind: self.subdoc_kind.as_deref().map(parse).transpose()?,
            number: self.number.map(i64::from),
            title: self.title,
            slug: self.slug.unwrap_or_default(),
            status: self.status.as_deref().map(parse).transpose()?,
            state: parse(&self.state)?,
            sort_key: self.sort_key,
            version: self.version,
        })
    }
}

const NODES: &str = "select d.id, d.parent_id, d.area, d.type, d.subdoc_kind, d.number, d.title, s.slug::text as slug,
    d.status, d.state, d.sort_key, d.version
    from docs d left join doc_slugs s on s.doc_id = d.id and s.is_current
    where d.project_id = $1 and d.deleted_at is null and d.state = 'active'";

async fn reader(state: &AppState, actor: &Actor, key: &str) -> Result<ProjectRef> {
    let found = access::resolve(&state.pool, actor, key).await?;
    found.require(actor, Action::Read)?;
    Ok(found)
}

async fn open_nodes(db: &PgPool, project: Uuid, user: Option<Uuid>) -> Result<Vec<Uuid>> {
    let open: Option<Jsonb<Vec<Uuid>>> =
        sqlx::query_scalar("select expanded_nodes from user_project_prefs where project_id = $1 and user_id = $2")
            .bind(project)
            .bind(user)
            .fetch_optional(db)
            .await?;
    Ok(open.map_or_else(Vec::new, |o| o.0))
}

/// Every active doc, with no content.
pub async fn tree(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<DocTree>> {
    let found = reader(&state, &actor, &key).await?;
    let rows: Vec<Node> = sqlx::query_as(&format!("{NODES} order by d.sort_key, d.id"))
        .bind(found.id)
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(DocTree {
        items: rows.into_iter().map(Node::shown).collect::<Result<_>>()?,
        expanded: open_nodes(&state.pool, found.id, actor.user_id).await?,
    }))
}

pub async fn set_expanded(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    StrictJson(open): StrictJson<DocIds>,
) -> Result<StatusCode> {
    let found = reader(&state, &actor, &key).await?;
    if open.ids.len() > 5000 {
        return Err(ApiError::invalid_field("ids", "size"));
    }
    if let Some(user) = actor.user_id {
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<Uuid> = open.ids.into_iter().filter(|id| seen.insert(*id)).collect();
        sqlx::query(
            "insert into user_project_prefs (user_id, project_id, expanded_nodes) values ($1, $2, $3)
             on conflict (user_id, project_id) do update set expanded_nodes = excluded.expanded_nodes",
        )
        .bind(user)
        .bind(found.id)
        .bind(Jsonb(ids))
        .execute(&state.pool)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The last ten docs the caller opened in the app, newest first.
pub async fn recent(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<DocNodeList>> {
    let found = reader(&state, &actor, &key).await?;
    let rows: Vec<Node> = sqlx::query_as(&format!(
        "select n.* from ({NODES}) n
         join user_project_prefs p on p.project_id = $1 and p.user_id = $2
         join unnest(p.recent_docs) with ordinality r(id, at) on r.id = n.id
         order by r.at"
    ))
    .bind(found.id)
    .bind(actor.user_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(DocNodeList {
        items: rows.into_iter().map(Node::shown).collect::<Result<_>>()?,
    }))
}

/// Opening a doc in the app puts it on Recent; a read through a token does not. A doc in Trash still reads, as
/// deleted, so links to it do not break. Asked for Markdown, this is the doc's content instead.
pub async fn get(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let found = reader(&state, &actor, &key).await?;
    if markdown_api::wanted(&headers) {
        return markdown_api::read(&state, &found, &name).await;
    }
    let mut db = state.pool.acquire().await?;
    let doc = doc::find(&mut db, found.id, &name).await?.ok_or_else(ApiError::not_found)?;
    if let Some(user) = actor.user_id
        && actor.token.is_none()
        && !doc.deleted()
    {
        sqlx::query(
            "insert into user_project_prefs (user_id, project_id, recent_docs) values ($1, $2, array[$3])
             on conflict (user_id, project_id) do update
             set recent_docs = (array[$3] || array_remove(user_project_prefs.recent_docs, $3))[1:10]",
        )
        .bind(user)
        .bind(found.id)
        .bind(doc.id)
        .execute(&mut *db)
        .await?;
    }
    Ok(doc::respond(doc::view(&mut db, &actor, &found, &doc).await?))
}

#[derive(sqlx::FromRow)]
struct Logged {
    id: i64,
    at: DateTime<Utc>,
    actor_type: String,
    actor_user_id: Option<Uuid>,
    via_token: Option<String>,
    action: String,
    data: Value,
}

/// Every audited change to the doc, newest first.
pub async fn activity(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<AuditPage>> {
    let limit: i64 = match query.get("limit") {
        None => 50,
        Some(text) => text
            .parse()
            .ok()
            .filter(|n| (1..=200).contains(n))
            .ok_or_else(|| ApiError::invalid_field("limit", "range"))?,
    };
    let before: Option<i64> = query
        .get("cursor")
        .filter(|c| !c.trim().is_empty())
        .map(|c| {
            c.parse()
                .map_err(|_| ApiError::rule("validation.cursor").detail("Unknown cursor"))
        })
        .transpose()?;
    let found = reader(&state, &actor, &key).await?;
    let doc = doc::resolve(&mut *state.pool.acquire().await?, found.id, &name).await?;
    let rows: Vec<Logged> = sqlx::query_as(
        "select a.id, a.at, a.actor_type, a.actor_user_id, t.name as via_token, a.action, a.data
         from audit_log a left join api_tokens t on t.id = a.token_id
         where a.project_id = $1 and a.target_type = 'doc' and a.target_id = $2 and ($3::bigint is null or a.id < $3)
         order by a.id desc limit $4",
    )
    .bind(found.id)
    .bind(doc.id.to_string())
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
                actor_type: parse(&r.actor_type)?,
                actor: r.actor_user_id.and_then(|id| people.get(&id).cloned()),
                via_token: r.via_token,
                action: r.action,
                target_type: Some("doc".into()),
                target_id: None,
                data: r.data.as_object().cloned().unwrap_or_default(),
                source_ip: None,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Json(AuditPage { items, next_cursor }))
}
