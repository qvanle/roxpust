//! The served operations and error bodies against `api/openapi.yaml`. No services needed.
mod common;
use axum::body::Body;
use axum::http::Request;
use axum::routing::{get, post};
use axum::{Router, middleware};
use common::{body, offline, problem, spec};
use roxpust::api::ProjectCreate;
use roxpust::app;
use roxpust::platform::error::{self, ApiError};
use roxpust::platform::json::StrictJson;
use tower::ServiceExt;

#[tokio::test]
async fn every_served_operation_is_in_the_contract() {
    let operations = app::api().operations;
    assert!(!operations.is_empty());
    for (method, path) in operations {
        let found = &spec()["paths"][path][method.as_str().to_lowercase()];
        assert!(found.is_object(), "{method} {path} is not in api/openapi.yaml");
    }
}

#[tokio::test]
async fn health_matches_its_schema() {
    let router = app::router(offline(&[("ROX_ROLE", "web")]));
    let response = router.oneshot(common::get("/pma/api/health")).await.unwrap();
    let health = body(response).await;
    common::assert_schema("Health", &health);
    assert_eq!(health["role"], "web");
}

#[tokio::test]
async fn framework_refusals_are_problems() {
    let router = || app::router(offline(&[("ROX_PUBLIC_ORIGIN", "https://example.test/")]));
    let missing = router().oneshot(common::get("/pma/nothing")).await.unwrap();
    let missing = problem(missing, 404, "not_found").await;
    assert_eq!(missing["type"], "https://example.test/pma/errors/not_found");
    assert_eq!(missing["title"], "Not found");
    assert!(missing.get("detail").is_none());

    let wrong = Request::delete("/pma/auth/error").body(Body::empty()).unwrap();
    let wrong = router().oneshot(wrong).await.unwrap();
    assert!(wrong.headers().contains_key("allow"));
    problem(wrong, 405, "method.not_allowed").await;

    // under /api nothing is said to a stranger
    let hidden = router().oneshot(common::get("/pma/api/nothing")).await.unwrap();
    problem(hidden, 401, "auth.required").await;

    let xml = Request::get("/pma/api/health")
        .header("accept", "text/xml")
        .body(Body::empty())
        .unwrap();
    problem(router().oneshot(xml).await.unwrap(), 406, "media.not_acceptable").await;
}

/// The layers of `app::router` around handlers that refuse in each way.
fn refusing() -> Router {
    Router::new()
        .route(
            "/body",
            post(|StrictJson(p): StrictJson<ProjectCreate>| async move { p.name }),
        )
        .route(
            "/panic",
            get(|| async {
                if true {
                    panic!("boom")
                }
            }),
        )
        .route(
            "/limited",
            get(|| async {
                let mut e = ApiError::new(axum::http::StatusCode::TOO_MANY_REQUESTS, "rate.limited");
                e.retry_after = Some(3);
                e
            }),
        )
        .layer(tower_http::catch_panic::CatchPanicLayer::new())
        .layer(middleware::from_fn_with_state(
            std::sync::Arc::<str>::from("http://x/pma"),
            error::render,
        ))
}

fn json_post(body: &'static str, content_type: &str) -> Request<Body> {
    Request::post("/body")
        .header("content-type", content_type)
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn body_and_handler_refusals_are_problems() {
    let send = |request| async { refusing().oneshot(request).await.unwrap() };
    problem(send(json_post("{}", "text/plain")).await, 415, "media.unsupported").await;
    let unknown = send(json_post(r#"{"name":"a","key":"b","extra":1}"#, "application/json")).await;
    let unknown = problem(unknown, 422, "validation.unknown_field").await;
    assert_eq!(unknown["errors"][0]["field"], "extra");
    let broken = send(json_post("nonsense", "application/json; charset=utf-8")).await;
    problem(broken, 400, "validation.invalid").await;
    problem(send(common::get("/panic")).await, 500, "server.error").await;
    let limited = send(common::get("/limited")).await;
    assert_eq!(limited.headers()["retry-after"], "3");
    problem(limited, 429, "rate.limited").await;
}

#[tokio::test]
async fn the_contract_is_served_to_anyone_with_the_servers_set() {
    let router = app::router(offline(&[("ROX_ROLE", "web")]));
    let response = router.oneshot(common::get("/pma/api/openapi.json")).await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/json");
    let served = body(response).await;
    assert!(served["openapi"].as_str().unwrap().starts_with("3."));
    assert_eq!(served["servers"][0]["url"], "/pma/api");
    assert_eq!(served["paths"], spec()["paths"]);
}
