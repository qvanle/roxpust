//! Files on docs and stories (card #221; AC-2.7.4 to 2.7.6, AC-2.7.9, AC-3.1.11), ported from the prototype's FilesIT
//! for signed uploads and downloads. These need Postgres and the stack's MinIO on localhost:9000; without MinIO they
//! say so and pass, unless ROX_IT_STACK=required (as `make it` sets).
mod common;
use axum::http::Method;
use chrono::{Duration, Utc};
use common::{Caller, Reply, World, assert_schema, expect};
use roxpust::files::jobs;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const BASE: &str = "/api/v1/projects/alpha";

fn minio() -> bool {
    let up = std::net::TcpStream::connect_timeout(&"127.0.0.1:9000".parse().unwrap(), std::time::Duration::from_secs(1)).is_ok();
    if !up {
        assert!(
            std::env::var("ROX_IT_STACK").as_deref() != Ok("required"),
            "MinIO is not on localhost:9000"
        );
        eprintln!("skipped: MinIO is not on localhost:9000");
    }
    up
}

struct F {
    w: World,
    member: Caller,
    member2: Caller,
    guest: Caller,
    outsider: Caller,
    owner: Caller,
    doc: String,
    http: reqwest::Client,
}

async fn setup(pool: PgPool) -> F {
    let bucket = format!("it-{}", &Uuid::new_v4().simple().to_string()[..16]);
    let w = World::new(
        pool,
        &[
            ("ROX_STORAGE_ENDPOINT", "http://localhost:9000"),
            ("ROX_STORAGE_PUBLIC", "http://localhost:9000"),
            ("ROX_STORAGE_BUCKET", &bucket),
            ("ROX_STORAGE_KEY", "roxpust"),
            ("ROX_STORAGE_SECRET", "roxpust-local-minio"),
            ("ROX_STORAGE_REGION", "us-east-1"),
        ],
    );
    with_world(w).await
}

