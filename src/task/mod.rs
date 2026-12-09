//! Task: stories and their parts, the backlog, gates and approvals, sprints and reports (FR-3).
mod activity;
pub mod approvals;
pub mod context;
pub mod description;
mod discussion;
pub mod export;
mod filters;
mod labels;
mod moves;
mod parts;
mod ranks;
pub mod reports;
pub mod sprints;
pub mod store;
mod stories;
pub mod trash;
pub use labels::all as labels_of;
pub use stories::{DESCRIPTION_MAX, Imported, TITLE_MAX, import_one, reading};

use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::Result;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use crate::project::access::{self, Action, ProjectRef};
use axum::http::Method;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use std::net::IpAddr;
use uuid::Uuid;

pub fn api(api: Api<AppState>) -> Api<AppState> {
    const STORIES: &str = "/v1/projects/{key}/stories";
    api.on(Method::GET, STORIES, stories::list)
        .on(Method::POST, STORIES, stories::create)
        .on(Method::GET, "/v1/projects/{key}/stories/summary", stories::summary)
        .on(Method::GET, "/v1/projects/{key}/stories/export.csv", export::backlog)
        .on(Method::GET, "/v1/projects/{key}/activity", activity::project)
        .on(Method::GET, "/v1/projects/{key}/stories/{story}", stories::get)
        .on(Method::PATCH, "/v1/projects/{key}/stories/{story}", stories::patch)
        .on(Method::DELETE, "/v1/projects/{key}/stories/{story}", stories::delete)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/restore", stories::restore)
        .on(Method::GET, "/v1/projects/{key}/stories/{story}/activity", activity::story)
        .on(
            Method::POST,
            "/v1/projects/{key}/stories/{story}/subtasks",
            parts::add_subtask,
        )
        .on(Method::PATCH, "/v1/projects/{key}/subtasks/{subtask}", parts::change_subtask)
        .on(Method::DELETE, "/v1/projects/{key}/subtasks/{subtask}", parts::remove_subtask)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/links", parts::link)
        .on(Method::DELETE, "/v1/projects/{key}/links/{link}", parts::unlink)
        .on(Method::GET, "/v1/projects/{key}/labels", labels::list)
        .on(Method::POST, "/v1/projects/{key}/labels", labels::create)
        .on(Method::PATCH, "/v1/projects/{key}/labels/{label}", labels::update)
        .on(Method::DELETE, "/v1/projects/{key}/labels/{label}", labels::delete)
        .on(Method::GET, "/v1/projects/{key}/statuses", stories::statuses)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/rank", ranks::rank)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/plan", ranks::plan)
        .on(Method::GET, "/v1/projects/{key}/filters", filters::list)
        .on(Method::POST, "/v1/projects/{key}/filters", filters::create)
        .on(Method::PATCH, "/v1/projects/{key}/filters/{filter}", filters::update)
        .on(Method::DELETE, "/v1/projects/{key}/filters/{filter}", filters::delete)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/move", moves::move_story)
        .on(Method::GET, "/v1/projects/{key}/approvals", approvals::list)
        .on(
            Method::POST,
            "/v1/projects/{key}/approvals/{approval}/approve",
            approvals::approve,
        )
        .on(
            Method::POST,
            "/v1/projects/{key}/approvals/{approval}/reject",
            approvals::reject,
        )
        .on(Method::GET, "/v1/projects/{key}/sprints", sprints::list)
        .on(Method::POST, "/v1/projects/{key}/sprints", sprints::create)
        .on(Method::GET, "/v1/projects/{key}/sprints/{sprint}", sprints::get)
        .on(Method::POST, "/v1/projects/{key}/sprints/{sprint}/start", sprints::start)
        .on(Method::POST, "/v1/projects/{key}/sprints/{sprint}/close", sprints::close)
        .on(Method::GET, "/v1/projects/{key}/sprints/{sprint}/burndown", reports::burndown)
        .on(Method::GET, "/v1/projects/{key}/sprints/{sprint}/reports", reports::list)
        .on(Method::GET, "/v1/projects/{key}/plans/{plan}/velocity", reports::velocity)
        .on(
            Method::GET,
            "/v1/projects/{key}/stories/{story}/description",
            description::read,
        )
        .on(
            Method::PUT,
            "/v1/projects/{key}/stories/{story}/description",
            description::write,
        )
        .on(Method::GET, "/v1/projects/{key}/stories/{story}/threads", discussion::list)
        .on(Method::POST, "/v1/projects/{key}/stories/{story}/threads", discussion::start)
        .on(
            Method::POST,
            "/v1/projects/{key}/stories/{story}/threads/{thread}/replies",
            discussion::reply,
        )
        .on(
            Method::PATCH,
            "/v1/projects/{key}/stories/{story}/comments/{comment}",
            discussion::edit,
        )
        .on(
            Method::DELETE,
            "/v1/projects/{key}/stories/{story}/comments/{comment}",
            discussion::delete,
        )
        .on(Method::GET, "/v1/projects/{key}/board-prefs", sprints::board_prefs)
        .on(Method::PUT, "/v1/projects/{key}/board-prefs", sprints::set_board_prefs)
}

/// The contract's length rule on a text field: 400 before any business rule, as the prototype's bean validation.
pub fn sized(field: &str, text: &str, min: usize, max: usize) -> Result<()> {
    let n = text.encode_utf16().count();
    if n < min || n > max {
        return Err(crate::platform::error::ApiError::invalid_field(field, "size"));
    }
    Ok(())
}

/// One change by one caller: the project they may change, and the transaction the change happens in.
pub struct Work {
    pub tx: Transaction<'static, Postgres>,
    pub project: ProjectRef,
    pub actor: Actor,
    pub ip: IpAddr,
    pub now: DateTime<Utc>,
}

impl Work {
    pub async fn begin(state: &AppState, actor: Actor, ip: IpAddr, key: &str, action: Action) -> Result<Work> {
        let project = access::resolve(&state.pool, &actor, key).await?;
        project.require(&actor, action)?;
        Ok(Work {
            tx: state.pool.begin().await?,
            project,
            actor,
            ip,
            now: state.clock.now(),
        })
    }

    /// The token's name, when the change comes through one.
    pub fn via(&self) -> Option<String> {
        self.actor.token.as_ref().map(|t| t.name.clone())
    }

    pub fn may(&self, action: Action) -> bool {
        self.project.require(&self.actor, action).is_ok()
    }

    pub async fn audit(&mut self, action: &str, kind: &str, target: Uuid, data: Value) -> Result<()> {
        audit::Entry::new(Some(&self.actor), action)
            .project(self.project.id)
            .target(kind, target)
            .data(data)
            .ip(self.ip)
            .record(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// A row of the story's history.
    pub async fn history(&mut self, story: Uuid, kind: &str, data: Value) -> Result<()> {
        activity::add(&mut self.tx, self.project.id, story, &self.actor, kind, data, self.now).await
    }
}

/// Each story's pending approval, for "Waiting for <owner>" on cards (FR-3.2.4).
pub async fn approvals_waiting(
    db: &mut sqlx::PgConnection,
    project: &ProjectRef,
    stories: Vec<crate::api::Story>,
) -> Result<Vec<crate::api::Story>> {
    approvals::waiting(db, project, stories).await
}
