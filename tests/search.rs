//! Search over the stack's Meilisearch with the indexer driven tick by tick (card #222; FR-2.7.1 to FR-2.7.3,
//! FR-3.1.12; AC-2.7.1 to AC-2.7.3 and the search part of AC-3.1.16), ported from the prototype's SearchIT. Each test
//! has its own index. Without Meilisearch on localhost:7700 they say so and pass, unless ROX_IT_STACK=required.
mod common;
use axum::http::Method;
use common::{Caller, World, assert_schema, expect};
use roxpust::search::indexer;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const KEY: &str = "roxpust-local-search-key";

fn meili() -> bool {
    let up = std::net::TcpStream::connect_timeout(&"127.0.0.1:7700".parse().unwrap(), std::time::Duration::from_secs(1)).is_ok();
    if !up {
        assert!(
            std::env::var("ROX_IT_STACK").as_deref() != Ok("required"),
            "Meilisearch is not on localhost:7700"
        );
        eprintln!("skipped: Meilisearch is not on localhost:7700");
    }
    up
}

struct S {
    w: World,
    index: String,
    owner: Caller,
    member: Caller,
    guest: Caller,
    outsider: Caller,
    key: String,
}

async fn setup(pool: PgPool) -> S {
    let index = format!("it_{}", Uuid::new_v4().simple());
    let w = World::new(
        pool,
        &[
            ("ROX_SEARCH_URL", "http://localhost:7700"),
            ("ROX_SEARCH_KEY", KEY),
            ("ROX_SEARCH_INDEX", &index),
        ],
    );
    let mut callers = Vec::new();
    for handle in ["own", "mem", "gst", "out"] {
        let id = w.user(handle, false).await;
        callers.push(w.browser(id).await);
    }
    let [owner, member, guest, outsider] = callers.try_into().ok().unwrap();
    for key in ["alpha", "beta"] {
        let made = w
            .call(&owner, Method::POST, "/api/v1/projects", json!({"name": key, "key": key}))
            .await;
        assert_eq!(made.status, 201, "{}", made.body);
    }
    for (handle, role) in [("mem", "member"), ("gst", "guest")] {
        let added = w
            .call(
                &owner,
                Method::POST,
                "/api/v1/projects/alpha/members",
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    let s = S {
        w,
        index,
        owner,
        member,
        guest,
        outsider,
        key: "alpha".into(),
    };
    // the first tick finds no cursor and builds the index
    s.tick().await;
    s
}

impl S {
    /// One indexer tick, after the second of grace it gives commits.
    async fn tick(&self) -> u64 {
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        indexer::tick(self.w.state.clone()).await.unwrap()
    }

    async fn doc(&self, title: &str, markdown: &str) -> String {
        let path = format!("/api/v1/projects/{}/docs", self.key);
        let body = json!({"root": "free", "title": title, "markdown": markdown});
        let r = self.w.call(&self.member, Method::POST, &path, body).await;
        assert_eq!(r.status, 201, "{}", r.body);
        r.body["id"].as_str().unwrap().to_string()
    }

    async fn search(&self, who: &Caller, q: &str, more: &str) -> Vec<Value> {
        let path = format!("/api/v1/projects/{}/search?q={}{more}", self.key, url_encode(q));
        let r = self.w.get(who, &path).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_schema("SearchResults", &r.body);
        r.body["items"].as_array().unwrap().clone()
    }

    async fn titles(&self, q: &str, more: &str) -> Vec<String> {
        titles(&self.search(&self.member, q, more).await)
    }

    async fn done(self) {
        let search = self.w.state.search.clone().unwrap();
        let _ = search.meili.drop(&self.index).await;
    }
}

fn url_encode(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn titles(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| i["title"].as_str().unwrap().to_string()).collect()
}

fn unique() -> String {
    Uuid::new_v4().simple().to_string()[..8].to_string()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_1_title_hits_rank_first_with_snippets_and_nothing_from_other_projects(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let w = format!("runbook{}", unique());
    s.doc("Notes", &format!("The {w} for disks is below.\n")).await;
    let runbooks = format!("Runbooks {w}");
    s.doc(&runbooks, "Steps for on-call.\n").await;
    let other = json!({"root": "free", "title": format!("Elsewhere {w}"), "markdown": format!("{w}\n")});
    let made = s.w.call(&s.owner, Method::POST, "/api/v1/projects/beta/docs", other).await;
    assert_eq!(made.status, 201);
    assert!(s.tick().await >= 3);

    let items = s.search(&s.guest, &w, "").await;
    assert_eq!(titles(&items), vec![runbooks.clone(), "Notes".to_string()]);
    assert!(!items[0]["slug"].as_str().unwrap().is_empty());
    assert_eq!(items[0]["kind"], "doc");
    let marked: Vec<&str> = items[1]["snippet"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["hit"] == true)
        .map(|p| p["text"].as_str().unwrap())
        .collect();
    assert_eq!(marked, vec![w.as_str()], "{}", items[1]["snippet"]);
    expect(
        &s.w.get(&s.outsider, &format!("/api/v1/projects/alpha/search?q={w}")).await,
        404,
        "not_found",
    );
    expect(
        &s.w.get(&s.member, "/api/v1/projects/alpha/search?q=%20").await,
        400,
        "validation.invalid",
    );
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn vietnamese_matches_with_or_without_marks(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let tag = format!("x{}", unique());
    s.doc(&format!("Sửa đường ống {tag}"), "Thay van ở tầng hầm.\n").await;
    s.tick().await;
    assert_eq!(s.titles(&format!("duong ong {tag}"), "").await.len(), 1);
    assert_eq!(s.titles(&format!("đường {tag}"), "").await.len(), 1);
    assert_eq!(s.titles(&format!("TANG HAM {tag}"), "").await.len(), 1);
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_event_committed_behind_the_cursor_is_still_indexed(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let tag = format!("z{}", unique());
    let id = s.doc(&format!("Before {tag}"), "text\n").await;
    s.tick().await;
    assert_eq!(s.titles(&format!("Before {tag}"), "").await.len(), 1);
    // a long transaction: its event took an id the indexer has already passed, and commits now
    let pool = &s.w.state.pool;
    sqlx::query("update docs set title = $1 where id = $2::uuid")
        .bind(format!("After {tag}"))
        .bind(&id)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "insert into events (id, project_id, topic, kind, payload, at)
         select -1, project_id, 'doc', 'doc.updated', jsonb_build_object('id', id::text), now() - interval '3 seconds'
         from docs where id = $1::uuid",
    )
    .bind(&id)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(s.tick().await, 1);
    assert_eq!(s.titles(&format!("After {tag}"), "").await, vec![format!("After {tag}")]);
    assert_eq!(s.tick().await, 0, "handled once");
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_singular_finds_a_plural_title(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let tag = format!("y{}", unique());
    s.doc(&format!("Runbooks {tag}"), "steps\n").await;
    s.tick().await;
    assert_eq!(s.titles(&format!("runbook {tag}"), "").await, vec![format!("Runbooks {tag}")]);
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_2_filters_narrow_and_archived_or_deleted_docs_are_checked_again(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let w = format!("zebrafish{}", unique());
    let a = s.doc(&format!("Alpha {w}"), "one\n").await;
    let b = s.doc(&format!("Beta {w}"), "two\n").await;
    s.tick().await;
    assert_eq!(s.titles(&w, "").await.len(), 2);
    assert_eq!(s.titles(&w, "&type=free").await.len(), 2);
    assert!(s.titles(&w, "&type=tactic").await.is_empty());
    assert_eq!(s.titles(&w, "&author=mem").await.len(), 2);
    assert_eq!(s.titles(&w, "&author=%40mem").await.len(), 2);
    assert!(s.titles(&w, "&author=own").await.is_empty());
    assert!(s.titles(&w, "&author=nobody").await.is_empty());

    let archived =
        s.w.call(
            &s.member,
            Method::POST,
            &format!("/api/v1/projects/alpha/docs/{a}/archive"),
            Value::Null,
        )
        .await;
    assert_eq!(archived.status, 200, "{}", archived.body);
    let deleted =
        s.w.call(
            &s.member,
            Method::DELETE,
            &format!("/api/v1/projects/alpha/docs/{b}"),
            Value::Null,
        )
        .await;
    assert!(deleted.status < 300, "{}", deleted.body);
    // the re-check hides them at once, before the indexer has caught up
    assert!(s.titles(&w, "").await.is_empty());
    s.tick().await;
    assert_eq!(s.titles(&w, "&archived=true").await, vec![format!("Alpha {w}")]);
    assert!(s.titles(&w, "").await.is_empty());
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_3_text_written_into_a_doc_is_found_after_a_tick(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let id = s.doc("Notes", "first\n").await;
    s.tick().await;
    let w = format!("zebrafish{}", unique());
    let path = format!("/api/v1/projects/alpha/docs/{id}");
    let read =
        s.w.send_with(&s.member, Method::GET, &path, ("accept", "text/markdown"), Value::Null)
            .await;
    let tag = read.headers["etag"].to_str().unwrap().to_string();
    let written =
        s.w.send_headers(
            &s.member,
            Method::PUT,
            &format!("{path}/content"),
            &[("if-match", &tag)],
            "text/markdown; charset=utf-8",
            format!("first\n\nsaw a {w}\n"),
        )
        .await;
    assert_eq!(written.status, 200, "{}", written.body);
    let started = std::time::Instant::now();
    s.tick().await;
    let items = s.search(&s.guest, &w, "").await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id.as_str());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_16_stories_are_found_by_title_id_and_an_old_key(pool: PgPool) {
    if !meili() {
        return;
    }
    let mut s = setup(pool).await;
    let w = format!("cleanup{}", unique());
    let made =
        s.w.call(
            &s.member,
            Method::POST,
            "/api/v1/projects/alpha/stories",
            json!({"title": format!("Automate the {w}")}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let r = made.body["ref"].as_str().unwrap().to_string();
    s.tick().await;
    let by_title = s.search(&s.member, &w, "").await;
    assert_eq!(by_title[0]["kind"], "story");
    assert_eq!(by_title[0]["ref"], r.as_str());
    assert_eq!(by_title[0]["type"], "story");
    assert_eq!(s.titles(&r, "&type=story").await, vec![format!("Automate the {w}")]);

    let renamed =
        s.w.call(&s.owner, Method::PATCH, "/api/v1/projects/alpha", json!({"key": "core"}))
            .await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    s.key = "core".into();
    // before the indexer has seen the rename and after it, the old ID and the new one both reach CORE-n
    let moved = format!("CORE{}", &r[r.find('-').unwrap()..]);
    for round in ["before the tick", "after the tick"] {
        let by_old = s.search(&s.member, &r, "").await;
        assert_eq!(by_old[0]["ref"], moved.as_str(), "{round}");
        let by_new = s.search(&s.member, &moved, "").await;
        assert_eq!(by_new[0]["ref"], moved.as_str(), "{round}");
        s.tick().await;
    }
    // after 91 days the old key names nothing here
    s.w.state.clock.advance(chrono::Duration::days(91));
    let mem: Uuid = sqlx::query_scalar("select id from users where handle = 'mem'")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    let member = s.w.browser(mem).await;
    let after = titles(&s.search(&member, &r, "").await);
    assert!(!after.contains(&format!("Automate the {w}")), "{after:?}");
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_reindex_job_builds_a_new_index_and_swaps_it_in(pool: PgPool) {
    if !meili() {
        return;
    }
    let s = setup(pool).await;
    let w = format!("reindex{}", unique());
    s.doc(&format!("Kept {w}"), "body\n").await;
    assert!(indexer::reindex(s.w.state.clone()).await.unwrap() >= 1);
    assert_eq!(s.titles(&w, "").await, vec![format!("Kept {w}")]);
    let search = s.w.state.search.clone().unwrap();
    assert!(!search.meili.exists(&format!("{}_next", s.index)).await.unwrap());
    // the events since the rebuild began are replayed into the new index
    let cursor: i64 = sqlx::query_scalar("select last_event_id from indexer_offsets")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    let newest: i64 = sqlx::query_scalar("select max(id) from events")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(cursor, newest);
    s.done().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn without_meilisearch_search_is_unavailable(pool: PgPool) {
    let w = World::new(pool, &[]);
    let id = w.user("own", false).await;
    let owner = w.browser(id).await;
    let made = w
        .call(&owner, Method::POST, "/api/v1/projects", json!({"name": "a", "key": "alpha"}))
        .await;
    assert_eq!(made.status, 201);
    expect(
        &w.get(&owner, "/api/v1/projects/alpha/search?q=x").await,
        503,
        "search.unavailable",
    );
    assert_eq!(indexer::tick(w.state.clone()).await.unwrap(), 0);
}
