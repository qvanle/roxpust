//! Comment threads on docs and stories: on selected text, anchored by Yjs relative positions so they stay on the words
//! while people type, or on the whole doc or story. Guests comment, reply and resolve too. A thread whose words were
//! deleted is detached.
use super::commands::Change;
use super::doc::{self, Doc};
use super::{mentions, owner};
use crate::api;
use crate::blocks;
use crate::identity::users;
use crate::notify;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// What a thread is on: a doc or a story, with the title and link its notices show.
pub struct Target {
    pub owner: blocks::Owner,
    pub title: String,
    /// Where notices lead, without the thread: `/wiki/<id>` or `/task/ALPHA-2`.
    pub path: String,
}

impl Target {
    fn kind(&self) -> &'static str {
        self.owner.kind.as_str()
    }

    fn data(&self, thread: Uuid) -> Value {
        json!({self.kind(): self.owner.id, "thread": thread, "path": format!("{}?thread={thread}", self.path)})
    }
}

fn of_doc(of: &Doc, key: &str) -> Target {
    Target {
        owner: owner(of, key),
        title: of.title.clone(),
        path: format!("/wiki/{}", of.id),
    }
}

#[derive(sqlx::FromRow)]
struct Thread {
    id: Uuid,
    anchor: Option<Value>,
    quote: Option<String>,
    state: String,
    created_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    resolved_by: Option<Uuid>,
    resolved_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct Said {
    id: Uuid,
    thread_id: Uuid,
    author_id: Uuid,
    body_md: String,
    created_via: Option<String>,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
}

/// The target's threads with their comments, the resolved ones last; only one thread when `only` is given.
pub async fn load(db: &mut PgConnection, on: &Target, only: Option<Uuid>) -> Result<Vec<api::CommentThread>> {
    let rows: Vec<Thread> = sqlx::query_as(
        "select id, anchor, quote, state, created_by, created_at, resolved_by, resolved_at from comment_threads
         where project_id = $1 and target_type = $4 and target_id = $2 and ($3::uuid is null or id = $3)
         order by state = 'resolved', created_at, id",
    )
    .bind(on.owner.project)
    .bind(on.owner.id)
    .bind(only)
    .bind(on.kind())
    .fetch_all(&mut *db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let said: Vec<Said> = sqlx::query_as(
        "select id, thread_id, author_id, body_md, created_via, created_at, edited_at from comments
         where thread_id = any($1) and deleted_at is null order by created_at, id",
    )
    .bind(&ids)
    .fetch_all(&mut *db)
    .await?;
    let people: Vec<Uuid> = rows
        .iter()
        .flat_map(|r| [r.created_by, r.resolved_by])
        .flatten()
        .chain(said.iter().map(|c| c.author_id))
        .collect();
    let people = users::briefs(&mut *db, &people).await?;
    let person = |id: Option<Uuid>| id.and_then(|id| people.get(&id).cloned());

    let anchors: Vec<Option<api::CommentAnchor>> = rows
        .iter()
        .map(|r| r.anchor.clone().and_then(|a| serde_json::from_value(a).ok()))
        .collect();
    let open: Vec<(Uuid, &api::CommentAnchor)> = rows
        .iter()
        .zip(&anchors)
        .filter(|(r, _)| r.state == "open")
        .filter_map(|(r, a)| Some((r.id, a.as_ref()?)))
        .collect();
    let wanted: Vec<blocks::Anchor> = open
        .iter()
        .map(|(_, a)| blocks::Anchor {
            block: a.block_id,
            start: &a.start,
            end: &a.end,
        })
        .collect();
    let gone = blocks::detached(db, &on.owner, &wanted).await?;
    let gone: HashMap<Uuid, bool> = open.iter().map(|(id, _)| *id).zip(gone).collect();

    let mut comments: HashMap<Uuid, Vec<api::Comment>> = HashMap::new();
    for c in said {
        let author = person(Some(c.author_id)).ok_or_else(|| ApiError::server("a comment has no author"))?;
        comments.entry(c.thread_id).or_default().push(api::Comment {
            id: c.id,
            author,
            body_md: c.body_md,
            via_token: c.created_via,
            created_at: c.created_at,
            edited_at: c.edited_at,
        });
    }
    rows.into_iter()
        .zip(anchors)
        .map(|(r, anchor)| {
            let detached = gone.get(&r.id).copied().unwrap_or(false);
            Ok(api::CommentThread {
                id: r.id,
                anchor,
                quote: r.quote,
                state: doc::parse(if detached { "detached" } else { &r.state })?,
                created_by: person(r.created_by),
                created_at: r.created_at,
                resolved_by: person(r.resolved_by),
                resolved_at: r.resolved_at,
                comments: comments.remove(&r.id).unwrap_or_default(),
            })
        })
        .collect()
}

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
) -> Result<Json<api::CommentThreadList>> {
    let project = access::resolve(&state.pool, &actor, &key).await?;
    project.require(&actor, Action::Read)?;
    let mut db = state.pool.acquire().await?;
    let found = doc::resolve(&mut db, project.id, &name).await?;
    let items = load(&mut db, &of_doc(&found, &project.key), None).await?;
    Ok(Json(api::CommentThreadList { items }))
}

/// The change and the doc, for someone who may comment on it.
async fn commentable(state: &AppState, actor: Actor, ip: std::net::IpAddr, key: &str, name: &str) -> Result<(Change, Doc)> {
    let mut change = Change::begin(state, actor, ip, key, Action::Comment).await?;
    let found = doc::resolve(&mut change.tx, change.project.id, name).await?;
    if found.archived() {
        return Err(ApiError::conflict("doc.archived").detail("The doc is archived; unarchive it to comment"));
    }
    Ok((change, found))
}

pub fn said(body: &str) -> Result<&str> {
    let body = body.trim();
    if body.is_empty() {
        return Err(ApiError::rule("validation.required").detail("Write a comment"));
    }
    if body.chars().count() > 20_000 {
        return Err(ApiError::rule("validation.too_long").detail("A comment has at most 20,000 characters"));
    }
    Ok(body)
}

/// Adds a comment and tells whom it concerns: those it mentions, and else the thread's earlier participants.
async fn add(
    db: &mut PgConnection,
    by: &Actor,
    now: DateTime<Utc>,
    on: &Target,
    thread: Uuid,
    body: &str,
    earlier: Vec<Uuid>,
) -> Result<()> {
    let author = by.user("Only people comment")?;
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into comments (id, project_id, thread_id, author_id, body_md, created_via, created_at)
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(on.owner.project)
    .bind(thread)
    .bind(author)
    .bind(body)
    .bind(doc::via(by))
    .bind(now)
    .execute(&mut *db)
    .await?;
    let data = on.data(thread);
    let place = format!("in a comment on {}", on.title);
    let notice = mentions::Notice {
        by: Some(author),
        place: &place,
        data: data.clone(),
    };
    let mentioned = mentions::rebuild_comment(&mut *db, on.owner.project, id, body, notice, now).await?;
    let reply_to: Vec<Uuid> = earlier
        .into_iter()
        .filter(|user| *user != author && !mentioned.contains(user))
        .collect();
    if !reply_to.is_empty() {
        let text = format!("{} replied on {}", mentions::name(&mut *db, Some(author)).await?, on.title);
        notify::create(db, &reply_to, Some(on.owner.project), "reply", &text, data, now).await?;
    }
    Ok(())
}

async fn announce(db: &mut PgConnection, on: &Target, thread: Uuid, kind: &str) -> Result<()> {
    let payload = json!({"id": on.owner.id, "thread": thread});
    events::publish(db, Some(on.owner.project), on.kind(), kind, payload).await?;
    Ok(())
}

/// Announces the change, commits, and answers with the thread as it is now.
async fn finish(mut change: Change, on: &Target, thread: Uuid, kind: &str) -> Result<api::CommentThread> {
    announce(&mut change.tx, on, thread, kind).await?;
    let found = load(&mut change.tx, on, Some(thread)).await?.pop();
    change.tx.commit().await?;
    found.ok_or_else(ApiError::not_found)
}

/// A new thread on the whole target, with its first comment (FR-3.6.4, FR-3.2.5). Returns the thread's id.
pub async fn start(db: &mut PgConnection, by: &Actor, now: DateTime<Utc>, on: &Target, body: &str) -> Result<Uuid> {
    let text = said(body)?;
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into comment_threads (id, project_id, target_type, target_id, created_by, created_at)
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(on.owner.project)
    .bind(on.kind())
    .bind(on.owner.id)
    .bind(by.user_id)
    .bind(now)
    .execute(&mut *db)
    .await?;
    add(&mut *db, by, now, on, id, text, vec![]).await?;
    announce(db, on, id, "comment.created").await?;
    Ok(id)
}

/// A reply; the thread's earlier participants hear about it (FR-2.4.10).
pub async fn answer(db: &mut PgConnection, by: &Actor, now: DateTime<Utc>, on: &Target, thread: Uuid, body: &str) -> Result<()> {
    belongs(&mut *db, on, thread).await?;
    let text = said(body)?;
    let earlier: Vec<Uuid> = sqlx::query_scalar(
        "select author_id from comments where thread_id = $1 and deleted_at is null
         union select created_by from comment_threads where id = $1 and created_by is not null",
    )
    .bind(thread)
    .fetch_all(&mut *db)
    .await?;
    add(&mut *db, by, now, on, thread, text, earlier).await?;
    announce(db, on, thread, "comment.created").await
}

/// One comment of the target that is not deleted: its thread, author and time.
async fn comment(db: &mut PgConnection, on: &Target, id: Uuid) -> Result<(Uuid, Uuid, DateTime<Utc>, Option<String>)> {
    let found: Option<(Uuid, Uuid, DateTime<Utc>, Option<String>)> = sqlx::query_as(
        "select c.thread_id, c.author_id, c.created_at, c.created_via from comments c
         join comment_threads t on t.id = c.thread_id
         where t.project_id = $1 and t.target_type = $2 and t.target_id = $3 and c.id = $4 and c.deleted_at is null",
    )
    .bind(on.owner.project)
    .bind(on.kind())
    .bind(on.owner.id)
    .bind(id)
    .fetch_optional(db)
    .await?;
    found.ok_or_else(ApiError::not_found)
}

/// Edits one's own comment; nobody edits another's (FR-3.6.4, FR-3.6.9).
pub async fn edit(
    db: &mut PgConnection,
    by: &Actor,
    now: DateTime<Utc>,
    on: &Target,
    id: Uuid,
    body: &str,
) -> Result<api::Comment> {
    let (thread, author, created_at, via) = comment(&mut *db, on, id).await?;
    if Some(author) != by.user_id {
        return Err(ApiError::forbidden().detail("Only the author edits a comment"));
    }
    let text = said(body)?;
    sqlx::query("update comments set body_md = $2, edited_at = $3 where id = $1")
        .bind(id)
        .bind(text)
        .bind(now)
        .execute(&mut *db)
        .await?;
    let place = format!("in a comment on {}", on.title);
    let notice = mentions::Notice {
        by: Some(author),
        place: &place,
        data: json!({on.kind(): on.owner.id, "path": on.path}),
    };
    mentions::rebuild_comment(&mut *db, on.owner.project, id, text, notice, now).await?;
    announce(&mut *db, on, thread, "comment.edited").await?;
    let people = users::briefs(&mut *db, &[author]).await?;
    Ok(api::Comment {
        id,
        author: people
            .get(&author)
            .cloned()
            .ok_or_else(|| ApiError::server("a comment has no author"))?,
        body_md: text.to_string(),
        via_token: via,
        created_at,
        edited_at: Some(now),
    })
}

/// Deletes one's own comment, or any as an Owner or Admin (FR-3.6.4, FR-3.6.9).
pub async fn remove(
    db: &mut PgConnection,
    by: &Actor,
    now: DateTime<Utc>,
    on: &Target,
    id: Uuid,
    may_manage: bool,
) -> Result<()> {
    let (thread, author, _, _) = comment(&mut *db, on, id).await?;
    if Some(author) != by.user_id && !may_manage {
        return Err(ApiError::forbidden().detail("Only the author or an Owner or Admin deletes a comment"));
    }
    sqlx::query("update comments set deleted_at = $2, deleted_by = $3 where id = $1")
        .bind(id)
        .bind(now)
        .bind(by.user_id)
        .execute(&mut *db)
        .await?;
    sqlx::query("delete from mentions where source_type = 'comment' and source_id = $1")
        .bind(id)
        .execute(&mut *db)
        .await?;
    announce(db, on, thread, "comment.deleted").await
}

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    StrictJson(body): StrictJson<api::ThreadCreate>,
) -> Result<(StatusCode, Json<api::CommentThread>)> {
    let (mut change, found) = commentable(&state, actor, ip, &key, &name).await?;
    let on = of_doc(&found, &change.project.key);
    let text = said(&body.body)?;
    if let Some(anchor) = &body.anchor
        && !blocks::is_live(&mut change.tx, &on.owner, anchor.block_id).await?
    {
        return Err(ApiError::rule("comment.anchor").detail("The commented text is no longer in the doc"));
    }
    let anchor = body
        .anchor
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(ApiError::server)?;
    let quote: Option<String> = body
        .quote
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(|q| q.chars().take(2000).collect());
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into comment_threads (id, project_id, target_type, target_id, anchor, quote, created_by, created_at)
         values ($1, $2, 'doc', $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(found.project_id)
    .bind(found.id)
    .bind(anchor)
    .bind(quote)
    .bind(change.actor.user_id)
    .bind(change.now)
    .execute(&mut *change.tx)
    .await?;
    add(&mut change.tx, &change.actor, change.now, &on, id, text, vec![]).await?;
    Ok((StatusCode::CREATED, Json(finish(change, &on, id, "comment.created").await?)))
}

/// The thread must be one of this target's.
async fn belongs(db: &mut PgConnection, on: &Target, thread: Uuid) -> Result<()> {
    let found: Option<Uuid> = sqlx::query_scalar(
        "select id from comment_threads where project_id = $1 and target_type = $4 and target_id = $2 and id = $3",
    )
    .bind(on.owner.project)
    .bind(on.owner.id)
    .bind(thread)
    .bind(on.kind())
    .fetch_optional(db)
    .await?;
    found.map(drop).ok_or_else(ApiError::not_found)
}

pub async fn reply(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name, thread)): Path<(String, String, Uuid)>,
    StrictJson(body): StrictJson<api::CommentCreate>,
) -> Result<(StatusCode, Json<api::CommentThread>)> {
    let (mut change, found) = commentable(&state, actor, ip, &key, &name).await?;
    let on = of_doc(&found, &change.project.key);
    belongs(&mut change.tx, &on, thread).await?;
    let text = said(&body.body)?;
    let earlier: Vec<Uuid> = sqlx::query_scalar(
        "select author_id from comments where thread_id = $1 and deleted_at is null
         union select created_by from comment_threads where id = $1 and created_by is not null",
    )
    .bind(thread)
    .fetch_all(&mut *change.tx)
    .await?;
    add(&mut change.tx, &change.actor, change.now, &on, thread, text, earlier).await?;
    Ok((
        StatusCode::CREATED,
        Json(finish(change, &on, thread, "comment.created").await?),
    ))
}

