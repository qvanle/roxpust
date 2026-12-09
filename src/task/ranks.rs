//! Where a story sits: its rank in its list (FR-3.3.2, FR-3.4.9) and which list, the backlog or a sprint (FR-3.3.4).
//! Every write quotes the story's version, so the first of two wins (FR-3.4.15).
use super::store::{self, Scope, Set};
use super::{Work, context, sprints, stories};
use crate::api::{StoryPlan, StoryRank};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::{self, StrictJson};
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::json;

/// Right above `before`, right under `after`, or to the top or bottom of the story's own list.
pub async fn rank(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    headers: HeaderMap,
    StrictJson(input): StrictJson<StoryRank>,
) -> Result<Response> {
    let wanted = json::if_match(&headers)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let given = [input.before.is_some(), input.after.is_some(), input.to.is_some()]
        .iter()
        .filter(|x| **x)
        .count();
    if given != 1 {
        return Err(ApiError::rule("validation.rank").detail("Give one of before, after or to"));
    }
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    stories::check_version(&row, wanted)?;
    stories::require_editable(&mut work.tx, &row).await?;
    let list = row.sprint_id;
    let key = match (&input.to, input.before.as_deref().or(input.after.as_deref())) {
        (Some(to), _) => match to.to_string().as_str() {
            "top" => store::top_key(&mut work.tx, project, list).await?,
            _ => store::bottom_key(&mut work.tx, project, list).await?,
        },
        (None, Some(named)) => {
            let other = store::require(&mut work.tx, project, named, Scope::Live, false, work.now).await?;
            if other.sprint_id != list {
                let r = context::reference(&work.project.key, other.number);
                return Err(ApiError::rule("story.rank").detail(format!("{r} is not in the same list")));
            }
            if other.id == row.id {
                return stories::answer(&mut work, row, StatusCode::OK).await;
            }
            if input.before.is_some() {
                store::key_before(&mut work.tx, project, list, &other.sort_key, Some(row.id)).await?
            } else {
                store::key_after(&mut work.tx, project, list, &other.sort_key, Some(row.id)).await?
            }
        }
        (None, None) => unreachable!("one was given"),
    };
    if key == row.sort_key {
        return stories::answer(&mut work, row, StatusCode::OK).await;
    }
    let after = store::update(
        &mut work.tx,
        &row,
        vec![Set::Text("sort_key", Some(key))],
        &work.actor,
        work.now,
    )
    .await?;
    stories::publish(&mut work.tx, project, "story.ranked", &after).await?;
    let reply = stories::answer(&mut work, after, StatusCode::OK).await?;
    work.tx.commit().await?;
    Ok(reply)
}

/// Into a sprint that is not closed, or back to the backlog; status and a pending approval go along (FR-3.4.14).
pub async fn plan(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    headers: HeaderMap,
    StrictJson(input): StrictJson<StoryPlan>,
) -> Result<Response> {
    let wanted = json::if_match(&headers)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    stories::check_version(&row, wanted)?;
    stories::require_editable(&mut work.tx, &row).await?;
    let sprint = input.sprint_id;
    if let Some(s) = sprint {
        sprints::require_open(&mut work.tx, project, s).await?;
    }
    if sprint == row.sprint_id && input.after.is_none() {
        return stories::answer(&mut work, row, StatusCode::OK).await;
    }
    let rank = stories::rank_for(&mut work, sprint, input.after.as_deref(), Some(row.id)).await?;
    let sets = vec![Set::Id("sprint_id", sprint), Set::Text("sort_key", Some(rank))];
    let moved = store::update(&mut work.tx, &row, sets, &work.actor, work.now).await?;
    if sprint != row.sprint_id {
        work.history(row.id, "planned", json!({"from": row.sprint_id, "to": sprint}))
            .await?;
    }
    stories::publish(&mut work.tx, project, "story.planned", &moved).await?;
    let reply = stories::answer(&mut work, moved, StatusCode::OK).await?;
    work.tx.commit().await?;
    Ok(reply)
}
