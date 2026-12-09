//! No services needed.
mod common;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use roxpust::app;
use roxpust::platform::{db, web};
use std::time::Duration;
use tower::ServiceExt;

fn get(path: &str, request_id: Option<&str>) -> Request<Body> {
    let mut r = Request::get(path);
    if let Some(id) = request_id {
        r = r.header("x-request-id", id);
    }
    r.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn health_answers_under_the_base_path_only() {
    let r = app::router(common::offline(&[]))
        .oneshot(get("/pma/api/health", None))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(
        &to_bytes(r.into_body(), 100).await.unwrap()[..],
        br#"{"role":"all","status":"up"}"#
    );
    let outside = app::router(common::offline(&[]))
        .oneshot(get("/api/health", None))
        .await
        .unwrap();
    assert_eq!(outside.status(), StatusCode::NOT_FOUND);
    let root = app::router(common::offline(&[("ROX_BASE_PATH", "/")]))
        .oneshot(get("/api/health", None))
        .await
        .unwrap();
    assert_eq!(root.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_safe_request_id_is_echoed_and_an_unsafe_one_replaced() {
    let id = |r: axum::response::Response| r.headers()["x-request-id"].to_str().unwrap().to_string();
    let kept = app::router(common::offline(&[]))
        .oneshot(get("/pma/api/health", Some("abc-12345")))
        .await
        .unwrap();
    assert_eq!(id(kept), "abc-12345");
    let made = app::router(common::offline(&[]))
        .oneshot(get("/pma/api/health", Some("bad id!!")))
        .await
        .unwrap();
    assert_eq!(id(made).len(), 36);
}

#[tokio::test]
async fn readiness_is_503_when_the_database_is_unreachable() {
    let pool = db::pool_options()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgresql://nobody:nothing@127.0.0.1:1/none")
        .unwrap();
    let metrics = web::install_metrics().unwrap();
    let r = web::management_router(pool, metrics)
        .oneshot(get("/api/actuator/health/readiness", None))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
}
