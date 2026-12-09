//! Stories, sub-tasks, labels, links, Trash and the backlog list (AC-3.1, AC-3.3), ported from the prototype's StoryIT,
//! BacklogIT and OverviewIT.
mod common;
use axum::http::Method;
use chrono::Duration;
use common::{Caller, Reply, World, assert_schema, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct Person {
    id: Uuid,
    browser: Caller,
}

struct Task {
    w: World,
    key: String,
    owner: Person,
    admin: Person,
    member: Person,
    guest: Person,
}

async fn person(w: &World, handle: &str) -> Person {
    let id = w.user(handle, false).await;
    Person {
        id,
        browser: w.browser(id).await,
    }
}

async fn task(pool: PgPool) -> Task {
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
                "/api/v1/projects/alpha/members",
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    Task {
        w,
        key: "alpha".into(),
        owner,
        admin,
        member,
        guest,
    }
}

/// Reliability › Ops › Runbooks › Plan 1 › a cycle: the tactic, the cycle's sprint and the cycle.
struct Chain {
    tactic: String,
    sprint: String,
    cycle: String,
}

impl Task {
    /// Moves the clock on; sessions would expire, so everyone signs in again.
    async fn advance(&mut self, by: Duration) {
        self.w.state.clock.advance(by);
        for p in [&mut self.owner, &mut self.admin, &mut self.member, &mut self.guest] {
            p.browser = self.w.browser(p.id).await;
        }
    }

    fn base(&self) -> String {
        format!("/api/v1/projects/{}", self.key)
    }

    async fn call(&self, who: &Person, method: Method, path: &str, body: Value) -> Reply {
        self.w
            .call(&who.browser, method, &format!("{}{path}", self.base()), body)
            .await
    }

    async fn get(&self, who: &Person, path: &str) -> Reply {
        self.w.get(&who.browser, &format!("{}{path}", self.base())).await
    }

    async fn story_as(&self, who: &Person, body: Value) -> Value {
        let made = self.call(who, Method::POST, "/stories", body).await;
        assert_eq!(made.status, 201, "{}", made.body);
        assert_schema("Story", &made.body);
        assert_eq!(made.headers["etag"], format!("\"{}\"", made.body["version"]));
        made.body
    }

    async fn story(&self, title: &str) -> Value {
        self.story_as(&self.member, json!({"title": title})).await
    }

    async fn read(&self, who: &Person, reference: &str) -> Value {
        let got = self.get(who, &format!("/stories/{reference}")).await;
        assert_eq!(got.status, 200, "{}", got.body);
        assert_schema("Story", &got.body);
        got.body
    }

    async fn doc(&self, body: Value) -> Value {
        let made = self.call(&self.member, Method::POST, "/docs", body).await;
        assert_eq!(made.status, 201, "{}", made.body);
        made.body
    }

    async fn chain(&self) -> Chain {
        let pillar = self.doc(json!({"root": "chain", "title": "Reliability"})).await;
        let strategy = self.doc(json!({"parentId": pillar["id"], "title": "Ops"})).await;
        let tactic = self.doc(json!({"parentId": strategy["id"], "title": "Runbooks"})).await;
        let plan = self.doc(json!({"parentId": tactic["id"], "title": ""})).await;
        let cycle = self.doc(json!({"parentId": plan["id"], "title": "261214-runbooks"})).await;
        let cycle = cycle["id"].as_str().unwrap().to_string();
        let sprint: Uuid = sqlx::query_scalar("select id from sprints where cycle_doc_id = $1::uuid")
            .bind(&cycle)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap();
        Chain {
            tactic: tactic["id"].as_str().unwrap().to_string(),
            sprint: sprint.to_string(),
            cycle,
        }
    }

    async fn page(&self, who: &Person, query: &str) -> Value {
        let got = self.get(who, &format!("/stories?{query}")).await;
        assert_eq!(got.status, 200, "{}", got.body);
        assert_schema("StoryPage", &got.body);
        got.body
    }
}

fn reference(story: &Value) -> String {
    story["ref"].as_str().unwrap().to_string()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

fn titles(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_1_stories_are_numbered_in_order_and_start_in_idea(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let a = t.story("From the backlog").await;
    let b = t
        .story_as(&t.member, json!({"title": "From a sprint", "sprintId": c.sprint}))
        .await;
    assert_eq!(a["number"], 1);
    assert_eq!(reference(&a), "ALPHA-1");
    assert_eq!(b["number"], 2);
    assert_eq!(a["status"], "idea");
    assert_eq!(b["sprintId"], c.sprint.as_str());
    assert!(a.get("sprintId").is_none());
    assert_eq!(a["reporter"]["id"], t.member.id.to_string());
    expect(
        &t.call(&t.guest, Method::POST, "/stories", json!({"title": "Nope"})).await,
        403,
        "role.forbidden",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_3_every_field_saves_and_an_unknown_field_is_refused(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let label = t
        .call(
            &t.admin,
            Method::POST,
            "/labels",
            json!({"name": "infra", "color": "#2563eb"}),
        )
        .await;
    assert_eq!(label.status, 201, "{}", label.body);
    let mut body = json!({"title": "Everything", "description": "Some **bold** text\n", "assigneeId": t.member.id,
        "priority": "urgent", "labels": [label.body["id"]], "dueDate": "2026-12-31", "tacticId": c.tactic});
    let s = t.story_as(&t.member, body.clone()).await;
    let read = t.read(&t.guest, &reference(&s)).await;
    assert_eq!(read["assignee"]["id"], t.member.id.to_string());
    assert_eq!(read["priority"], "urgent");
    assert_eq!(read["labels"][0]["name"], "infra");
    assert_eq!(read["dueDate"], "2026-12-31");
    assert_eq!(read["tactic"]["title"], "Runbooks");
    assert_eq!(read["description"], "Some **bold** text\n");

    body["estimate"] = json!(3);
    expect(
        &t.call(&t.member, Method::POST, "/stories", body).await,
        422,
        "validation.unknown_field",
    );
    let path = format!("/stories/{}", reference(&s));
    expect(
        &t.call(&t.member, Method::PATCH, &path, json!({"points": 3})).await,
        422,
        "validation.unknown_field",
    );
    // a patch changes what it names and leaves the rest; null clears
    let after = t
        .call(&t.member, Method::PATCH, &path, json!({"priority": "low", "dueDate": null}))
        .await;
    assert_eq!(after.status, 200, "{}", after.body);
    assert_schema("Story", &after.body);
    assert_eq!(after.body["priority"], "low");
    assert!(after.body.get("dueDate").is_none());
    assert_eq!(after.body["assignee"]["id"], t.member.id.to_string());
    // a stale version is refused
    let stale =
        t.w.send_with(
            &t.member.browser,
            Method::PATCH,
            &format!("{}{path}", t.base()),
            ("if-match", "\"0\""),
            json!({"priority": "medium"}),
        )
        .await;
    expect(&stale, 409, "version.conflict");
    let history = t.get(&t.member, &format!("{path}/activity")).await;
    assert_schema("StoryActivityPage", &history.body);
    let kinds: Vec<&str> = history.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["updated", "created"]);
    assert_eq!(
        history.body["items"][0]["data"]["changes"]["priority"],
        json!({"from": "urgent", "to": "low"})
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_4_a_title_over_200_characters_is_refused(pool: PgPool) {
    let t = task(pool).await;
    let long = t
        .call(&t.member, Method::POST, "/stories", json!({"title": "x".repeat(201)}))
        .await;
    expect(&long, 400, "validation.invalid");
    t.story(&"x".repeat(200)).await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_5_sub_tasks_add_assign_tick_and_reorder(pool: PgPool) {
    let t = task(pool).await;
    let s = t.story("With sub-tasks").await;
    let path = format!("/stories/{}/subtasks", reference(&s));
    let mut ids = Vec::new();
    for title in ["One", "Two", "Three"] {
        let made = t.call(&t.member, Method::POST, &path, json!({"title": title})).await;
        assert_eq!(made.status, 201, "{}", made.body);
        assert_schema("Subtask", &made.body);
        ids.push(id(&made.body));
    }
    let four = t
        .call(
            &t.member,
            Method::POST,
            &path,
            json!({"title": "Four", "assigneeId": t.admin.id}),
        )
        .await;
    assert_eq!(four.body["assignee"]["id"], t.admin.id.to_string());
    let sub = |x: &str| format!("/subtasks/{x}");
    assert_eq!(
        t.call(&t.member, Method::PATCH, &sub(&ids[0]), json!({"done": true}))
            .await
            .status,
        200
    );
    assert_eq!(
        t.call(&t.member, Method::PATCH, &sub(&id(&four.body)), json!({"after": "top"}))
            .await
            .status,
        200
    );
    assert_eq!(
        t.call(&t.member, Method::PATCH, &sub(&ids[2]), json!({"after": ids[0]}))
            .await
            .status,
        200
    );
    let read = t.read(&t.member, &reference(&s)).await;
    assert_eq!(titles(&read["subtasks"]), ["Four", "One", "Three", "Two"]);
    assert_eq!(read["subtasksDone"], 1);
    assert_eq!(read["subtasksTotal"], 4);
    expect(
        &t.call(&t.guest, Method::POST, &path, json!({"title": "Guest"})).await,
        403,
        "role.forbidden",
    );
    // the row shows "done of total" and no sub-tasks
    let row = &t.page(&t.member, "sprint=none").await["items"][0];
    assert_eq!(
        (row["subtasksDone"].clone(), row["subtasksTotal"].clone()),
        (json!(1), json!(4))
    );
    assert!(row.get("subtasks").is_none_or(|x| x.as_array().is_some_and(Vec::is_empty)));
    let gone = t.call(&t.member, Method::DELETE, &sub(&ids[1]), Value::Null).await;
    assert_eq!(gone.status, 204);
    assert_eq!(t.read(&t.member, &reference(&s)).await["subtasksTotal"], 3);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_7_owners_and_admins_manage_labels_members_cannot(pool: PgPool) {
    let t = task(pool).await;
    let l = t
        .call(
            &t.admin,
            Method::POST,
            "/labels",
            json!({"name": "infra", "color": "#2563eb"}),
        )
        .await;
    assert_schema("Label", &l.body);
    let path = format!("/labels/{}", id(&l.body));
    let renamed = t.call(&t.admin, Method::PATCH, &path, json!({"name": "platform"})).await;
    assert_eq!(renamed.body["name"], "platform");
    let recolored = t.call(&t.admin, Method::PATCH, &path, json!({"color": "#16A34A"})).await;
    assert_eq!(recolored.body["color"], "#16a34a");
    let twin = t
        .call(
            &t.admin,
            Method::POST,
            "/labels",
            json!({"name": "PLATFORM", "color": "#000000"}),
        )
        .await;
    expect(&twin, 409, "label.exists");
    assert_eq!(t.call(&t.admin, Method::DELETE, &path, Value::Null).await.status, 204);

    let refused = t
        .call(&t.member, Method::POST, "/labels", json!({"name": "x", "color": "#2563eb"}))
        .await;
    expect(&refused, 403, "role.forbidden");
    let docs = t
        .call(&t.owner, Method::POST, "/labels", json!({"name": "docs", "color": "#16a34a"}))
        .await;
    let path = format!("/labels/{}", id(&docs.body));
    expect(
        &t.call(&t.member, Method::PATCH, &path, json!({"name": "y"})).await,
        403,
        "role.forbidden",
    );
    expect(
        &t.call(&t.member, Method::DELETE, &path, Value::Null).await,
        403,
        "role.forbidden",
    );
    let all = t.get(&t.guest, "/labels").await;
    assert_schema("LabelList", &all.body);
    assert_eq!(all.body["items"].as_array().unwrap().len(), 1);
    let bad = t
        .call(&t.owner, Method::POST, "/labels", json!({"name": "z", "color": "blue"}))
        .await;
    expect(&bad, 400, "validation.invalid");
    let actions = t.w.actions().await;
    assert!(actions.contains(&"label.created".to_string()) && actions.contains(&"label.deleted".to_string()));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_8_a_link_shows_on_both_stories_and_ac_3_1_9_the_blocked_mark(pool: PgPool) {
    let t = task(pool).await;
    let a = t.story("A").await;
    let b = t.story("B").await;
    let links = |s: &Value| format!("/stories/{}/links", reference(s));
    let link = t
        .call(
            &t.member,
            Method::POST,
            &links(&a),
            json!({"kind": "blocks", "to": reference(&b)}),
        )
        .await;
    assert_eq!(link.status, 201, "{}", link.body);
    assert_schema("StoryLink", &link.body);
    assert_eq!(link.body["kind"], "blocks");
    let la = &t.read(&t.member, &reference(&a)).await["links"][0];
    let lb = &t.read(&t.member, &reference(&b)).await["links"][0];
    assert_eq!(
        (la["kind"].clone(), la["story"]["ref"].clone()),
        (json!("blocks"), json!(reference(&b)))
    );
    assert_eq!(
        (lb["kind"].clone(), lb["story"]["ref"].clone()),
        (json!("blocked_by"), json!(reference(&a)))
    );
    // the blocked mark (AC-3.1.9)
    assert_eq!(t.read(&t.member, &reference(&b)).await["blocked"], true);
    assert_eq!(t.read(&t.member, &reference(&a)).await["blocked"], false);
    sqlx::query("update stories set status = 'done' where id = $1::uuid")
        .bind(id(&a))
        .execute(&t.w.state.pool)
        .await
        .unwrap();
    assert_eq!(t.read(&t.member, &reference(&b)).await["blocked"], false);

    let again = t
        .call(
            &t.member,
            Method::POST,
            &links(&b),
            json!({"kind": "blocked_by", "to": reference(&a)}),
        )
        .await;
    expect(&again, 409, "link.exists");
    let own = t
        .call(
            &t.member,
            Method::POST,
            &links(&a),
            json!({"kind": "relates", "to": reference(&a)}),
        )
        .await;
    expect(&own, 422, "link.self");
    let path = format!("/links/{}", id(&link.body));
    assert_eq!(t.call(&t.member, Method::DELETE, &path, Value::Null).await.status, 204);
    // an empty list is left out, as the contract allows
    assert!(t.read(&t.member, &reference(&b)).await.get("links").is_none());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_10_an_archived_tactic_keeps_the_link_marked_archived(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let s = t.story_as(&t.member, json!({"title": "Tactic", "tacticId": c.tactic})).await;
    sqlx::query("update docs set state = 'archived' where id = $1::uuid")
        .bind(&c.tactic)
        .execute(&t.w.state.pool)
        .await
        .unwrap();
    let tactic = &t.read(&t.member, &reference(&s)).await["tactic"];
    assert_eq!(
        (tactic["id"].clone(), tactic["state"].clone()),
        (json!(c.tactic), json!("archived"))
    );
    // only tactics can be picked
    let wrong = t
        .call(
            &t.member,
            Method::POST,
            "/stories",
            json!({"title": "Wrong", "tacticId": c.cycle}),
        )
        .await;
    expect(&wrong, 422, "story.tactic");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_12_only_owners_and_admins_delete_and_restore_brings_every_field_back(pool: PgPool) {
    let t = task(pool).await;
    let s = t
        .story_as(
            &t.member,
            json!({"title": "To delete", "priority": "high", "assigneeId": t.member.id}),
        )
        .await;
    let path = format!("/stories/{}", reference(&s));
    expect(
        &t.call(&t.member, Method::DELETE, &path, Value::Null).await,
        403,
        "role.forbidden",
    );
    assert_eq!(t.call(&t.admin, Method::DELETE, &path, Value::Null).await.status, 204);
    assert_eq!(t.read(&t.member, &reference(&s)).await["state"], "deleted");
    assert_eq!(t.page(&t.member, "sprint=none").await["items"], json!([]));
    let trash = t.get(&t.admin, "/trash").await;
    assert_schema("BinList", &trash.body);
    assert_eq!(trash.body["items"][0]["kind"], "story");
    assert_eq!(trash.body["items"][0]["ref"], reference(&s));
    let restore = format!("{path}/restore");
    expect(
        &t.call(&t.member, Method::POST, &restore, Value::Null).await,
        403,
        "role.forbidden",
    );
    let back = t.call(&t.admin, Method::POST, &restore, Value::Null).await;
    assert_eq!(back.status, 200, "{}", back.body);
    assert_eq!(back.body["state"], "active");
    assert_eq!(back.body["priority"], "high");
    assert_eq!(back.body["assignee"]["id"], t.member.id.to_string());
    let actions = t.w.actions().await;
    assert!(actions.contains(&"story.deleted".to_string()) && actions.contains(&"story.restored".to_string()));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_13_and_14_seven_days_in_trash_erases_it_and_its_number_is_never_reused(pool: PgPool) {
    let mut t = task(pool).await;
    let s = t.story("Erase me").await;
    let other = t.story("Other").await;
    let path = format!("/stories/{}", reference(&s));
    assert_eq!(t.call(&t.admin, Method::DELETE, &path, Value::Null).await.status, 204);
    t.advance(Duration::days(6)).await;
    roxpust::task::trash::purge(t.w.state.clone()).await.unwrap();
    assert_eq!(t.read(&t.member, &reference(&s)).await["state"], "deleted");
    t.advance(Duration::days(1) + Duration::minutes(1)).await;
    assert_eq!(roxpust::task::trash::purge(t.w.state.clone()).await.unwrap(), 1);
    assert_eq!(t.get(&t.member, &path).await.status, 404);
    let title: Option<String> = sqlx::query_scalar("select title from stories where id = $1::uuid")
        .bind(id(&s))
        .fetch_one(&t.w.state.pool)
        .await
        .unwrap();
    assert_eq!(title, None);

    let next = t.story("Next").await;
    assert_eq!(next["number"], 3);
    let link = t
        .call(
            &t.member,
            Method::POST,
            &format!("/stories/{}/links", reference(&other)),
            json!({"kind": "relates", "to": reference(&s)}),
        )
        .await;
    assert_eq!(link.status, 201, "{}", link.body);
    assert_eq!(link.body["story"]["state"], "deleted");
    assert!(link.body["story"].get("title").is_none());
    assert!(t.w.actions().await.contains(&"story.purged".to_string()));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_1_15_and_16_after_a_key_change_the_old_story_id_reaches_the_same_story_for_90_days(pool: PgPool) {
    let mut t = task(pool).await;
    let s = t.story("Keyed").await;
    let old = reference(&s);
    let renamed =
        t.w.call(
            &t.owner.browser,
            Method::PATCH,
            "/api/v1/projects/alpha",
            json!({"key": "beta"}),
        )
        .await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    t.key = "beta".into();
    assert_eq!(t.read(&t.member, &old).await["ref"], "BETA-1");
    let by_old_key =
        t.w.get(&t.member.browser, &format!("/api/v1/projects/alpha/stories/{old}"))
            .await;
    assert_eq!(by_old_key.body["id"], s["id"]);
    assert_eq!(t.read(&t.member, "1").await["id"], s["id"]);
    t.advance(Duration::days(91)).await;
    roxpust::project::jobs::key_release(t.w.state.clone()).await.unwrap();
    assert_eq!(t.get(&t.member, &format!("/stories/{old}")).await.status, 404);
    assert_eq!(t.read(&t.member, "BETA-1").await["id"], s["id"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_list_filters_and_pages_in_rank_order(pool: PgPool) {
    let t = task(pool).await;
    for i in 1..=7 {
        let p = if i % 2 == 0 { "high" } else { "low" };
        t.story_as(&t.member, json!({"title": format!("Story {i}"), "priority": p}))
            .await;
    }
    t.story_as(&t.member, json!({"title": "On top", "after": "top"})).await;
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let q = match &cursor {
            None => "sprint=none&limit=3".to_string(),
            Some(c) => format!("sprint=none&limit=3&cursor={c}"),
        };
        let page = t.page(&t.member, &q).await;
        seen.extend(titles(&page["items"]));
        cursor = page["nextCursor"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 8);
    assert_eq!(seen[0], "On top");
    assert_eq!(
        t.page(&t.member, "sprint=none&priority=high").await["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        t.page(&t.member, "sprint=none&q=story%205").await["items"][0]["title"],
        "Story 5"
    );
    assert_eq!(
        t.page(&t.member, "sprint=none&q=ALPHA-2").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        t.page(&t.member, "sprint=none&assignee=none").await["items"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    expect(&t.get(&t.member, "/stories?cursor=bad!").await, 422, "validation.cursor");
}

impl Task {
    /// The backlog's story numbers, in rank order.
    async fn backlog(&self, who: &Person, query: &str) -> Vec<i64> {
        self.page(who, &format!("sprint=none&limit=200{query}")).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["number"].as_i64().unwrap())
            .collect()
    }

    async fn label(&self, name: &str) -> String {
        let made = self
            .call(
                &self.admin,
                Method::POST,
                "/labels",
                json!({"name": name, "color": "#2563eb"}),
            )
            .await;
        assert_eq!(made.status, 201, "{}", made.body);
        id(&made.body)
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_2_rank_before_after_top_and_bottom_seen_by_everyone(pool: PgPool) {
    let t = task(pool).await;
    for title in ["A", "B", "C"] {
        t.story(title).await;
    }
    assert_eq!(t.backlog(&t.guest, "").await, [1, 2, 3]);
    for (n, body, order) in [
        (3, json!({"before": "1"}), [3, 1, 2]),
        (3, json!({"to": "bottom"}), [1, 2, 3]),
        (1, json!({"after": "2"}), [2, 1, 3]),
        (3, json!({"to": "top"}), [3, 2, 1]),
    ] {
        let r = t.call(&t.member, Method::POST, &format!("/stories/{n}/rank"), body).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_schema("Story", &r.body);
        assert_eq!(t.backlog(&t.admin, "").await, order);
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_3_a_guest_cannot_rerank_and_one_target_is_needed(pool: PgPool) {
    let t = task(pool).await;
    t.story("A").await;
    t.story("B").await;
    let path = "/stories/2/rank";
    expect(
        &t.call(&t.guest, Method::POST, path, json!({"to": "top"})).await,
        403,
        "role.forbidden",
    );
    expect(
        &t.call(&t.member, Method::POST, path, json!({})).await,
        422,
        "validation.rank",
    );
    let two = json!({"to": "top", "before": "1"});
    expect(&t.call(&t.member, Method::POST, path, two).await, 422, "validation.rank");
    expect(
        &t.call(&t.member, Method::POST, path, json!({"to": "middle"})).await,
        400,
        "validation.invalid",
    );
    assert_eq!(t.backlog(&t.member, "").await, [1, 2]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_5_rank_under_a_filter_places_it_in_the_full_order(pool: PgPool) {
    let t = task(pool).await;
    let infra = t.label("infra").await;
    t.story_as(&t.member, json!({"title": "infra one", "labels": [infra]})).await;
    t.story("plain").await;
    t.story("plain too").await;
    t.story_as(&t.member, json!({"title": "infra two", "labels": [infra]})).await;
    assert_eq!(t.backlog(&t.member, "&label=infra").await, [1, 4]);
    let r = t
        .call(&t.member, Method::POST, "/stories/4/rank", json!({"before": "1"}))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(t.backlog(&t.member, "&label=infra").await, [4, 1]);
    assert_eq!(t.backlog(&t.member, "").await, [4, 1, 2, 3]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_6_plan_into_a_sprint_and_back(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let a = t.story("A").await;
    t.story("B").await;
    let r = t
        .call(&t.member, Method::POST, "/stories/1/plan", json!({"sprintId": c.sprint}))
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["sprintId"], c.sprint.as_str());
    assert_eq!(t.backlog(&t.member, "").await, [2]);
    let in_sprint = t.page(&t.guest, &format!("sprint={}", c.sprint)).await;
    assert_eq!(in_sprint["items"].as_array().unwrap().len(), 1);
    // back to the backlog: null sprint, at the top when asked
    let back = t
        .call(
            &t.member,
            Method::POST,
            "/stories/1/plan",
            json!({"sprintId": null, "after": "top"}),
        )
        .await;
    assert_eq!(back.status, 200, "{}", back.body);
    assert_eq!(t.backlog(&t.member, "").await, [1, 2]);
    let history = t.get(&t.member, "/stories/1/activity").await;
    assert_eq!(history.body["items"][0]["kind"], "planned");
    let refused = t
        .call(&t.guest, Method::POST, "/stories/2/plan", json!({"sprintId": c.sprint}))
        .await;
    expect(&refused, 403, "role.forbidden");
    assert_eq!(a["status"], "idea");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_6_a_closed_sprint_takes_no_story_and_a_stale_version_loses(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let a = t.story("A").await;
    let stale = format!("\"{}\"", a["version"].as_i64().unwrap() + 5);
    let ranked =
        t.w.send_with(
            &t.member.browser,
            Method::POST,
            &format!("{}/stories/1/rank", t.base()),
            ("if-match", &stale),
            json!({"to": "top"}),
        )
        .await;
    expect(&ranked, 409, "version.conflict");
    sqlx::query("update sprints set state = 'closed', started_at = now(), closed_at = now() where id = $1::uuid")
        .bind(&c.sprint)
        .execute(&t.w.state.pool)
        .await
        .unwrap();
    let planned = t
        .call(&t.member, Method::POST, "/stories/1/plan", json!({"sprintId": c.sprint}))
        .await;
    expect(&planned, 409, "sprint.closed");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_4_filters_narrow_without_changing_the_order(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    t.story_as(
        &t.member,
        json!({"title": "alpha apple", "priority": "urgent", "assigneeId": t.member.id, "tacticId": c.tactic}),
    )
    .await;
    t.story_as(&t.member, json!({"title": "beta", "priority": "low"})).await;
    t.story_as(&t.member, json!({"title": "gamma apple", "priority": "urgent"}))
        .await;
    assert_eq!(t.backlog(&t.member, "&priority=urgent").await, [1, 3]);
    assert_eq!(t.backlog(&t.member, "&q=apple").await, [1, 3]);
    assert_eq!(t.backlog(&t.member, "&assignee=none").await, [2, 3]);
    assert_eq!(t.backlog(&t.member, "&assignee=mem").await, [1]);
    assert_eq!(t.backlog(&t.member, &format!("&tactic={}", c.tactic)).await, [1]);
    assert_eq!(t.backlog(&t.member, "&status=idea").await, [1, 2, 3]);
    assert_eq!(t.backlog(&t.member, "&priority=urgent&priority=low").await, [1, 2, 3]);
    assert_eq!(t.backlog(&t.member, "").await, [1, 2, 3]);
    expect(&t.get(&t.member, "/stories?status=nope").await, 422, "validation.status");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_3_7_saved_filters_are_shared_and_narrow_the_list(pool: PgPool) {
    let t = task(pool).await;
    let infra = t.label("infra").await;
    t.story_as(
        &t.member,
        json!({"title": "urgent infra", "priority": "urgent", "labels": [infra]}),
    )
    .await;
    t.story_as(&t.member, json!({"title": "urgent", "priority": "urgent"})).await;
    let body = json!({"name": "Urgent infra", "query": {"priority": ["urgent"], "label": ["infra"]}});
    let f = t.call(&t.member, Method::POST, "/filters", body).await;
    assert_eq!(f.status, 201, "{}", f.body);
    assert_schema("SavedFilter", &f.body);
    assert_eq!(f.body["query"]["label"][0], "infra");
    let all = t.get(&t.guest, "/filters").await;
    assert_schema("SavedFilterList", &all.body);
    assert_eq!(all.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(all.body["items"][0]["createdBy"]["id"], t.member.id.to_string());
    let fid = id(&f.body);
    assert_eq!(t.backlog(&t.guest, &format!("&filter={fid}")).await, [1]);
    let twin = json!({"name": "urgent INFRA", "query": {}});
    expect(
        &t.call(&t.member, Method::POST, "/filters", twin).await,
        409,
        "filter.name_taken",
    );
    let mine = json!({"name": "Mine", "query": {}});
    expect(&t.call(&t.guest, Method::POST, "/filters", mine).await, 403, "role.forbidden");
    let bad = json!({"name": "Bad", "query": {"label": ["nope"]}});
    expect(
        &t.call(&t.member, Method::POST, "/filters", bad).await,
        422,
        "validation.label",
    );
    let extra = json!({"name": "Bad", "query": {"extra": 1}});
    expect(
        &t.call(&t.member, Method::POST, "/filters", extra).await,
        422,
        "validation.unknown_field",
    );
    let path = format!("/filters/{fid}");
    let renamed = t.call(&t.member, Method::PATCH, &path, json!({"name": "Urgent"})).await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    assert_eq!(t.get(&t.guest, "/filters").await.body["items"][0]["name"], "Urgent");
    assert_eq!(t.backlog(&t.guest, &format!("&filter={fid}")).await, [1]);
    assert_eq!(t.call(&t.member, Method::DELETE, &path, Value::Null).await.status, 204);
    assert_eq!(t.get(&t.guest, &format!("/stories?filter={fid}")).await.status, 404);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_summary_counts_the_backlog_a_sprint_and_all(pool: PgPool) {
    let t = task(pool).await;
    let outsider = person(&t.w, "out").await;
    let c = t.chain().await;
    t.story_as(&t.member, json!({"title": "One", "priority": "urgent"})).await;
    t.story_as(&t.member, json!({"title": "Two", "priority": "urgent"})).await;
    t.story_as(&t.member, json!({"title": "Three", "priority": "low"})).await;
    t.story_as(&t.member, json!({"title": "In sprint", "sprintId": c.sprint}))
        .await;
    let gone = t.story("Deleted").await;
    let path = format!("/stories/{}", reference(&gone));
    assert_eq!(t.call(&t.owner, Method::DELETE, &path, Value::Null).await.status, 204);

    let backlog = t.get(&t.guest, "/stories/summary?sprint=none").await;
    assert_schema("StorySummary", &backlog.body);
    let b = &backlog.body;
    assert_eq!((b["total"].clone(), b["byPriority"]["urgent"].clone()), (json!(3), json!(2)));
    assert_eq!(
        (b["byPriority"]["high"].clone(), b["byStatus"]["idea"].clone()),
        (json!(0), json!(3))
    );
    assert_eq!(b["byStatus"]["done"], 0);
    let one = t.get(&t.guest, &format!("/stories/summary?sprint={}", c.sprint)).await;
    assert_eq!(one.body["total"], 1);
    assert_eq!(t.get(&t.guest, "/stories/summary").await.body["total"], 4);
    expect(
        &t.get(&t.guest, "/stories/summary?sprint=nope").await,
        422,
        "validation.sprint",
    );
    assert_eq!(t.get(&outsider, "/stories/summary").await.status, 404);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_activity_lists_the_projects_story_history_newest_first(pool: PgPool) {
    let t = task(pool).await;
    let outsider = person(&t.w, "out").await;
    let a = t.story("Alpha").await;
    let b = t.story("Beta").await;
    let c = t.story("Gamma").await;
    let pa = format!("/stories/{}", reference(&a));
    assert_eq!(
        t.call(&t.member, Method::PATCH, &pa, json!({"priority": "high"}))
            .await
            .status,
        200
    );
    let pc = format!("/stories/{}", reference(&c));
    assert_eq!(t.call(&t.owner, Method::DELETE, &pc, Value::Null).await.status, 204);

    let first = t.get(&t.guest, "/activity?limit=2").await;
    assert_schema("StoryActivityPage", &first.body);
    let items = &first.body["items"];
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["kind"], "updated");
    assert_eq!(items[0]["story"]["ref"], reference(&a));
    assert_eq!(items[0]["story"]["title"], "Alpha");
    assert_eq!(items[0]["actor"]["id"], t.member.id.to_string());
    assert_eq!(items[1]["story"]["ref"], reference(&b));
    assert!(items[0]["id"].as_i64() > items[1]["id"].as_i64());
    let cursor = first.body["nextCursor"].as_str().unwrap();
    let rest = t.get(&t.guest, &format!("/activity?limit=50&cursor={cursor}")).await;
    let refs: Vec<&str> = rest.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["story"]["ref"].as_str().unwrap())
        .collect();
    // Alpha's "created"; Gamma, deleted, is left out
    assert_eq!(refs, [reference(&a)]);
    assert!(rest.body.get("nextCursor").is_none());
    expect(&t.get(&t.guest, "/activity?cursor=x").await, 422, "validation.cursor");
    assert_eq!(t.get(&outsider, "/activity").await.status, 404);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn sprints_list_the_cycle_docs_fields(pool: PgPool) {
    let t = task(pool).await;
    let c = t.chain().await;
    let plan: Uuid = sqlx::query_scalar("select parent_id from docs where id = $1::uuid")
        .bind(&c.cycle)
        .fetch_one(&t.w.state.pool)
        .await
        .unwrap();
    let list = t.get(&t.guest, "/sprints").await;
    assert_eq!(list.status, 200, "{}", list.body);
    assert_schema("SprintList", &list.body);
    let items = list.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], c.sprint.as_str());
    assert_eq!(items[0]["planId"], plan.to_string());
    assert_eq!(items[0]["state"], "planned");
    let active = t.get(&t.guest, "/sprints?state=active").await;
    assert!(active.body["items"].as_array().unwrap().is_empty());
}
