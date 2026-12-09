//! Gate approvals (FR-3.2): the rows, the Waiting list (FR-3.2.9), approve and reject (FR-3.2.5, FR-3.2.8), the
//! bell's count, and handing pending ones to a gate's new owner (FR-3.2.10).
use super::store::{self, Scope, StoryRow};
use super::{Work, context, moves, stories};
use crate::api::{Approval, ApprovalDecision, ApprovalList, ApprovalState, MoveResult, Story};
use crate::identity::users;
use crate::notify;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{Action, ProjectRef};
use crate::wiki::comments;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::{PgConnection, PgExecutor};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ApprovalRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub story_id: Uuid,
    pub gate_no: i16,
    pub from_status: String,
    pub to_status: String,
    pub requested_by: Option<Uuid>,
    pub requested_via: Option<String>,
    pub requested_at: DateTime<Utc>,
    pub owner_user_id: Option<Uuid>,
    pub state: String,
    pub decided_by: Option<Uuid>,
    pub decided_at: Option<DateTime<Utc>>,
    pub note: Option<String>,
}

impl ApprovalRow {
    pub fn pending(&self) -> bool {
        self.state == "pending"
    }
}

const COLUMNS: &str = "a.id, a.project_id, a.story_id, a.gate_no, a.from_status, a.to_status, a.requested_by, a.requested_via,
    a.requested_at, a.owner_user_id, a.state, a.decided_by, a.decided_at, a.note";

pub async fn find(db: &mut PgConnection, project: Uuid, id: Uuid, lock: bool) -> Result<Option<ApprovalRow>> {
    let sql = format!(
        "select {COLUMNS} from approvals a where a.project_id = $1 and a.id = $2{}",
        if lock { " for update" } else { "" }
    );
    Ok(sqlx::query_as(&sql).bind(project).bind(id).fetch_optional(db).await?)
}

pub async fn pending(db: &mut PgConnection, story: Uuid) -> Result<Option<ApprovalRow>> {
    Ok(sqlx::query_as(&format!(
        "select {COLUMNS} from approvals a where a.story_id = $1 and a.state = 'pending'"
    ))
    .bind(story)
    .fetch_optional(db)
    .await?)
}

async fn pending_of(db: &mut PgConnection, stories: &[Uuid]) -> Result<HashMap<Uuid, ApprovalRow>> {
    let rows: Vec<ApprovalRow> = sqlx::query_as(&format!(
        "select {COLUMNS} from approvals a where a.story_id = any($1) and a.state = 'pending'"
    ))
    .bind(stories)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|a| (a.story_id, a)).collect())
}

pub async fn insert(db: &mut PgConnection, a: &ApprovalRow) -> Result<()> {
    sqlx::query(
        "insert into approvals (id, project_id, story_id, gate_no, from_status, to_status, requested_by, requested_via,
                                requested_at, owner_user_id, state, decided_by, decided_at, note)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(a.id)
    .bind(a.project_id)
    .bind(a.story_id)
    .bind(a.gate_no)
    .bind(&a.from_status)
    .bind(&a.to_status)
    .bind(a.requested_by)
    .bind(&a.requested_via)
    .bind(a.requested_at)
    .bind(a.owner_user_id)
    .bind(&a.state)
    .bind(a.decided_by)
    .bind(a.decided_at)
    .bind(&a.note)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn decide(
    db: &mut PgConnection,
    id: Uuid,
    state: &str,
    by: Option<Uuid>,
    at: DateTime<Utc>,
    note: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "update approvals set state = $2, decided_by = $3, decided_at = $4, note = $5 where id = $1 and state = 'pending'",
    )
    .bind(id)
    .bind(state)
    .bind(by)
    .bind(at)
    .bind(note)
    .execute(db)
    .await?;
    Ok(())
}

/// An approval event: `users` names the approvers it concerns, so their own streams carry it and the bell's count
/// of approvals waiting follows.
pub async fn announce(db: &mut PgConnection, a: &ApprovalRow, kind: &str, approvers: &[Option<Uuid>]) -> Result<()> {
    let mut users: Vec<String> = approvers.iter().flatten().map(Uuid::to_string).collect();
    users.dedup();
    let payload = json!({"id": a.id, "story": a.story_id, "users": users});
    events::publish(db, Some(a.project_id), "approval", kind, payload).await?;
    Ok(())
}