async fn with_world(w: World) -> F {
    let mut callers = Vec::new();
    for handle in ["own", "mem", "me2", "gst", "out"] {
        let id = w.user(handle, false).await;
        callers.push(w.browser(id).await);
    }
    let [owner, member, member2, guest, outsider] = callers.try_into().ok().unwrap();
    let made = w
        .call(
            &owner,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Alpha", "key": "alpha"}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    for (handle, role) in [("mem", "member"), ("me2", "member"), ("gst", "guest")] {
        let added = w
            .call(
                &owner,
                Method::POST,
                &format!("{BASE}/members"),
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    let doc = w
        .call(
            &member,
            Method::POST,
            &format!("{BASE}/docs"),
            json!({"root": "free", "title": "Notes"}),
        )
        .await;
    assert_eq!(doc.status, 201, "{}", doc.body);
    F {
        doc: doc.body["id"].as_str().unwrap().to_string(),
        w,
        member,
        member2,
        guest,
        outsider,
        owner,
        http: reqwest::Client::new(),
    }
}

impl F {
    async fn slot(&self, who: &Caller, owner_type: &str, owner_id: &str, name: &str, mime: &str, size: usize) -> Reply {
        let body = json!({"ownerType": owner_type, "ownerId": owner_id, "name": name, "mime": mime, "size": size});
        self.w.call(who, Method::POST, &format!("{BASE}/files"), body).await
    }

    async fn put(&self, slot: &Value, bytes: Vec<u8>) -> reqwest::Response {
        let mut r = self.http.put(slot["url"].as_str().unwrap()).body(bytes);
        for (name, value) in slot["headers"].as_object().unwrap() {
            r = r.header(name, value.as_str().unwrap());
        }
        r.send().await.unwrap()
    }

    async fn complete(&self, who: &Caller, id: &str) -> Reply {
        self.w
            .call(who, Method::POST, &format!("{BASE}/files/{id}/complete"), Value::Null)
            .await
    }

    /// Slot, PUT, complete: the attachment.
    async fn attach(&self, owner_type: &str, owner_id: &str, name: &str, mime: &str, bytes: &[u8]) -> Value {
        let slot = self.slot(&self.member, owner_type, owner_id, name, mime, bytes.len()).await;
        assert_eq!(slot.status, 201, "{}", slot.body);
        assert_schema("UploadSlot", &slot.body);
        let put = self.put(&slot.body, bytes.to_vec()).await;
        assert!(put.status().is_success(), "PUT {}", put.status());
        let done = self.complete(&self.member, slot.body["id"].as_str().unwrap()).await;
        assert_eq!(done.status, 200, "{}", done.body);
        assert_schema("Attachment", &done.body);
        done.body
    }

    async fn download(&self, who: &Caller, key: &str, id: &str) -> Reply {
        self.w.get(who, &format!("/api/v1/projects/{key}/files/{id}")).await
    }

    /// Follows the 302 to storage.
    async fn fetch(&self, who: &Caller, id: &str) -> reqwest::Response {
        let r = self.download(who, "alpha", id).await;
        assert_eq!(r.status, 302, "{}", r.body);
        let to = r.headers["location"].to_str().unwrap();
        assert!(to.starts_with("http://localhost:9000/"), "{to}");
        self.http.get(to).send().await.unwrap()
    }

    async fn list(&self, who: &Caller, owner_type: &str, owner_id: &str) -> Reply {
        self.w
            .get(who, &format!("{BASE}/files?ownerType={owner_type}&ownerId={owner_id}"))
            .await
    }

    async fn orphaned(&self, id: &str) -> bool {
        sqlx::query_scalar("select orphaned_at is not null from attachments where id = $1::uuid")
            .bind(id)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap()
    }
}

async fn project_id(f: &F) -> Uuid {
    sqlx::query_scalar("select project_id from project_keys where key = 'alpha'")
        .fetch_one(&f.w.state.pool)
        .await
        .unwrap()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_4_a_member_attaches_and_readers_get_it_from_storage(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    let png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];
    let a = f.attach("doc", &f.doc, "diagram đường.png", "image/png", &png).await;
    assert_eq!(a["name"], "diagram đường.png");
    assert_eq!(a["size"], png.len());
    let id = a["id"].as_str().unwrap();

    let got = f.fetch(&f.guest, id).await;
    assert_eq!(got.status(), 200);
    let disposition = got.headers()["content-disposition"].to_str().unwrap().to_string();
    assert!(disposition.starts_with("inline"), "{disposition}");
    assert!(
        disposition.contains("UTF-8''diagram%20%C4%91%C6%B0%E1%BB%9Dng.png"),
        "{disposition}"
    );
    assert_eq!(got.headers()["content-type"], "image/png");
    assert_eq!(got.bytes().await.unwrap().to_vec(), png);
    let listed = f.list(&f.guest, "doc", &f.doc).await;
    assert_eq!(listed.status, 200);
    assert_schema("AttachmentList", &listed.body);
    assert_eq!(listed.body["items"].as_array().unwrap().len(), 1);

    let html = f.attach("doc", &f.doc, "page.html", "text/html", b"<script>x</script>").await;
    let h = f.fetch(&f.guest, html["id"].as_str().unwrap()).await;
    assert!(h.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    assert_eq!(h.headers()["content-type"], "application/octet-stream");

    expect(
        &f.slot(&f.guest, "doc", &f.doc, "g.txt", "text/plain", 1).await,
        403,
        "role.forbidden",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_5_the_bytes_go_to_storage_with_no_size_limit(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    // over the prototype's 100 MiB: the app never sees the body, so it sets no limit
    let big = vec![7u8; 101 * 1024 * 1024];
    let slot = f.slot(&f.member, "doc", &f.doc, "big.bin", "", big.len()).await;
    assert_eq!(slot.status, 201, "{}", slot.body);
    assert_eq!(slot.body["method"], "PUT");
    assert_eq!(slot.body["headers"]["Content-Type"], "application/octet-stream");
    let url = slot.body["url"].as_str().unwrap();
    assert!(
        url.starts_with("http://localhost:9000/"),
        "the browser sends to storage, not the app: {url}"
    );
    let id = slot.body["id"].as_str().unwrap();

    // nothing is listed or served before it completes, and completing early is refused
    expect(&f.complete(&f.member, id).await, 409, "file.not_uploaded");
    expect(&f.download(&f.member, "alpha", id).await, 404, "not_found");
    assert!(
        f.list(&f.member, "doc", &f.doc).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // the signature binds the type
    let wrong = f
        .http
        .put(url)
        .header("content-type", "text/plain")
        .body(vec![1u8])
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 403);

    let put = f.put(&slot.body, big.clone()).await;
    assert!(put.status().is_success(), "PUT {}", put.status());
    // only its starter completes it
    expect(&f.complete(&f.member2, id).await, 404, "not_found");
    let done = f.complete(&f.member, id).await;
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(done.body["size"], big.len());
    let again = f.complete(&f.member, id).await;
    assert_eq!(again.status, 200);
    assert_eq!(again.body, done.body);
    let got = f.fetch(&f.member, id).await;
    assert_eq!(got.bytes().await.unwrap().len(), big.len());
    let attached = f.w.actions().await.iter().filter(|a| *a == "file.attached").count();
    assert_eq!(attached, 1, "a repeated complete records nothing more");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_6_outsiders_get_404_and_signed_urls_expire(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    let a = f.attach("doc", &f.doc, "a.png", "image/png", &[1, 2]).await;
    let id = a["id"].as_str().unwrap();
    expect(&f.download(&f.outsider, "alpha", id).await, 404, "not_found");
    expect(&f.list(&f.outsider, "doc", &f.doc).await, 404, "not_found");
    expect(
        &f.download(&f.member, "alpha", &Uuid::new_v4().to_string()).await,
        404,
        "not_found",
    );
    // another project's file is not reached through this project's key
    let other =
        f.w.call(
            &f.owner,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Beta", "key": "beta"}),
        )
        .await;
    assert_eq!(other.status, 201);
    expect(&f.download(&f.owner, "beta", id).await, 404, "not_found");
    // storage itself never answers without a signature
    let project = project_id(&f).await;
    let storage = f.w.state.storage.clone().unwrap();
    let key = format!("p/{project}/{id}");
    let bucket = f.w.state.config.storage.as_ref().unwrap().bucket.clone();
    let bare = f
        .http
        .get(format!("http://localhost:9000/{bucket}/{key}"))
        .send()
        .await
        .unwrap();
    assert_eq!(bare.status(), 403);

    // a download URL works for 5 minutes, an upload URL for 15
    let fresh = storage.download_url(&key, "a.png", "image/png", true, Utc::now() - Duration::minutes(4));
    assert_eq!(f.http.get(&fresh).send().await.unwrap().status(), 200);
    let old = storage.download_url(&key, "a.png", "image/png", true, Utc::now() - Duration::minutes(6));
    assert_eq!(f.http.get(&old).send().await.unwrap().status(), 403);
    let late = storage.upload_url(&format!("p/{project}/late"), "image/png", Utc::now() - Duration::minutes(16));
    let refused = f
        .http
        .put(&late)
        .header("content-type", "image/png")
        .body(vec![1u8])
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 403);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_11_stories_take_files_and_erasing_the_story_lets_them_go(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    let s =
        f.w.call(
            &f.member,
            Method::POST,
            &format!("{BASE}/stories"),
            json!({"title": "With a file"}),
        )
        .await;
    assert_eq!(s.status, 201, "{}", s.body);
    let story = s.body["id"].as_str().unwrap();
    let r = s.body["ref"].as_str().unwrap();
    let a = f.attach("story", story, "log.txt", "text/plain", b"ok").await;
    let id = a["id"].as_str().unwrap();
    assert_eq!(
        f.list(&f.guest, "story", story).await.body["items"].as_array().unwrap().len(),
        1
    );
    let gone =
        f.w.call(&f.member, Method::DELETE, &format!("{BASE}/files/{id}"), Value::Null)
            .await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    assert!(
        f.list(&f.guest, "story", story).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let actions = f.w.actions().await;
    assert!(actions.contains(&"file.attached".into()) && actions.contains(&"file.detached".into()));

    // a file still on a story is let go of when the story is erased
    let kept = f.attach("story", story, "kept.txt", "text/plain", b"ok").await;
    let kept = kept["id"].as_str().unwrap();
    let deleted =
        f.w.call(&f.owner, Method::DELETE, &format!("{BASE}/stories/{r}"), Value::Null)
            .await;
    assert!(deleted.status < 300, "{}", deleted.body);
    expect(&f.download(&f.member, "alpha", kept).await, 404, "not_found");
    assert!(!f.orphaned(kept).await, "Trash keeps the file");
    f.w.state.clock.advance(Duration::days(8));
    assert_eq!(roxpust::task::trash::purge(f.w.state.clone()).await.unwrap(), 1);
    assert!(f.orphaned(kept).await);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_9_a_file_nothing_uses_is_erased_30_days_later(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    let unused = f.attach("doc", &f.doc, "old.png", "image/png", &[9]).await;
    let unused = unused["id"].as_str().unwrap();
    let used = f.attach("doc", &f.doc, "kept.png", "image/png", &[8]).await;
    let used = used["id"].as_str().unwrap();
    let path = format!("{BASE}/docs/{}", f.doc);
    let read =
        f.w.send_with(&f.member, Method::GET, &path, ("accept", "text/markdown"), Value::Null)
            .await;
    let tag = read.headers["etag"].to_str().unwrap().to_string();
    let written =
        f.w.send_headers(
            &f.member,
            Method::PUT,
            &format!("{path}/content"),
            &[("if-match", &tag)],
            "text/markdown; charset=utf-8",
            format!("hello\n\n![kept](attachment:{used})\n"),
        )
        .await;
    assert_eq!(written.status, 200, "{}", written.body);

    let clock = &f.w.state.clock;
    clock.advance(Duration::hours(2));
    jobs::orphan_files(f.w.state.clone()).await.unwrap();
    assert!(f.orphaned(unused).await);
    assert!(!f.orphaned(used).await);
    clock.advance(Duration::days(29));
    jobs::orphan_files(f.w.state.clone()).await.unwrap();
    // a month on, sessions are new too
    let mem: Uuid = sqlx::query_scalar("select id from users where handle = 'mem'")
        .fetch_one(&f.w.state.pool)
        .await
        .unwrap();
    let member = f.w.browser(mem).await;
    assert_eq!(f.download(&member, "alpha", unused).await.status, 302, "kept for its 30 days");
    clock.advance(Duration::days(2));
    assert!(jobs::orphan_files(f.w.state.clone()).await.unwrap() >= 1);
    let member = f.w.browser(mem).await;
    expect(&f.download(&member, "alpha", unused).await, 404, "not_found");
    assert_eq!(f.fetch(&member, used).await.status(), 200);
    let project = project_id(&f).await;
    let storage = f.w.state.storage.clone().unwrap();
    assert!(
        storage.head(&format!("p/{project}/{unused}")).await.unwrap().is_none(),
        "erased from storage"
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn uploads_never_completed_and_stray_objects_are_removed(pool: PgPool) {
    if !minio() {
        return;
    }
    let f = setup(pool).await;
    let project = project_id(&f).await;
    let storage = f.w.state.storage.clone().unwrap();
    let slot = f.slot(&f.member, "doc", &f.doc, "half.txt", "text/plain", 2).await;
    let id = slot.body["id"].as_str().unwrap().to_string();
    assert!(f.put(&slot.body, b"hi".to_vec()).await.status().is_success());
    let key = format!("p/{project}/{id}");
    assert!(storage.head(&key).await.unwrap().is_some());

    f.w.state.clock.advance(Duration::minutes(14));
    assert_eq!(jobs::upload_expiry(f.w.state.clone()).await.unwrap(), 0);
    f.w.state.clock.advance(Duration::minutes(2));
    expect(&f.complete(&f.member, &id).await, 404, "not_found");
    assert_eq!(jobs::upload_expiry(f.w.state.clone()).await.unwrap(), 1);
    assert!(storage.head(&key).await.unwrap().is_none());
    let rows: i64 = sqlx::query_scalar("select count(*) from attachments")
        .fetch_one(&f.w.state.pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);

    // an object no row names goes once storage has held it an hour
    let kept = f.attach("doc", &f.doc, "a.txt", "text/plain", b"a").await;
    storage
        .put(&format!("p/{project}/stray"), b"x".to_vec(), "text/plain")
        .await
        .unwrap();
    assert_eq!(jobs::strays(&f.w.state, Utc::now()).await.unwrap(), 0);
    assert_eq!(jobs::strays(&f.w.state, Utc::now() + Duration::hours(2)).await.unwrap(), 1);
    assert!(storage.head(&format!("p/{project}/stray")).await.unwrap().is_none());
    let kept = kept["id"].as_str().unwrap();
    assert!(storage.head(&format!("p/{project}/{kept}")).await.unwrap().is_some());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn without_storage_files_are_unavailable(pool: PgPool) {
    let f = with_world(World::new(pool, &[])).await;
    let slot = f.slot(&f.member, "doc", &f.doc, "a.txt", "text/plain", 1).await;
    expect(&slot, 503, "storage.unavailable");
    let listed = f.list(&f.guest, "doc", &f.doc).await;
    assert_eq!(listed.status, 200, "listing needs no storage");
    // the doc must still exist and take files: a doc in Trash is 404 first
    let story =
        f.w.call(&f.member, Method::POST, &format!("{BASE}/stories"), json!({"title": "x"}))
            .await;
    let missing = f.slot(&f.member, "story", &Uuid::new_v4().to_string(), "a", "", 1).await;
    assert_eq!(story.status, 201);
    expect(&missing, 404, "not_found");
}
