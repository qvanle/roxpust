//! A story's status: one step forward through each gate, asking its owner (FR-3.2.2 to FR-3.2.4), or back to any
//! earlier status with a reason (FR-3.2.7). Every move quotes the story's version, so the first of two wins (FR-3.4.15).
use super::approvals::{self, ApprovalRow};
use super::store::{self, Scope, Set, StoryRow};
use super::{Work, context, stories};
use crate::api::StoryMove;
use crate::notify;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::{self, StrictJson};
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use uuid::Uuid;

/// A status as people read it: Idea, Refining, …
pub fn label(status: &str) -> String {
    let mut out = status.to_string();
    if let Some(first) = out.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    out
}

/// 409 naming where the story is now, so the board can show its real place (FR-3.4.15).
fn stale(row: &StoryRow) -> ApiError {
    ApiError::conflict("version.conflict").detail(format!("Someone else moved it first; it is now in {}", row.status))
}

/// The status changes: Done stamps when, for velocity and Ready-to-Done (FR-3.5.3, FR-3.5.7).
pub async fn apply(work: &mut Work, row: &StoryRow, to: &str) -> Result<StoryRow> {
    let done_at = (to == "done").then_some(work.now);
    let sets = vec![Set::Text("status", Some(to.to_string())), Set::At("done_at", done_at)];
    let moved = store::update(&mut work.tx, row, sets, &work.actor, work.now).await?;
    work.history(row.id, "status", json!({"from": row.status, "to": to})).await?;
    stories::publish(&mut work.tx, work.project.id, "story.moved", &moved).await?;
    // stories this one blocks change their Blocked mark when it reaches or leaves Done (FR-3.1.7)
    if to == "done" || row.status == "done" {
        let blocked: Vec<Uuid> =
            sqlx::query_scalar("select to_story_id from story_links where from_story_id = $1 and kind = 'blocks'")
                .bind(row.id)
                .fetch_all(&mut *work.tx)
                .await?;
        for other in blocked {
            events::publish(
                &mut work.tx,
                Some(work.project.id),
                "story",
                "story.updated",
                json!({"id": other}),
            )
            .await?;
        }
    }
    Ok(moved)
}

async fn ask(work: &mut Work, row: &StoryRow, a: &ApprovalRow, owner: Uuid) -> Result<()> {
    if Some(owner) == work.actor.user_id {
        return Ok(());
    }
    let who: Option<String> = match work.actor.user_id {
        Some(me) => {
            sqlx::query_scalar("select display_name from users where id = $1")
                .bind(me)
                .fetch_optional(&mut *work.tx)
                .await?
        }
        None => None,
    };
    let reference = context::reference(&work.project.key, row.number);
    let text = format!(
        "{} asks you to approve {reference} to {} (Gate {})",
        who.as_deref().unwrap_or("Someone"),
        label(&a.to_status),
        a.gate_no
    );
    let data = json!({"path": format!("/task/{reference}"), "targetType": "story", "targetId": row.id});
    notify::create(
        &mut work.tx,
        &[owner],
        Some(work.project.id),
        "approval_requested",
        &text,
        data,
        work.now,
    )
    .await?;
    Ok(())
}

/// Back to any earlier status, with the reason; a waiting approval is cancelled (FR-3.2.7, FR-3.2.14).
async fn back(work: &mut Work, row: &StoryRow, to: &str, comment: Option<&str>) -> Result<StoryRow> {
    let why = comment
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| ApiError::rule("move.comment_required").detail("Say why it moves back"))?;
    if why.chars().count() > 20_000 {
        return Err(ApiError::rule("validation.too_long").detail("A comment has at most 20,000 characters"));
    }
    if let Some(a) = approvals::pending(&mut work.tx, row.id).await? {
        approvals::decide(
            &mut work.tx,
            a.id,
            "cancelled",
            work.actor.user_id,
            work.now,
            Some("Moved back"),
        )
        .await?;
        let data = json!({"gate": a.gate_no, "from": a.from_status, "to": a.to_status});
        work.history(row.id, "cancelled", data).await?;
        approvals::announce(&mut work.tx, &a, "approval.cancelled", &[a.owner_user_id]).await?;
    }
    let moved = apply(work, row, to).await?;
    work.history(row.id, "moved_back", json!({"from": row.status, "to": to, "comment": why}))
        .await?;
    let data = json!({"ref": context::reference(&work.project.key, row.number), "from": row.status, "to": to});
    work.audit("story.moved_back", "story", row.id, data).await?;
    Ok(moved)
}

