//! The wiki: the doc tree and its chain rules, Archive and Trash, and templates.
mod bin;
mod commands;
pub mod comments;
pub mod content;
mod diff;
mod doc;
mod export;
mod guard;
mod history;
pub mod import;
pub mod jobs;
mod markdown_api;
mod mentions;
mod pages;
mod slugs;
mod templates;
mod tree;

use crate::blocks;
use crate::platform::error::Result;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use axum::http::Method;
pub use commands::{Change, create_cycle};
pub use markdown_api::append_review;
pub use mentions::rebuild_story as rebuild_story_mentions;
pub use pages::successor;
use sqlx::PgConnection;
use uuid::Uuid;

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/projects/{key}/docs/tree", tree::tree)
        .on(Method::PUT, "/v1/projects/{key}/docs/expanded", tree::set_expanded)
        .on(Method::GET, "/v1/projects/{key}/docs/recent", tree::recent)
        .on(Method::GET, "/v1/projects/{key}/docs/archived", bin::archived)
        .on(Method::POST, "/v1/projects/{key}/docs", commands::create)
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}", tree::get)
        .on(Method::PATCH, "/v1/projects/{key}/docs/{doc}", commands::update)
        .on(Method::DELETE, "/v1/projects/{key}/docs/{doc}", bin::delete)
        .on(Method::PUT, "/v1/projects/{key}/docs/{doc}/content", markdown_api::write)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/move", commands::move_doc)
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/activity", tree::activity)
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/export", export::export)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/dailies", commands::daily)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/ratify", commands::ratify)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/archive", bin::archive)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/unarchive", bin::unarchive)
        .on(Method::GET, "/v1/projects/{key}/trash", bin::trash)
        .on(Method::DELETE, "/v1/projects/{key}/trash", bin::empty)
        .on(Method::POST, "/v1/projects/{key}/trash/{id}/restore", bin::restore)
        .on(Method::GET, "/v1/projects/{key}/templates", templates::list)
        .on(Method::PUT, "/v1/projects/{key}/templates/{template}", templates::save)
        .on(Method::DELETE, "/v1/projects/{key}/templates/{template}", templates::reset)
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/versions", history::list)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/versions", history::save)
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/versions/{version}", history::get)
        .on(
            Method::POST,
            "/v1/projects/{key}/docs/{doc}/versions/{version}/restore",
            history::restore,
        )
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/diff", history::compare)
        .on(
            Method::GET,
            "/v1/projects/{key}/docs/{doc}/snapshots",
            history::list_snapshots,
        )
        .on(
            Method::GET,
            "/v1/projects/{key}/docs/{doc}/snapshots/{snapshot}",
            history::get_snapshot,
        )
        .on(
            Method::POST,
            "/v1/projects/{key}/docs/{doc}/snapshots/{snapshot}/restore",
            history::restore_snapshot,
        )
        .on(Method::GET, "/v1/projects/{key}/docs/{doc}/threads", comments::list)
        .on(Method::POST, "/v1/projects/{key}/docs/{doc}/threads", comments::create)
        .on(
            Method::POST,
            "/v1/projects/{key}/docs/{doc}/threads/{thread}/comments",
            comments::reply,
        )
        .on(
            Method::POST,
            "/v1/projects/{key}/docs/{doc}/threads/{thread}/resolve",
            comments::resolve,
        )
        .on(
            Method::POST,
            "/v1/projects/{key}/docs/{doc}/threads/{thread}/reopen",
            comments::reopen,
        )
}

/// The body of a doc, as the blocks name it.
fn owner(of: &doc::Doc, key: &str) -> blocks::Owner {
    blocks::Owner::doc(of.project_id, key, of.id)
}

/// The doc and every doc under it, the doc first.
async fn subtree(db: &mut PgConnection, project: Uuid, root: Uuid) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "with recursive down(id, depth) as (
             select id, 0 from docs where project_id = $1 and id = $2
             union all
             select c.id, down.depth + 1 from docs c join down on c.parent_id = down.id
             where c.project_id = $1 and down.depth < 50)
         select id from down order by depth",
    )
    .bind(project)
    .bind(root)
    .fetch_all(db)
    .await?)
}