/// The caller decides an approval: the gate's owner, or an Owner or Admin when the gate has none (FR-3.2.5).
pub fn can_decide(actor: &Actor, project: &ProjectRef, a: &ApprovalRow) -> bool {
    if !a.pending() {
        return false;
    }
    match a.owner_user_id {
        Some(owner) => Some(owner) == actor.user_id && project.require(actor, Action::EditContent).is_ok(),
        None => project.require(actor, Action::ManageContent).is_ok(),
    }
}

fn state_of(text: &str) -> ApprovalState {
    text.parse().unwrap_or(ApprovalState::Pending)
}

fn status(text: &str) -> crate::api::StoryStatus {
    text.parse().unwrap_or(crate::api::StoryStatus::Idea)
}

/// Approvals as the API shows them, with their stories, people and, for pending ones, blockers (FR-3.2.15).
pub async fn to_api(
    db: &mut PgConnection,
    project: &ProjectRef,
    rows: Vec<ApprovalRow>,
    decides: impl Fn(&ApprovalRow) -> Option<bool>,
) -> Result<Vec<Approval>> {
    let mut ids: Vec<Uuid> = rows.iter().map(|a| a.story_id).collect();
    ids.sort();
    ids.dedup();
    let found: HashMap<Uuid, StoryRow> = store::by_ids(db, project.id, &ids)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let mut people: Vec<Uuid> = rows
        .iter()
        .flat_map(|a| [a.owner_user_id, a.requested_by, a.decided_by])
        .flatten()
        .collect();
    people.sort();
    people.dedup();
    let people = users::briefs(&mut *db, &people).await?;
    let user = |id: Option<Uuid>| id.and_then(|u| people.get(&u).cloned());
    let mut out = Vec::with_capacity(rows.len());
    for a in rows {
        let Some(story) = found.get(&a.story_id) else {
            continue;
        };
        let blockers = if a.pending() {
            store::blockers(db, project.id, a.story_id).await?
        } else {
            Vec::new()
        };
        out.push(Approval {
            blocked: Some(!blockers.is_empty()),
            blocked_by: blockers.iter().map(|b| stories::brief(&project.key, b)).collect(),
            can_decide: decides(&a),
            decided_at: a.decided_at,
            decided_by: user(a.decided_by),
            from_status: status(&a.from_status),
            gate: a.gate_no.into(),
            id: a.id,
            note: a.note.clone(),
            owner: user(a.owner_user_id),
            requested_at: a.requested_at,
            requested_by: user(a.requested_by),
            requested_via: a.requested_via.clone(),
            state: state_of(&a.state),
            story: stories::brief(&project.key, story),
            to_status: status(&a.to_status),
        });
    }
    Ok(out)
}

/// Each story's pending approval, for "Waiting for <owner>" on cards (FR-3.2.4).
pub async fn waiting(db: &mut PgConnection, project: &ProjectRef, mut list: Vec<Story>) -> Result<Vec<Story>> {
    let ids: Vec<Uuid> = list.iter().map(|s| s.id).collect();
    let mut found = pending_of(db, &ids).await?;
    if found.is_empty() {
        return Ok(list);
    }
    let rows: Vec<ApprovalRow> = found.drain().map(|(_, a)| a).collect();
    let shown = to_api(db, project, rows, |_| None).await?;
    let mut by_story: HashMap<Uuid, Approval> = shown.into_iter().map(|a| (a.story.id, a)).collect();
    for story in &mut list {
        if let Some(mut a) = by_story.remove(&story.id) {
            // a card's "Waiting for" needs no blockers
            a.blocked = None;
            a.blocked_by = Vec::new();
            story.waiting = Some(a);
        }
    }
    Ok(list)
}

/// Pending approvals a user owns, on live stories in active projects they are still in.
pub async fn waiting_on(db: impl PgExecutor<'_>, user: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "select count(*) from approvals a
         join stories s on s.id = a.story_id and s.deleted_at is null
         join projects p on p.id = a.project_id and p.state = 'active'
         join memberships m on m.project_id = a.project_id and m.user_id = a.owner_user_id
         where a.owner_user_id = $1 and a.state = 'pending'",
    )
    .bind(user)
    .fetch_one(db)
    .await?)
}