pub async fn resolve(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name, thread)): Path<(String, String, Uuid)>,
) -> Result<Json<api::CommentThread>> {
    let (mut change, found) = commentable(&state, actor, ip, &key, &name).await?;
    let on = of_doc(&found, &change.project.key);
    belongs(&mut change.tx, &on, thread).await?;
    sqlx::query(
        "update comment_threads set state = 'resolved', resolved_by = $2, resolved_at = $3
         where id = $1 and state <> 'resolved'",
    )
    .bind(thread)
    .bind(change.actor.user_id)
    .bind(change.now)
    .execute(&mut *change.tx)
    .await?;
    Ok(Json(finish(change, &on, thread, "comment.resolved").await?))
}

pub async fn reopen(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name, thread)): Path<(String, String, Uuid)>,
) -> Result<Json<api::CommentThread>> {
    let (mut change, found) = commentable(&state, actor, ip, &key, &name).await?;
    let on = of_doc(&found, &change.project.key);
    belongs(&mut change.tx, &on, thread).await?;
    sqlx::query("update comment_threads set state = 'open', resolved_by = null, resolved_at = null where id = $1")
        .bind(thread)
        .execute(&mut *change.tx)
        .await?;
    Ok(Json(finish(change, &on, thread, "comment.reopened").await?))
}
