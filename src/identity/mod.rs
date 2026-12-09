//! Sign-in, sessions, CSRF, the bootstrap admin, API tokens and users.
mod admin;
pub mod auth;
mod bootstrap;
pub mod handles;
pub mod jobs;
mod me;
mod oidc;
pub mod password;
pub mod session;
mod signin;
pub mod tokens;
pub mod users;

use crate::platform::ratelimit::RateLimiter;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use axum::Router;
use axum::http::Method;
use axum::routing::{get, post};

/// What identity keeps in memory, per instance.
#[derive(Default)]
pub struct Identity {
    limiter: RateLimiter,
    verified: tokens::Verified,
    lockout: bootstrap::Lockout,
    lockouts: password::Lockouts,
    provider: oidc::Provider,
}

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(Method::GET, "/v1/me", me::get)
        .on(Method::PATCH, "/v1/me", me::update)
        .on(Method::POST, "/v1/me/sign-out-everywhere", me::sign_out_everywhere)
        .on(Method::POST, "/v1/me/password", me::change_password)
        .on(Method::GET, "/v1/me/tokens", tokens::list)
        .on(Method::POST, "/v1/me/tokens", tokens::create)
        .on(Method::DELETE, "/v1/me/tokens/{tokenId}", tokens::revoke)
        .on(Method::GET, "/v1/admin/users", admin::list_users)
        .on(Method::PATCH, "/v1/admin/users/{userId}", admin::update_user)
        .on(Method::POST, "/v1/admin/users/{userId}/password-reset", admin::password_reset)
        .on(Method::POST, "/v1/admin/invites", admin::invite)
}

/// The pages and redirects outside `/api`.
pub fn pages() -> Router<AppState> {
    Router::new()
        .route("/auth/login", get(password::login_page).post(password::login))
        .route("/auth/sso", get(signin::login))
        .route("/auth/setup", get(password::setup_page).post(password::setup))
        .route("/auth/invite", get(password::invite_page).post(password::accept_invite))
        .route("/auth/reset", get(password::reset_page).post(password::reset))
        .route("/auth/signup", get(password::signup_page).post(password::signup))
        .route("/auth/error", get(signin::error_page))
        .route("/auth/logout", post(signin::logout))
        .route("/oauth2/authorization/oidc", get(signin::authorize))
        .route("/login/oauth2/code/oidc", get(signin::callback))
        .route("/admin/login", get(bootstrap::form).post(bootstrap::sign_in))
}
