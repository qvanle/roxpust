//! The built frontend under the base path, and the stand-ins its pages call.
mod common;
use axum::http::Method;
use common::{Caller, World, assert_schema, expect};
use roxpust::platform::spa;
use serde_json::json;
use sqlx::PgPool;
use std::path::PathBuf;

/// A build for `base`, in its own folder.
fn build(name: &str, base: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<title>app</title>").unwrap();
    std::fs::write(dir.join("assets/app.js"), "1").unwrap();
    std::fs::write(dir.join("build-info.json"), json!({"basePath": base}).to_string()).unwrap();
    dir
}

#[test]
fn a_build_for_another_base_path_is_refused() {
    let pma = build("check-pma", "/pma/");
    let pma = pma.to_str().unwrap();
    assert!(spa::check(pma, "/pma", true).is_ok());
    assert!(spa::check(pma, "", true).unwrap_err().contains("base path mismatch"));
    let root = build("check-root", "/");
    assert!(spa::check(root.to_str().unwrap(), "", true).is_ok());
    assert!(spa::check("/nowhere", "/pma", true).is_err());
    assert!(spa::check("", "/pma", false).is_ok());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn pages_files_and_old_keys(pool: PgPool) {
    let dir = build("serve", "/pma");
    let w = World::new(pool, &[("ROX_STATIC_DIR", dir.to_str().unwrap())]);
    let nobody = Caller::default();
    let owner = w.user("olive", false).await;
    let owner = w.browser(owner).await;

    let page = w.get(&nobody, "/alpha/wiki/some-doc").await;
    assert_eq!((page.status, page.text.as_str()), (200, "<title>app</title>"));
    assert_eq!(page.headers["x-frame-options"], "DENY");
    assert_eq!(page.headers["x-content-type-options"], "nosniff");
    assert!(page.headers["cache-control"].to_str().unwrap().contains("no-store"));
    assert_eq!(w.get(&nobody, "").await.headers["location"], "/pma/");
    assert_eq!(w.get(&nobody, "/assets/app.js").await.text, "1");
    for missing in ["/assets/none.js", "/favicon.ico", "x", "/assets/../../Cargo.toml"] {
        assert_eq!(w.get(&nobody, missing).await.status, 404, "{missing}");
    }
    assert_eq!(w.send(&owner, Method::POST, "/alpha", "", String::new()).await.status, 404);

    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(w.call(&owner, Method::POST, "/api/v1/projects", body).await.status, 201);
    let rename = json!({"key": "gamma"});
    assert_eq!(
        w.call(&owner, Method::PATCH, "/api/v1/projects/alpha", rename).await.status,
        200
    );
    let moved = w.get(&owner, "/alpha/wiki/x?y=1").await;
    assert_eq!(moved.status, 301);
    assert_eq!(moved.headers["location"], "http://localhost:8080/pma/gamma/wiki/x?y=1");
    // no hint for anyone who may not see the project
    assert_eq!(w.get(&nobody, "/alpha/wiki/x").await.status, 200);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_stand_ins_answer_members_with_nothing(pool: PgPool) {
    let w = World::new(pool, &[]);
    let owner = w.user("olive", false).await;
    let owner = w.browser(owner).await;
    let outsider = w.user("otto", false).await;
    let outsider = w.browser(outsider).await;
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(w.call(&owner, Method::POST, "/api/v1/projects", body).await.status, 201);

    for (path, schema) in [
        ("sprints", "SprintList"),
        ("approvals", "ApprovalList"),
        ("activity", "StoryActivityPage"),
        ("stories/summary", "StorySummary"),
    ] {
        let path = format!("/api/v1/projects/alpha/{path}");
        let reply = w.get(&owner, &path).await;
        assert_eq!(reply.status, 200, "{path}");
        assert_schema(schema, &reply.body);
        expect(&w.get(&outsider, &path).await, 404, "not_found");
    }
}
