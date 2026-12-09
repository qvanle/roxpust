//! Projects, their members and gates, and who may do what in them.
pub mod access;
mod commands;
mod gates;
pub mod jobs;
pub mod keys;
pub mod members;
mod stream;

use crate::platform::routes::Api;
use crate::platform::state::AppState;
use axum::http::Method;

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/projects", commands::list)
        .on(Method::POST, "/v1/projects", commands::create)
        .on(Method::GET, "/v1/projects/{key}", commands::get)
        .on(Method::PATCH, "/v1/projects/{key}", commands::update)
        .on(Method::POST, "/v1/projects/{key}/archive", commands::archive)
        .on(Method::POST, "/v1/projects/{key}/restore", commands::restore)
        .on(Method::POST, "/v1/projects/{key}/delete", commands::delete)
        .on(Method::POST, "/v1/projects/{key}/cancel-deletion", commands::cancel_deletion)
        .on(Method::GET, "/v1/projects/{key}/audit", commands::audit_log)
        .on(Method::PUT, "/v1/me/prefs/{key}", commands::put_prefs)
        .on(Method::GET, "/v1/admin/projects", commands::list_all)
        .on(Method::GET, "/v1/projects/{key}/members", members::list)
        .on(Method::POST, "/v1/projects/{key}/members", members::add)
        .on(Method::PATCH, "/v1/projects/{key}/members/{userId}", members::change_role)
        .on(Method::DELETE, "/v1/projects/{key}/members/{userId}", members::remove)
        .on(Method::GET, "/v1/projects/{key}/invites", members::invites)
        .on(
            Method::DELETE,
            "/v1/projects/{key}/invites/{inviteId}",
            members::cancel_invite,
        )
        .on(Method::GET, "/v1/projects/{key}/events", stream::events)
        .on(Method::GET, "/v1/projects/{key}/gates", gates::list)
        .on(Method::PUT, "/v1/projects/{key}/gates/{gateNo}", gates::set_owner)
}
