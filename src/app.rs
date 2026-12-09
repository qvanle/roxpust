//! The app routes: every feature's operations under `<base>/api`.
use crate::api::{Health, HealthRole, HealthStatus};
use crate::blocks;
use crate::files;
use crate::identity;
use crate::imports;
use crate::notify;
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use crate::platform::{error, spa, testing, web};
use crate::project;
use crate::search;
use crate::task;
use crate::wiki;
use axum::extract::State;
use axum::http::{Method, header};
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use std::sync::{Arc, OnceLock};
use tower_http::catch_panic::CatchPanicLayer;

pub fn api() -> Api<AppState> {
    let health = Api::default().on(Method::GET, "/health", health);
    let mut api = identity::api(health);
    api = project::api(api);
    api = notify::api(api);
    api = wiki::api(api);
    api = task::api(api);
    api = files::api(api);
    api = search::api(api);
    api = imports::api(api);
    // a socket, which the contract does not describe, so it is not one of the operations
    api.router = api.router.route("/v1/sync", get(blocks::sync::connect));
    // the contract itself: it describes, it holds no data, so it needs no sign-in
    api.router = api.router.route("/openapi.json", get(contract));
    api
}

pub fn router(state: AppState) -> Router {
    let base_url: Arc<str> = state.config.base_url().into();
    let base_path = state.config.base_path.clone();
    let mut api = api().router;
    if state.config.e2e {
        api = api.merge(testing::routes());
    }
    let mut routes = identity::pages().nest("/api", api);
    if !base_path.is_empty() {
        routes = Router::new().nest(&base_path, routes);
    }
    routes
        .fallback(spa::serve)
        .layer(middleware::from_fn_with_state(state.clone(), project::keys::old_key_headers))
        .layer(middleware::from_fn_with_state(state.clone(), identity::auth::guard))
        .layer(CatchPanicLayer::new())
        .layer(middleware::from_fn_with_state(base_url, error::render))
        .layer(middleware::from_fn(web::observe))
        .layer(middleware::from_fn(spa::protect))
        .with_state(state)
}

/// The contract this server implements, with `servers` set to where it is served.
async fn contract(State(state): State<AppState>) -> impl IntoResponse {
    static SPEC: OnceLock<serde_json::Value> = OnceLock::new();
    let mut spec = SPEC
        .get_or_init(|| serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/openapi.json"))).unwrap_or_default())
        .clone();
    spec["servers"] = serde_json::json!([{"url": format!("{}/api", state.config.base_path)}]);
    ([(header::CACHE_CONTROL, "no-cache")], Json(spec))
}

async fn health(State(state): State<AppState>) -> Json<Health> {
    let role = match state.config.role.as_str() {
        "web" => HealthRole::Web,
        "worker" => HealthRole::Worker,
        _ => HealthRole::All,
    };
    Json(Health {
        status: HealthStatus::Up,
        role,
    })
}