pub async fn move_story(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    headers: HeaderMap,
    StrictJson(input): StrictJson<StoryMove>,
) -> Result<Response> {
    if let Some(c) = &input.comment {
        super::sized("comment", c, 0, 20_000)?;
    }
    let wanted = json::if_match(&headers)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    if wanted.is_some_and(|v| v != row.version) {
        return Err(stale(&row));
    }
    stories::require_editable(&mut work.tx, &row).await?;
    let to = input.to_status.to_string();
    let from = context::order(&row.status);
    let target = context::order(&to);
    if target == from {
        let out = approvals::result(&mut work, row, None).await?;
        return Ok((StatusCode::OK, Json(out)).into_response());
    }
    if target < from {
        let moved = back(&mut work, &row, &to, input.comment.as_deref()).await?;
        let out = approvals::result(&mut work, moved, None).await?;
        work.tx.commit().await?;
        return Ok((StatusCode::OK, Json(out)).into_response());
    }
    if target != from + 1 {
        return Err(ApiError::rule("status.one_step").detail("Move one step at a time"));
    }
    if approvals::pending(&mut work.tx, row.id).await?.is_some() {
        return Err(ApiError::conflict("approval.pending").detail("Already waiting for approval"));
    }
    let gate = context::GATE[from] as i16;
    let owner: Option<Uuid> = sqlx::query_scalar("select owner_user_id from gates where project_id = $1 and gate_no = $2")
        .bind(project)
        .bind(gate)
        .fetch_optional(&mut *work.tx)
        .await?
        .flatten();
    let me = work.actor.user_id;
    let own = me.is_some() && owner == me || owner.is_none() && work.may(Action::ManageContent);
    let a = ApprovalRow {
        id: Uuid::new_v4(),
        project_id: project,
        story_id: row.id,
        gate_no: gate,
        from_status: row.status.clone(),
        to_status: to.clone(),
        requested_by: me,
        requested_via: work.via(),
        requested_at: work.now,
        owner_user_id: owner,
        state: if own { "self_approved" } else { "pending" }.into(),
        decided_by: if own { me } else { None },
        decided_at: own.then_some(work.now),
        note: None,
    };
    approvals::insert(&mut work.tx, &a).await?;
    let audit = json!({"ref": context::reference(&work.project.key, row.number), "gate": gate, "from": row.status, "to": to});
    if own {
        let moved = apply(&mut work, &row, &to).await?;
        work.history(row.id, "self_approved", json!({"gate": gate, "from": row.status, "to": to}))
            .await?;
        work.audit("approval.self_approved", "story", row.id, audit).await?;
        let out = approvals::result(&mut work, moved, Some(a.id)).await?;
        work.tx.commit().await?;
        return Ok((StatusCode::OK, Json(out)).into_response());
    }
    let owner_text = owner.map(|o| o.to_string()).unwrap_or_default();
    let data = json!({"gate": gate, "from": row.status, "to": to, "owner": owner_text});
    work.history(row.id, "approval_requested", data).await?;
    work.audit("approval.requested", "story", row.id, audit).await?;
    // the card now shows "Waiting for"
    let after = store::update(&mut work.tx, &row, Vec::new(), &work.actor, work.now).await?;
    stories::publish(&mut work.tx, project, "story.updated", &after).await?;
    approvals::announce(&mut work.tx, &a, "approval.requested", &[owner]).await?;
    if let Some(o) = owner {
        ask(&mut work, &row, &a, o).await?;
    }
    let out = approvals::result(&mut work, after, Some(a.id)).await?;
    work.tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(out)).into_response())
}
