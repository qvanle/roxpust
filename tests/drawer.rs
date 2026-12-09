//! The story drawer and the Task API through tokens (AC-3.6, AC-3.7), ported from the prototype's StoryDetailIT and
//! StoryApiIT, and the story editing socket.
mod common;
use axum::body::{Body, BodyDataStream};
use axum::http::{Method, Request};
use common::{Caller, Reply, World, assert_schema, expect};
use futures_util::StreamExt;
use roxpust::platform::hub;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct Person {
    id: Uuid,
    browser: Caller,
    token: Caller,
}

struct D {
    w: World,
    owner: Person,
    admin: Person,
    member: Person,
    guest: Person,
}

const BASE: &str = "/api/v1/projects/alpha";

async fn person(w: &World, handle: &str) -> Person {
    let id = w.user(handle, false).await;
    let browser = w.browser(id).await;
    let (token, _) = w
        .token(
            &browser,
            json!({"name": format!("ci-{handle}"), "access": "read_write", "allProjects": true}),
        )
        .await;
    Person { id, browser, token }
}

async fn setup(pool: PgPool) -> D {
    let w = World::new(pool, &[]);
    let owner = person(&w, "own").await;
    let admin = person(&w, "adm").await;
    let member = person(&w, "mem").await;
    let guest = person(&w, "gst").await;
    let made = w
        .call(
            &owner.browser,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Alpha", "key": "alpha"}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    for (handle, role) in [("adm", "admin"), ("mem", "member"), ("gst", "guest")] {
        let added = w
            .call(
                &owner.browser,
                Method::POST,
                &format!("{BASE}/members"),
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    D {
        w,
        owner,
        admin,
        member,
        guest,
    }
}

impl D {
    async fn call(&self, who: &Caller, method: Method, path: &str, body: Value) -> Reply {
        self.w.call(who, method, &format!("{BASE}{path}"), body).await
    }

    async fn get(&self, who: &Caller, path: &str) -> Value {
        let r = self.w.get(who, &format!("{BASE}{path}")).await;
        assert_eq!(r.status, 200, "{path}: {}", r.body);
        r.body
    }

    async fn gate(&self, no: u8, who: Uuid) {
        let r = self
            .call(
                &self.owner.browser,
                Method::PUT,
                &format!("/gates/{no}"),
                json!({"ownerUserId": who}),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }

    async fn story(&self, who: &Caller, body: Value) -> Value {
        let r = self.call(who, Method::POST, "/stories", body).await;
        assert_eq!(r.status, 201, "{}", r.body);
        r.body
    }

    async fn titled(&self, title: &str) -> String {
        reference(&self.story(&self.member.browser, json!({"title": title})).await)
    }

    async fn thread(&self, who: &Caller, r: &str, body: &str) -> Value {
        let t = self
            .call(who, Method::POST, &format!("/stories/{r}/threads"), json!({"body": body}))
            .await;
        assert_eq!(t.status, 201, "{}", t.body);
        assert_schema("CommentThread", &t.body);
        t.body
    }

    async fn notices(&self, who: Uuid) -> Vec<String> {
        sqlx::query_scalar("select kind from notifications where user_id = $1 order by created_at")
            .bind(who)
            .fetch_all(&self.w.state.pool)
            .await
            .unwrap()
    }

    async fn bodies(&self, r: &str) -> Vec<String> {
        let list = self.get(&self.guest.browser, &format!("/stories/{r}/threads")).await;
        assert_schema("CommentThreadList", &list);
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|t| t["comments"].as_array().unwrap().clone())
            .map(|c| c["bodyMd"].as_str().unwrap().to_string())
            .collect()
    }

    /// The description as Markdown, through a token.
    async fn markdown(&self, who: &Caller, method: Method, r: &str, text: Option<&str>, if_match: Option<&str>) -> Reply {
        let mut headers = vec![("accept", if text.is_some() { "application/json" } else { "text/markdown" })];
        if let Some(tag) = if_match {
            headers.push(("if-match", tag));
        }
        self.w
            .send_headers(
                who,
                method,
                &format!("{BASE}/stories/{r}/description"),
                &headers,
                "text/markdown; charset=utf-8",
                text.unwrap_or("").to_string(),
            )
            .await
    }
}

fn reference(v: &Value) -> String {
    v["ref"].as_str().unwrap().to_string()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

// ---- StoryDetailIT (AC-3.6)

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_6_4_guests_comment_with_mentions_reply_edit_and_delete_their_own_but_not_others(pool: PgPool) {
    let d = setup(pool).await;
    let r = d.titled("Discuss").await;
    let th = d.thread(&d.guest.browser, &r, "Looks odd, @Mem. Can you check?").await;
    assert!(d.notices(d.member.id).await.contains(&"mention".to_string()));
    let thread = id(&th);
    let guest_comment = id(&th["comments"][0]);
    let replied = d
        .call(
            &d.member.browser,
            Method::POST,
            &format!("/stories/{r}/threads/{thread}/replies"),
            json!({"body": "On it"}),
        )
        .await;
    assert_eq!(replied.status, 201, "{}", replied.body);
    let reply = id(&replied.body["comments"][1]);
    let edited = d
        .call(
            &d.guest.browser,
            Method::PATCH,
            &format!("/stories/{r}/comments/{guest_comment}"),
            json!({"body": "Looks odd"}),
        )
        .await;
    assert_eq!(edited.status, 200, "{}", edited.body);
    assert_schema("Comment", &edited.body);
    assert_eq!(edited.body["bodyMd"], "Looks odd");
    assert!(edited.body["editedAt"].is_string());
    let path = format!("/stories/{r}/comments/{reply}");
    let other = d
        .call(&d.guest.browser, Method::PATCH, &path, json!({"body": "Mine now"}))
        .await;
    assert_eq!(other.status, 403);
    assert_eq!(d.call(&d.guest.browser, Method::DELETE, &path, Value::Null).await.status, 403);
    let mine = format!("/stories/{r}/comments/{guest_comment}");
    assert_eq!(d.call(&d.guest.browser, Method::DELETE, &mine, Value::Null).await.status, 204);
    assert_eq!(d.bodies(&r).await, ["On it"]);
    let blank = d
        .call(
            &d.guest.browser,
            Method::POST,
            &format!("/stories/{r}/threads"),
            json!({"body": " "}),
        )
        .await;
    expect(&blank, 422, "validation.body");
    let empty = d
        .call(
            &d.guest.browser,
            Method::POST,
            &format!("/stories/{r}/threads"),
            json!({"body": ""}),
        )
        .await;
    assert_eq!(empty.status, 400, "{}", empty.body);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_6_9_admins_delete_anyones_comment_but_edit_only_their_own(pool: PgPool) {
    let d = setup(pool).await;
    let r = d.titled("Moderated").await;
    let a = id(&d.thread(&d.member.browser, &r, "First").await["comments"][0]);
    let b = id(&d.thread(&d.member.browser, &r, "Second").await["comments"][0]);
    let edit = d
        .call(
            &d.admin.browser,
            Method::PATCH,
            &format!("/stories/{r}/comments/{a}"),
            json!({"body": "Changed by admin"}),
        )
        .await;
    assert_eq!(edit.status, 403);
    let gone = d
        .call(
            &d.admin.browser,
            Method::DELETE,
            &format!("/stories/{r}/comments/{a}"),
            Value::Null,
        )
        .await;
    assert_eq!(gone.status, 204);
    let refused = d
        .call(
            &d.guest.browser,
            Method::DELETE,
            &format!("/stories/{r}/comments/{b}"),
            Value::Null,
        )
        .await;
    assert_eq!(refused.status, 403);
    assert_eq!(d.bodies(&r).await, ["Second"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_6_6_assigned_mentioned_and_asked_to_approve_are_three_in_app_notices(pool: PgPool) {
    let d = setup(pool).await;
    d.gate(5, d.member.id).await;
    let r = d.titled("Notify").await;
    sqlx::query("delete from notifications where user_id = $1")
        .bind(d.member.id)
        .execute(&d.w.state.pool)
        .await
        .unwrap();
    let assigned = d
        .call(
            &d.admin.browser,
            Method::PATCH,
            &format!("/stories/{r}"),
            json!({"assigneeId": d.member.id}),
        )
        .await;
    assert_eq!(assigned.status, 200, "{}", assigned.body);
    d.thread(&d.admin.browser, &r, "Please look, @mem").await;
    for st in ["refining", "ready", "specifying"] {
        let m = d
            .call(
                &d.owner.browser,
                Method::POST,
                &format!("/stories/{r}/move"),
                json!({"toStatus": st}),
            )
            .await;
        assert_eq!(m.status, 200, "{}", m.body);
    }
    let waits = d
        .call(
            &d.admin.browser,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "implementing"}),
        )
        .await;
    assert_eq!(waits.status, 202, "{}", waits.body);
    let mut kinds = d.notices(d.member.id).await;
    kinds.sort();
    assert_eq!(kinds, ["approval_requested", "assigned", "mention"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_mention_in_a_description_tells_the_member_and_links_to_the_story(pool: PgPool) {
    let d = setup(pool).await;
    let s = d
        .story(&d.member.token, json!({"title": "Described", "description": "Plain text\n"}))
        .await;
    let r = reference(&s);
    let read = d.markdown(&d.member.token, Method::GET, &r, None, None).await;
    let tag = read.headers["etag"].to_str().unwrap().to_string();
    let text = format!("Ask @[Gst](user:{}) today\n", d.guest.id);
    let w = d.markdown(&d.member.token, Method::PUT, &r, Some(&text), Some(&tag)).await;
    assert_eq!(w.status, 200, "{}", w.text);
    let notices: Vec<(String, Value)> = sqlx::query_as("select kind, data from notifications where user_id = $1")
        .bind(d.guest.id)
        .fetch_all(&d.w.state.pool)
        .await
        .unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].0, "mention");
    assert_eq!(notices[0].1["data"]["path"], format!("/task/{r}"));
    assert!(notices[0].1["text"].as_str().unwrap().ends_with(&format!("in {r}")));
    let source: String = sqlx::query_scalar("select source_type from mentions where target_id = $1")
        .bind(d.guest.id)
        .fetch_one(&d.w.state.pool)
        .await
        .unwrap();
    assert_eq!(source, "story");
}

// ---- StoryApiIT (AC-3.7)

async fn api(pool: PgPool) -> D {
    let d = setup(pool).await;
    for g in [0, 3, 6] {
        d.gate(g, d.owner.id).await;
    }
    for g in [1, 2, 4] {
        d.gate(g, d.admin.id).await;
    }
    d.gate(5, d.member.id).await;
    d
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_1_a_member_token_works_stories_subtasks_links_labels_and_comments_where_the_role_allows(pool: PgPool) {
    let d = api(pool).await;
    let m = &d.member.token;
    let a = d.story(m, json!({"title": "Through the API"})).await;
    let b = d.story(m, json!({"title": "Its neighbour"})).await;
    let r = reference(&a);
    assert_eq!(d.get(m, &format!("/stories/{r}")).await["title"], "Through the API");
    let listed = d.get(m, "/stories?sprint=none&limit=100").await;
    let refs: Vec<String> = listed["items"].as_array().unwrap().iter().map(reference).collect();
    assert!(refs.contains(&r) && refs.contains(&reference(&b)));
    let updated = d
        .call(m, Method::PATCH, &format!("/stories/{r}"), json!({"priority": "high"}))
        .await;
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(updated.body["priority"], "high");
    assert_eq!(updated.body["lastEditVia"], "ci-mem");
    let ranked = d
        .call(m, Method::POST, &format!("/stories/{r}/rank"), json!({"to": "top"}))
        .await;
    assert_eq!(ranked.status, 200, "{}", ranked.body);
    assert_eq!(reference(&d.get(m, "/stories?sprint=none&limit=1").await["items"][0]), r);
    // admin owns Gate 1, so a member's forward move waits
    let waits = d
        .call(
            m,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "refining"}),
        )
        .await;
    assert_eq!(waits.status, 202, "{}", waits.body);

    let sub = d
        .call(
            m,
            Method::POST,
            &format!("/stories/{r}/subtasks"),
            json!({"title": "Write it"}),
        )
        .await;
    assert_eq!(sub.status, 201, "{}", sub.body);
    let sub_path = format!("/subtasks/{}", id(&sub.body));
    assert_eq!(d.call(m, Method::PATCH, &sub_path, json!({"done": true})).await.status, 200);
    assert_eq!(d.call(m, Method::DELETE, &sub_path, Value::Null).await.status, 204);

    let link = d
        .call(
            m,
            Method::POST,
            &format!("/stories/{r}/links"),
            json!({"kind": "blocks", "to": reference(&b)}),
        )
        .await;
    assert_eq!(link.status, 201, "{}", link.body);
    let unlink = d
        .call(m, Method::DELETE, &format!("/links/{}", id(&link.body)), Value::Null)
        .await;
    assert_eq!(unlink.status, 204);

    let no_label = d
        .call(m, Method::POST, "/labels", json!({"name": "nope", "color": "#2563eb"}))
        .await;
    assert_eq!(no_label.status, 403);
    let label = d
        .call(
            &d.admin.token,
            Method::POST,
            "/labels",
            json!({"name": "infra", "color": "#2563eb"}),
        )
        .await;
    assert_eq!(label.status, 201, "{}", label.body);
    let label = id(&label.body);
    assert!(!d.get(m, "/labels").await["items"].as_array().unwrap().is_empty());
    let labelled = d
        .call(m, Method::PATCH, &format!("/stories/{r}"), json!({"labels": [label]}))
        .await;
    assert_eq!(labelled.status, 200, "{}", labelled.body);
    let dropped = d
        .call(&d.admin.token, Method::DELETE, &format!("/labels/{label}"), Value::Null)
        .await;
    assert_eq!(dropped.status, 204);

    let th = d.thread(m, &r, "From CI").await;
    assert_eq!(th["comments"][0]["viaToken"], "ci-mem");
    let c = format!("/stories/{r}/comments/{}", id(&th["comments"][0]));
    assert_eq!(
        d.call(m, Method::PATCH, &c, json!({"body": "From CI, edited"})).await.status,
        200
    );
    assert_eq!(d.call(m, Method::DELETE, &c, Value::Null).await.status, 204);

    let path = format!("/stories/{r}");
    assert_eq!(d.call(m, Method::DELETE, &path, Value::Null).await.status, 403);
    assert_eq!(d.call(&d.admin.token, Method::DELETE, &path, Value::Null).await.status, 204);
    assert_eq!(d.get(m, &path).await["state"], "deleted");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_2_a_guest_token_cannot_create_nor_move_back(pool: PgPool) {
    let d = api(pool).await;
    let g = &d.guest.token;
    assert_eq!(
        d.call(g, Method::POST, "/stories", json!({"title": "Not mine"})).await.status,
        403
    );
    let s = d.story(&d.member.token, json!({"title": "Further on"})).await;
    sqlx::query("update stories set status = 'ready' where id = $1::uuid")
        .bind(id(&s))
        .execute(&d.w.state.pool)
        .await
        .unwrap();
    let back = d
        .call(
            g,
            Method::POST,
            &format!("/stories/{}/move", reference(&s)),
            json!({"toStatus": "refining", "comment": "Back"}),
        )
        .await;
    assert_eq!(back.status, 403);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_3_and_5_a_members_move_to_done_waits_is_listed_and_only_the_owner_decides(pool: PgPool) {
    let d = api(pool).await;
    let s = d.story(&d.member.token, json!({"title": "In review"})).await;
    sqlx::query("update stories set status = 'review' where id = $1::uuid")
        .bind(id(&s))
        .execute(&d.w.state.pool)
        .await
        .unwrap();
    let r = reference(&s);
    let moved = d
        .call(
            &d.member.token,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "done"}),
        )
        .await;
    assert_eq!(moved.status, 202, "{}", moved.body);
    assert_eq!(moved.body["story"]["status"], "review");
    let approval = moved.body["approval"]["id"].as_str().unwrap().to_string();
    let pending = d.get(&d.member.token, "/approvals").await;
    assert!(
        pending["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == approval.as_str())
    );
    let reject = d
        .call(
            &d.member.token,
            Method::POST,
            &format!("/approvals/{approval}/reject"),
            json!({"note": "No"}),
        )
        .await;
    assert_eq!(reject.status, 403);
    let ok = d
        .call(
            &d.owner.token,
            Method::POST,
            &format!("/approvals/{approval}/approve"),
            Value::Null,
        )
        .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(d.get(&d.member.token, &format!("/stories/{r}")).await["status"], "done");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_4_the_gate_owners_token_moves_at_once(pool: PgPool) {
    let d = api(pool).await;
    let r = reference(&d.story(&d.member.token, json!({"title": "Idea"})).await);
    let moved = d
        .call(
            &d.admin.token,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "refining"}),
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.body);
    assert_eq!(moved.body["story"]["status"], "refining");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_6_description_and_comments_go_in_and_out_as_markdown(pool: PgPool) {
    let d = api(pool).await;
    let m = &d.member.token;
    let md = "# Plan\n\nRestart the **worker**, then:\n\n- check the queue\n- page on-call\n";
    let s = d.story(m, json!({"title": "Markdown", "description": md})).await;
    let r = reference(&s);
    assert_eq!(d.get(m, &format!("/stories/{r}")).await["description"], md);
    let read = d.markdown(m, Method::GET, &r, None, None).await;
    assert_eq!(read.status, 200, "{}", read.text);
    assert_eq!(read.text, md);
    assert!(read.headers["content-type"].to_str().unwrap().starts_with("text/markdown"));
    let tag = read.headers["etag"].to_str().unwrap().to_string();

    let changed = md.replace("page on-call", "page on-call\n- write it down");
    let w = d.markdown(m, Method::PUT, &r, Some(&changed), Some(&tag)).await;
    assert_eq!(w.status, 200, "{}", w.text);
    assert_schema("DocContentWrite", &w.body);
    assert_eq!(d.markdown(m, Method::GET, &r, None, None).await.text, changed);
    let untagged = d.markdown(m, Method::PUT, &r, Some(&changed), None).await;
    assert_eq!(untagged.status, 428, "{}", untagged.text);
    let new_tag = w.headers["etag"].to_str().unwrap().to_string();
    let guest = d
        .markdown(&d.guest.token, Method::PUT, &r, Some(&changed), Some(&new_tag))
        .await;
    assert_eq!(guest.status, 403);
    let stale = d.markdown(m, Method::PUT, &r, Some(&changed), Some("\"md-unknown\"")).await;
    assert_eq!(stale.status, 412, "{}", stale.text);
    let activity = d.get(m, &format!("/stories/{r}/activity")).await;
    let kinds: Vec<&str> = activity["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"updated"), "{kinds:?}");
    assert_eq!(d.get(m, &format!("/stories/{r}")).await["lastEditVia"], "ci-mem");

    let comment = "Use `systemctl restart worker`, see **runbook**.";
    d.thread(m, &r, comment).await;
    let threads = d.get(m, &format!("/stories/{r}/threads")).await;
    assert_eq!(threads["items"][0]["comments"][0]["bodyMd"], comment);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_closed_sprints_story_takes_no_description(pool: PgPool) {
    let d = api(pool).await;
    let m = &d.member.token;
    let s = d.story(m, json!({"title": "Frozen", "description": "Old\n"})).await;
    let r = reference(&s);
    let read = d.markdown(m, Method::GET, &r, None, None).await;
    let tag = read.headers["etag"].to_str().unwrap().to_string();
    let mut parent = json!({"root": "chain"});
    for title in ["Reliability", "Ops", "Runbooks", "", "261214-frozen"] {
        parent["title"] = json!(title);
        let made = d.call(&d.member.browser, Method::POST, "/docs", parent.clone()).await;
        assert_eq!(made.status, 201, "{}", made.body);
        parent = json!({"parentId": made.body["id"]});
    }
    sqlx::query("update sprints set state = 'closed', started_at = now(), closed_at = now() where cycle_doc_id = $1::uuid")
        .bind(parent["parentId"].as_str().unwrap())
        .execute(&d.w.state.pool)
        .await
        .unwrap();
    sqlx::query("update stories set sprint_id = (select id from sprints where cycle_doc_id = $2::uuid) where id = $1::uuid")
        .bind(id(&s))
        .bind(parent["parentId"].as_str().unwrap())
        .execute(&d.w.state.pool)
        .await
        .unwrap();
    let w = d.markdown(m, Method::PUT, &r, Some("New\n"), Some(&tag)).await;
    expect(&w, 409, "sprint.closed");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_7_twenty_eight_stories_page_ten_at_a_time_and_filter_by_label(pool: PgPool) {
    let d = api(pool).await;
    let infra = d
        .call(
            &d.admin.token,
            Method::POST,
            "/labels",
            json!({"name": "infra", "color": "#2563eb"}),
        )
        .await;
    let infra = id(&infra.body);
    let mut tagged = Vec::new();
    for i in 0..28 {
        let mut body = json!({"title": format!("Backlog {i}")});
        if i % 9 == 0 {
            body["labels"] = json!([infra]);
        }
        let r = reference(&d.story(&d.member.token, body).await);
        if i % 9 == 0 {
            tagged.push(r);
        }
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let after = cursor.as_ref().map(|c| format!("&cursor={c}")).unwrap_or_default();
        let page = d.get(&d.member.token, &format!("/stories?sprint=none&limit=10{after}")).await;
        seen.extend(page["items"].as_array().unwrap().iter().map(reference));
        pages += 1;
        cursor = page["nextCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(pages, 3);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!((seen.len(), unique.len()), (28, 28));
    let filtered = d.get(&d.member.token, &format!("/stories?sprint=none&label={infra}")).await;
    let mut found: Vec<String> = filtered["items"].as_array().unwrap().iter().map(reference).collect();
    found.sort();
    tagged.sort();
    assert_eq!(found, tagged);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_8_the_openapi_file_has_every_task_endpoint_beside_the_wikis(pool: PgPool) {
    let d = setup(pool).await;
    let spec = d.w.get(&Caller::default(), "/api/openapi.json").await;
    assert_eq!(spec.status, 200);
    assert!(spec.body["openapi"].as_str().unwrap().starts_with("3."));
    let paths = spec.body["paths"].as_object().unwrap();
    for p in [
        "/v1/projects/{key}/stories",
        "/v1/projects/{key}/stories/{story}",
        "/v1/projects/{key}/stories/{story}/move",
        "/v1/projects/{key}/stories/{story}/rank",
        "/v1/projects/{key}/stories/{story}/description",
        "/v1/projects/{key}/stories/{story}/subtasks",
        "/v1/projects/{key}/subtasks/{subtask}",
        "/v1/projects/{key}/stories/{story}/links",
        "/v1/projects/{key}/links/{link}",
        "/v1/projects/{key}/labels",
        "/v1/projects/{key}/labels/{label}",
        "/v1/projects/{key}/stories/{story}/threads",
        "/v1/projects/{key}/stories/{story}/comments/{comment}",
        "/v1/projects/{key}/approvals",
        "/v1/projects/{key}/approvals/{approval}/approve",
        "/v1/projects/{key}/approvals/{approval}/reject",
        "/v1/projects/{key}/sprints",
        "/v1/projects/{key}/events",
        "/v1/projects/{key}/docs",
        "/v1/projects/{key}/docs/{doc}/content",
    ] {
        assert!(paths.contains_key(p), "{p}");
    }
}

/// An SSE stream read through a token.
struct Live {
    body: BodyDataStream,
    text: String,
}

impl Live {
    async fn until(&mut self, wanted: impl Fn(&str) -> bool) {
        while !wanted(&self.text) {
            let chunk = tokio::time::timeout(std::time::Duration::from_secs(10), self.body.next())
                .await
                .unwrap_or_else(|_| panic!("not yet in {:?}", self.text))
                .expect("the stream ended")
                .unwrap();
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_7_9_a_subscriber_gets_created_moved_and_deleted_in_order(pool: PgPool) {
    let d = api(pool).await;
    let mut listening = d.w.state.hub.listening();
    tokio::spawn(hub::listen(d.w.state.clone()));
    listening.wait_for(|n| *n > 0).await.unwrap();
    let request = Request::get(format!("/pma{BASE}/events"))
        .header("accept", "text/event-stream")
        .header("authorization", format!("Bearer {}", d.member.token.bearer.as_ref().unwrap()))
        .body(Body::empty())
        .unwrap();
    let response = d.w.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status().as_u16(), 200);
    let mut live = Live {
        body: response.into_body().into_data_stream(),
        text: String::new(),
    };
    live.until(|t| t.contains("retry:")).await;
    let s = d.story(&d.member.token, json!({"title": "Streamed"})).await;
    let r = reference(&s);
    let story = id(&s);
    let moved = d
        .call(
            &d.admin.token,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "refining"}),
        )
        .await;
    assert_eq!(moved.status, 200, "{}", moved.body);
    let gone = d
        .call(&d.admin.token, Method::DELETE, &format!("/stories/{r}"), Value::Null)
        .await;
    assert_eq!(gone.status, 204);
    let kinds = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| l.starts_with("data:") && l.contains(&story))
            .filter_map(|l| serde_json::from_str::<Value>(l.trim_start_matches("data:").trim()).ok())
            .filter_map(|v| v["kind"].as_str().map(String::from))
            .filter(|k| k.starts_with("story."))
            .collect()
    };
    live.until(|t| kinds(t).contains(&"story.deleted".to_string())).await;
    let seen = kinds(&live.text);
    assert_eq!(seen, ["story.created", "story.moved", "story.deleted"]);
}
