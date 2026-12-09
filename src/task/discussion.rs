//! Comments on a story (FR-3.6.4): anyone who may comment, Guests included, starts threads and replies; authors edit and
//! delete their own; Owners and Admins delete anyone's but edit only their own (FR-3.6.9). The wiki keeps the threads.
use super::store::{self, Scope};
use super::{Work, approvals, sized, stories};
use crate::api::{Comment, CommentCreate, CommentThread, CommentThreadList};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use crate::wiki::comments::{self, Target};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

/// The contract's size first, then the rule that a comment says something.
fn body(text: &str) -> Result<&str> {
    sized("body", text, 1, 20_000)?;
    if text.trim().is_empty() {
        return Err(ApiError::rule("validation.body").detail("A comment needs some text"));
    }
    Ok(text)
}

/// The change and the story's discussion, for someone who may comment on it.
async fn on(state: &AppState, actor: Actor, ip: std::net::IpAddr, key: &str, reference: &str) -> Result<(Work, Target)> {
    let mut work = Work::begin(state, actor, ip, key, Action::Comment).await?;
    let row = store::require(&mut work.tx, work.project.id, reference, Scope::Live, false, work.now).await?;
    let target = approvals::discussion(&work.project, &row);
    Ok((work, target))
}

async fn thread(work: Work, on: &Target, id: Uuid) -> Result<(StatusCode, Json<CommentThread>)> {
    let mut work = work;
    let found = comments::load(&mut work.tx, on, Some(id)).await?.pop();
    work.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(found.ok_or_else(ApiError::not_found)?)))
}

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, reference)): Path<(String, String)>,
) -> Result<Json<CommentThreadList>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let row = store::require(&mut db, project.id, &reference, Scope::Live, false, state.clock.now()).await?;
    let items = comments::load(&mut db, &approvals::discussion(&project, &row), None).await?;
    Ok(Json(CommentThreadList { items }))
}

pub async fn start(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    StrictJson(input): StrictJson<CommentCreate>,
) -> Result<(StatusCode, Json<CommentThread>)> {
    let text = body(&input.body)?;
    let (mut work, target) = on(&state, actor, ip, &key, &reference).await?;
    let id = comments::start(&mut work.tx, &work.actor, work.now, &target, text).await?;
    thread(work, &target, id).await
}

pub async fn reply(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference, id)): Path<(String, String, Uuid)>,
    StrictJson(input): StrictJson<CommentCreate>,
) -> Result<(StatusCode, Json<CommentThread>)> {
    let text = body(&input.body)?;
    let (mut work, target) = on(&state, actor, ip, &key, &reference).await?;
    comments::answer(&mut work.tx, &work.actor, work.now, &target, id, text).await?;
    thread(work, &target, id).await
}

pub async fn edit(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference, id)): Path<(String, String, Uuid)>,
    StrictJson(input): StrictJson<CommentCreate>,
) -> Result<Json<Comment>> {
    let text = body(&input.body)?;
    let (mut work, target) = on(&state, actor, ip, &key, &reference).await?;
    let comment = comments::edit(&mut work.tx, &work.actor, work.now, &target, id, text).await?;
    work.tx.commit().await?;
    Ok(Json(comment))
}

pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference, id)): Path<(String, String, Uuid)>,
) -> Result<StatusCode> {
    let (mut work, target) = on(&state, actor, ip, &key, &reference).await?;
    let manage = work.may(Action::ManageContent);
    comments::remove(&mut work.tx, &work.actor, work.now, &target, id, manage).await?;
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