/// A gate's new owner takes its waiting approvals, and hears about each (FR-3.2.10).
pub async fn hand_over(
    db: &mut PgConnection,
    project: Uuid,
    key: &str,
    gate: i16,
    owner: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<()> {
    if gate < 2 {
        return Ok(());
    }
    let before: Vec<ApprovalRow> = sqlx::query_as(&format!(
        "select {COLUMNS} from approvals a where a.project_id = $1 and a.gate_no = $2 and a.state = 'pending' for update"
    ))
    .bind(project)
    .bind(gate)
    .fetch_all(&mut *db)
    .await?;
    for a in before {
        sqlx::query("update approvals set owner_user_id = $2 where id = $1")
            .bind(a.id)
            .bind(owner)
            .execute(&mut *db)
            .await?;
        announce(&mut *db, &a, "approval.handed_over", &[a.owner_user_id, owner]).await?;
        if let Some(to) = owner {
            let s = store::by_id(&mut *db, project, a.story_id).await?;
            let reference = context::reference(key, s.number);
            let text = format!(
                "You now own Gate {}: {reference} waits for your approval to {}",
                a.gate_no,
                moves::label(&a.to_status)
            );
            let data = json!({"path": format!("/task/{reference}"), "targetType": "story", "targetId": s.id});
            notify::create(&mut *db, &[to], Some(project), "approval_requested", &text, data, now).await?;
        }
    }
    Ok(())
}

// ---- the API

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ApprovalList>> {
    let params = stories::params(raw.as_deref())?;
    let get = |name: &str| params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let state_wanted = get("state").filter(|s| !s.is_empty()).unwrap_or("pending");
    if !["pending", "approved", "rejected", "cancelled", "self_approved", "all"].contains(&state_wanted) {
        return Err(ApiError::invalid_field("state", "pattern"));
    }
    let story = match get("story").filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(r) => Some(
            store::require(&mut db, project.id, r, Scope::WithDeleted, false, state.clock.now())
                .await?
                .id,
        ),
    };
    let rows: Vec<ApprovalRow> = sqlx::query_as(&format!(
        "select {COLUMNS} from approvals a join stories s on s.id = a.story_id
         where a.project_id = $1 and ($2 = 'all' or a.state = $2) and ($3::uuid is null or a.story_id = $3)
           and s.deleted_at is null
         order by a.requested_at, a.id"
    ))
    .bind(project.id)
    .bind(state_wanted)
    .bind(story)
    .fetch_all(&mut *db)
    .await?;
    let items = to_api(&mut db, &project, rows, |a| Some(can_decide(&actor, &project, a))).await?;
    Ok(Json(ApprovalList { items }))
}

/// The body is optional: none, or an empty one, decides without a note.
fn decision(body: &Bytes) -> Result<ApprovalDecision> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(ApprovalDecision { note: None });
    }
    json::parse(body)
}

fn note(text: Option<&str>) -> Result<Option<String>> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(t) if t.chars().count() > 2000 => {
            Err(ApiError::rule("validation.too_long").detail("A note has at most 2,000 characters"))
        }
        Some(t) => Ok(Some(t.to_string())),
    }
}

/// The approval, locked, if the caller may decide it now.
async fn decidable(work: &mut Work, id: Uuid, verb: &str) -> Result<(ApprovalRow, StoryRow)> {
    let a = find(&mut work.tx, work.project.id, id, true)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !a.pending() {
        return Err(ApiError::conflict("approval.decided").detail("This approval was already decided"));
    }
    if !can_decide(&work.actor, &work.project, &a) {
        return Err(ApiError::forbidden().detail(format!("Only the gate's owner {verb} it")));
    }
    let s = store::require(
        &mut work.tx,
        work.project.id,
        &a.story_id.to_string(),
        Scope::Live,
        true,
        work.now,
    )
    .await?;
    Ok((a, s))
}

/// The story and the approval as they are now, as the answer to a move or a decision.
pub async fn result(work: &mut Work, story: StoryRow, approval: Option<Uuid>) -> Result<MoveResult> {
    let v = stories::view(&mut work.tx, &work.actor, &work.project, story).await?;
    let full = stories::full(&mut work.tx, &work.project, v, work.now).await?;
    let story = waiting(&mut work.tx, &work.project, vec![full]).await?.remove(0);
    let approval = match approval {
        None => None,
        Some(id) => {
            let row = find(&mut work.tx, work.project.id, id, false)
                .await?
                .ok_or_else(ApiError::not_found)?;
            let (actor, project) = (work.actor.clone(), work.project.clone());
            to_api(&mut work.tx, &work.project, vec![row], |a| {
                Some(can_decide(&actor, &project, a))
            })
            .await?
            .pop()
        }
    };
    Ok(MoveResult { approval, story })
}

pub async fn approve(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    body: Bytes,
) -> Result<Response> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::Read).await?;
    let (a, s) = decidable(&mut work, id, "approves").await?;
    stories::require_editable(&mut work.tx, &s).await?;
    if s.status != a.from_status {
        // the story moved since this was asked: it is cancelled, and that stays (the prototype's rollback lost it)
        decide(
            &mut work.tx,
            a.id,
            "cancelled",
            work.actor.user_id,
            work.now,
            Some("The story moved meanwhile"),
        )
        .await?;
        work.tx.commit().await?;
        return Err(ApiError::conflict("approval.stale").detail("The story moved since this was asked"));
    }
    let n = note(decision(&body)?.note.as_deref())?;
    decide(&mut work.tx, a.id, "approved", work.actor.user_id, work.now, n.as_deref()).await?;
    let moved = moves::apply(&mut work, &s, &a.to_status).await?;
    let mut data = json!({"gate": a.gate_no, "from": a.from_status, "to": a.to_status});
    if let Some(n) = &n {
        data["note"] = json!(n);
    }
    work.history(s.id, "approved", data).await?;
    let audit = json!({"ref": context::reference(&work.project.key, s.number), "gate": a.gate_no, "to": a.to_status});
    work.audit("approval.approved", "story", s.id, audit).await?;
    announce(&mut work.tx, &a, "approval.approved", &[a.owner_user_id]).await?;
    let out = result(&mut work, moved, Some(a.id)).await?;
    work.tx.commit().await?;
    Ok((StatusCode::OK, Json(out)).into_response())
}

pub async fn reject(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    body: Bytes,
) -> Result<Response> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::Read).await?;
    let (a, s) = decidable(&mut work, id, "rejects").await?;
    let n = note(decision(&body)?.note.as_deref())?;
    decide(&mut work.tx, a.id, "rejected", work.actor.user_id, work.now, n.as_deref()).await?;
    let mut data = json!({"gate": a.gate_no, "from": a.from_status, "to": a.to_status});
    if let Some(n) = &n {
        data["note"] = json!(n);
        // the note becomes the rejecter's comment on the story (FR-3.2.5)
        let on = discussion(&work.project, &s);
        comments::start(&mut work.tx, &work.actor, work.now, &on, n).await?;
    }
    work.history(s.id, "rejected", data).await?;
    let audit = json!({"ref": context::reference(&work.project.key, s.number), "gate": a.gate_no, "to": a.to_status});
    work.audit("approval.rejected", "story", s.id, audit).await?;
    let after = store::update(&mut work.tx, &s, Vec::new(), &work.actor, work.now).await?;
    stories::publish(&mut work.tx, work.project.id, "story.updated", &after).await?;
    announce(&mut work.tx, &a, "approval.rejected", &[a.owner_user_id]).await?;
    let out = result(&mut work, after, Some(a.id)).await?;
    work.tx.commit().await?;
    Ok((StatusCode::OK, Json(out)).into_response())
}

/// A story as the target of comment threads, which the wiki keeps (FR-3.6.4).
pub fn discussion(project: &ProjectRef, s: &StoryRow) -> comments::Target {
    let reference = context::reference(&project.key, s.number);
    comments::Target {
        owner: stories::owner(project, s),
        title: format!("{reference}: {}", s.title()),
        path: format!("/task/{reference}"),
    }
}
