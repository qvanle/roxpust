//! The doc tree, the guard, Archive, Trash and templates (AC-2.1, AC-2.2), ported from the prototype's WikiTreeIT and
//! WikiGuardIT.
mod common;
use axum::http::Method;
use common::{Caller, Reply, World, assert_schema, expect};
use roxpust::blocks::{self, Owner};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const BASE: &str = "/api/v1/projects/alpha";

struct Person {
    id: Uuid,
    browser: Caller,
}

struct Wiki {
    w: World,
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

async fn wiki(pool: PgPool, vars: &[(&str, &str)]) -> Wiki {
    let w = World::new(pool, vars);
    let owner = person(&w, "olive").await;
    let admin = person(&w, "adam").await;
    let member = person(&w, "mina").await;
    let guest = person(&w, "gus").await;
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(
        w.call(&owner.browser, Method::POST, "/api/v1/projects", body).await.status,
        201
    );
    for (handle, role) in [("adam", "admin"), ("mina", "member"), ("gus", "guest")] {
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&owner.browser, Method::POST, &format!("{BASE}/members"), body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    Wiki {
        w,
        owner,
        admin,
        member,
        guest,
    }
}

fn id(doc: &Value) -> String {
    doc["id"].as_str().unwrap().to_string()
}

#[track_caller]
fn shaped(reply: &Reply, status: u16, schema: &str) -> Value {
    assert_eq!(reply.status, status, "{}", reply.body);
    assert_schema(schema, &reply.body);
    reply.body.clone()
}

impl Wiki {
    async fn get(&self, who: &Person, path: &str) -> Reply {
        self.w.get(&who.browser, &format!("{BASE}/{path}")).await
    }

    async fn call(&self, who: &Person, method: Method, path: &str, body: Value) -> Reply {
        self.w.call(&who.browser, method, &format!("{BASE}/{path}"), body).await
    }

    async fn post(&self, who: &Person, path: &str, body: Value) -> Reply {
        self.call(who, Method::POST, path, body).await
    }

    async fn patch(&self, who: &Person, doc: &str, body: Value) -> Reply {
        self.call(who, Method::PATCH, &format!("docs/{doc}"), body).await
    }

    async fn create(&self, who: &Person, body: Value) -> Value {
        let made = self.post(who, "docs", body).await;
        let doc = shaped(&made, 201, "Doc");
        assert_eq!(made.headers["location"], format!("docs/{}", id(&doc)));
        assert_eq!(made.headers["etag"], "\"0\"");
        doc
    }

    /// The doc's body as Markdown.
    async fn body(&self, doc: &Value) -> String {
        let doc = Uuid::parse_str(&id(doc)).unwrap();
        let mut db = self.w.state.pool.acquire().await.unwrap();
        let project = sqlx::query_scalar("select project_id from docs where id = $1")
            .bind(doc)
            .fetch_one(&mut *db)
            .await
            .unwrap();
        let owner = Owner::doc(project, "alpha", doc);
        blocks::markdown_of(&mut db, &owner).await.unwrap()
    }

    /// The sub-doc of a cycle with this title.
    async fn sub(&self, cycle: &Value, title: &str) -> Value {
        let tree = self.tree(&self.member).await;
        let found = tree["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["parentId"] == cycle["id"] && n["title"] == title);
        found.unwrap().clone()
    }

    async fn doc(&self, who: &Person, name: &str) -> Value {
        shaped(&self.get(who, &format!("docs/{name}")).await, 200, "Doc")
    }

    async fn tree(&self, who: &Person) -> Value {
        shaped(&self.get(who, "docs/tree").await, 200, "DocTree")
    }

    /// The titles under a doc, in tree order.
    async fn children(&self, parent: &str) -> Vec<String> {
        titles(&self.tree(&self.member).await, |n| n["parentId"] == parent)
    }

    async fn activity(&self, doc: &str) -> Value {
        shaped(
            &self.get(&self.guest, &format!("docs/{doc}/activity")).await,
            200,
            "AuditPage",
        )["items"]
            .clone()
    }

    /// Reliability › Self-serve ops › Runbooks › Plan 1 › Cycle 1, as in the AC-2 fixtures.
    async fn chain(&self) -> [Value; 5] {
        let m = &self.member;
        let pillar = self.create(m, json!({"root": "chain", "title": "Reliability"})).await;
        let strategy = self
            .create(m, json!({"parentId": pillar["id"], "title": "Self-serve ops"}))
            .await;
        let tactic = self.create(m, json!({"parentId": strategy["id"], "title": "Runbooks"})).await;
        let plan = self.create(m, json!({"parentId": tactic["id"], "title": ""})).await;
        let cycle = self
            .create(m, json!({"parentId": plan["id"], "title": "261130-runbooks"}))
            .await;
        [pillar, strategy, tactic, plan, cycle]
    }

    async fn free(&self, title: &str) -> Value {
        self.create(&self.member, json!({"root": "free", "title": title})).await
    }

    async fn gate(&self, number: u8, user: Uuid) {
        let set = self
            .call(
                &self.owner,
                Method::PUT,
                &format!("gates/{number}"),
                json!({"ownerUserId": user}),
            )
            .await;
        assert_eq!(set.status, 200, "{}", set.body);
    }
}

fn titles(tree: &Value, keep: impl Fn(&Value) -> bool) -> Vec<String> {
    tree["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| keep(n))
        .map(|n| n["title"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn create_takes_the_type_the_parent_allows_and_numbers_plans_and_cycles(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [pillar, strategy, tactic, plan, cycle] = k.chain().await;
    assert_eq!(pillar["type"], "pillar");
    assert_eq!(strategy["type"], "strategy");
    assert_eq!(tactic["type"], "tactic");
    assert_eq!(plan["title"], "Plan 1");
    assert_eq!(cycle["title"], "Cycle 1: 261130-runbooks");
    assert_eq!(strategy["status"], "draft");
    let free = k.free("Notes").await;
    assert_eq!(free["type"], "free");
    assert_eq!(free["status"], Value::Null);
    expect(
        &k.post(&k.guest, "docs", json!({"root": "free", "title": "Notes"})).await,
        403,
        "role.forbidden",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_guard_refuses_with_the_rule_named(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [pillar, _, tactic, plan, cycle] = k.chain().await;
    let m = &k.member;
    for (body, detail) in [
        (
            json!({"parentId": pillar["id"], "type": "plan", "title": "x"}),
            "A plan must sit under a tactic",
        ),
        (
            json!({"parentId": tactic["id"], "type": "cycle", "title": "261130-x"}),
            "A cycle must sit under a plan",
        ),
        (
            json!({"root": "free", "type": "strategy", "title": "x"}),
            "A strategy must sit under a pillar",
        ),
    ] {
        let refused = k.post(m, "docs", body).await;
        expect(&refused, 422, "guard.parent_type");
        assert_eq!(refused.body["detail"], detail);
    }
    // no plan or cycle number was used up by the refusals
    let next = k.create(m, json!({"parentId": tactic["id"]})).await;
    assert_eq!(next["title"], "Plan 2");
    let notes = json!({"parentId": plan["id"], "type": "free", "title": "Notes"});
    expect(&k.post(m, "docs", notes).await, 422, "guard.parent_type");
    let notes = json!({"parentId": plan["id"], "title": "Notes"});
    expect(&k.post(m, "docs", notes).await, 422, "guard.title");
    for extra in [
        json!({"parentId": cycle["id"], "title": "Extra"}),
        json!({"parentId": cycle["id"], "type": "subdoc", "title": "Extra"}),
    ] {
        expect(&k.post(m, "docs", extra).await, 422, "guard.parent_type");
    }
    let free = k.free("Notes").await;
    expect(
        &k.patch(m, &id(&free), json!({"type": "tactic"})).await,
        422,
        "guard.parent_type",
    );
    expect(
        &k.patch(m, &id(&tactic), json!({"type": "strategy"})).await,
        422,
        "guard.parent_type",
    );
    let nowhere = json!({"title": "x"});
    expect(&k.post(m, "docs", nowhere).await, 422, "validation.required");
    let orphan = json!({"parentId": Uuid::new_v4(), "title": "x"});
    expect(&k.post(m, "docs", orphan).await, 422, "parent.gone");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_tree_has_both_areas_and_open_nodes_are_per_user(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [.., plan, cycle] = k.chain().await;
    let notes = k.free("Notes").await;
    k.create(&k.member, json!({"parentId": notes["id"], "title": "Meeting 1"}))
        .await;
    let tree = k.tree(&k.guest).await;
    let all = titles(&tree, |_| true);
    for title in ["Reliability", "Cycle 1: 261130-runbooks", "Notes", "Meeting 1"] {
        assert!(all.iter().any(|t| t == title), "{title}: {all:?}");
    }
    let node = tree["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == cycle["id"])
        .unwrap();
    assert_eq!(node["parentId"], plan["id"]);
    assert_eq!(node["slug"], "cycle-1-261130-runbooks");

    let open = json!({"ids": [plan["id"], plan["id"]]});
    assert_eq!(k.call(&k.member, Method::PUT, "docs/expanded", open).await.status, 204);
    assert_eq!(k.tree(&k.member).await["expanded"], json!([plan["id"]]));
    assert_eq!(k.tree(&k.owner).await["expanded"], json!([]));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_rename_gives_a_new_slug_and_the_old_page_redirects(pool: PgPool) {
    let build = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wiki-pages");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(build.join("index.html"), "<title>app</title>").unwrap();
    let k = wiki(pool, &[("ROX_STATIC_DIR", build.to_str().unwrap())]).await;

    let notes = k.free("Notes").await;
    assert_eq!(notes["slug"], "notes");
    let renamed = shaped(&k.patch(&k.member, "notes", json!({"title": "Team notes"})).await, 200, "Doc");
    assert_eq!(renamed["slug"], "team-notes");
    // the API resolves the old slug silently
    assert_eq!(k.doc(&k.member, "notes").await["id"], notes["id"]);
    // the page answers 301 to the new slug, for those who may see it
    let page = k.w.get(&k.member.browser, "/alpha/wiki/notes?x=1").await;
    assert_eq!(page.status, 301);
    assert_eq!(
        page.headers["location"],
        "http://localhost:8080/pma/alpha/wiki/team-notes?x=1"
    );
    assert_eq!(k.w.get(&Caller::default(), "/alpha/wiki/notes").await.status, 200);
    assert_eq!(k.w.get(&k.member.browser, "/alpha/wiki/team-notes").await.status, 200);
    assert_eq!(k.activity(&id(&notes)).await[0]["action"], "doc.renamed");

    assert_eq!(k.free("Notes").await["slug"], "notes-2");
    assert_eq!(k.free("Kế hoạch đội").await["slug"], "ke-hoach-doi");

    let stale =
        k.w.send_with(
            &k.member.browser,
            Method::PATCH,
            &format!("{BASE}/docs/{}", id(&notes)),
            ("if-match", "\"0\""),
            json!({"title": "Notes 3"}),
        )
        .await;
    expect(&stale, 409, "version.conflict");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn docs_made_at_once_with_one_title_each_keep_a_slug_of_their_own(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    for _ in 0..3 {
        let made = futures_util::future::join_all((0..8).map(|_| k.free("Same title"))).await;
        for doc in &made {
            assert!(doc["slug"].as_str().is_some_and(|s| s.starts_with("same-title")), "{doc}");
        }
    }
    let rows: Vec<(i64, i64)> =
        sqlx::query_as("select count(*), count(distinct doc_id) from doc_slugs where is_current group by project_id")
            .fetch_all(&k.w.state.pool)
            .await
            .unwrap();
    assert_eq!(rows, vec![(24, 24)], "every doc has exactly one current slug");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn moves_stay_inside_the_rules_and_keep_their_order(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [pillar, .., cycle] = k.chain().await;
    let m = &k.member;
    let notes = k.free("Notes").await;
    let meeting = k.create(m, json!({"parentId": notes["id"], "title": "Meeting 1"})).await;

    let path = format!("docs/{}/move", id(&meeting));
    let moved = shaped(&k.post(m, &path, json!({"root": "free"})).await, 200, "Doc");
    assert_eq!(moved["parentId"], Value::Null);
    let acts = k.activity(&id(&meeting)).await;
    assert_eq!(acts[0]["action"], "doc.moved");
    assert_eq!(acts[0]["actor"]["id"], m.id.to_string());

    let refused = k
        .post(m, &format!("docs/{}/move", id(&cycle)), json!({"parentId": pillar["id"]}))
        .await;
    expect(&refused, 422, "guard.parent_type");
    assert_eq!(refused.body["detail"], "A cycle must sit under a plan");
    let child = k.create(m, json!({"parentId": notes["id"], "title": "Child"})).await;
    let into_self = k
        .post(m, &format!("docs/{}/move", id(&notes)), json!({"parentId": child["id"]}))
        .await;
    expect(&into_self, 422, "guard.into_self");

    // free roots are now Notes, Meeting 1: make them Meeting 1, Notes
    let path = format!("docs/{}/move", id(&meeting));
    assert_eq!(k.post(m, &path, json!({"root": "free"})).await.status, 200);
    let c = k.free("C").await;
    let path = format!("docs/{}/move", id(&c));
    assert_eq!(k.post(m, &path, json!({"root": "free"})).await.status, 200);
    let path = format!("docs/{}/move", id(&meeting));
    let after = json!({"root": "free", "afterId": notes["id"]});
    assert_eq!(k.post(m, &path, after).await.status, 200);
    let roots = titles(&k.tree(&k.guest).await, |n| n["area"] == "free" && n["parentId"].is_null());
    assert_eq!(roots, ["C", "Notes", "Meeting 1"]);
    let stranger = json!({"root": "free", "afterId": pillar["id"]});
    expect(&k.post(m, &path, stranger).await, 422, "validation.after");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn recent_keeps_the_last_ten_and_a_doc_reads_by_id_slug_and_title_path(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [_, _, tactic, ..] = k.chain().await;
    let m = &k.member;
    let by_id = k.doc(m, &id(&tactic)).await;
    assert_eq!(by_id["type"], "tactic");
    assert_eq!(by_id["owner"]["id"], m.id.to_string());
    assert_eq!(by_id["lastEditor"]["id"], m.id.to_string());
    assert_eq!(by_id["path"].as_array().unwrap().len(), 2);
    assert_eq!(by_id["path"][0]["title"], "Reliability");
    assert_eq!(k.doc(m, "runbooks").await["id"], tactic["id"]);
    let path = "Reliability%2FSelf-serve%20ops%2FRunbooks";
    assert_eq!(k.doc(m, path).await["id"], tactic["id"]);
    expect(&k.get(m, "docs/Reliability%2FNope").await, 404, "not_found");

    let mut opened = Vec::new();
    for i in 0..12 {
        let doc = k.free(&format!("Doc {i}")).await;
        k.doc(m, &id(&doc)).await;
        opened.push(doc["id"].clone());
    }
    let recent = shaped(&k.get(m, "docs/recent").await, 200, "DocNodeList")["items"].clone();
    assert_eq!(recent.as_array().unwrap().len(), 10);
    assert_eq!(recent[0]["id"], opened[11]);
    assert_eq!(recent[9]["id"], opened[2]);
    // a token's read is not "opening it in the app"
    let (script, _) =
        k.w.token(
            &k.owner.browser,
            json!({"name": "ci", "access": "read", "allProjects": true, "projects": []}),
        )
        .await;
    let read = k.w.get(&script, &format!("{BASE}/docs/runbooks")).await;
    assert_eq!(read.status, 200, "{}", read.body);
    let own = shaped(&k.get(&k.owner, "docs/recent").await, 200, "DocNodeList");
    assert_eq!(own["items"], json!([]));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_cycle_comes_with_its_sub_docs_and_takes_dailies(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [.., plan, cycle] = k.chain().await;
    let m = &k.member;
    assert_eq!(
        k.children(&id(&cycle)).await,
        ["Brief", "Scope", "Team", "Risks", "Kickoff", "Review"]
    );
    let brief = k.doc(m, "brief").await;
    expect(
        &k.patch(m, &id(&brief), json!({"title": "Other"})).await,
        422,
        "guard.fixed_subdoc",
    );
    for action in ["archive", "move"] {
        let path = format!("docs/{}/{action}", id(&brief));
        let body = if action == "move" {
            json!({"root": "free"})
        } else {
            Value::Null
        };
        expect(&k.post(m, &path, body).await, 422, "guard.fixed_subdoc");
    }

    let dailies = format!("docs/{}/dailies", id(&cycle));
    let first = k.post(m, &dailies, Value::Null).await;
    let first_doc = shaped(&first, 201, "Doc");
    assert_eq!(first.headers["location"], format!("../{}", id(&first_doc)));
    let second = shaped(&k.post(m, &dailies, Value::Null).await, 201, "Doc");
    assert_eq!(first_doc["title"], "Daily 01");
    assert_eq!(second["title"], "Daily 02");
    assert_eq!(second["subdocKind"], "daily");
    assert_eq!(
        k.children(&id(&cycle)).await,
        ["Brief", "Scope", "Team", "Risks", "Kickoff", "Daily 01", "Daily 02", "Review"]
    );
    let on_daily = format!("docs/{}/dailies", id(&first_doc));
    expect(&k.post(m, &on_daily, Value::Null).await, 422, "guard.parent_type");
    expect(&k.post(&k.guest, &dailies, Value::Null).await, 403, "role.forbidden");

    // a cycle keeps its dates and goal; its sprint reads them
    let dated = json!({"parentId": plan["id"], "title": "261214-x", "cycle": {"start": "2026-12-14"}});
    let dated = shaped(&k.post(m, "docs", dated).await, 201, "Doc");
    assert_eq!(dated["cycle"]["start"], "2026-12-14");
    let backwards = json!({"parentId": plan["id"], "title": "261214-y", "cycle": {"start": "2026-12-14", "end": "2026-12-01"}});
    expect(&k.post(m, "docs", backwards).await, 422, "cycle.dates");
    let empty = json!({"parentId": plan["id"], "title": "261214-x", "cycle": {}});
    k.create(m, empty).await;
    expect(
        &k.patch(m, &id(&plan), json!({"cycle": {"goal": "x"}})).await,
        422,
        "cycle.only",
    );
    let free = json!({"root": "free", "title": "Notes", "cycle": {"goal": "x"}});
    expect(&k.post(m, "docs", free).await, 422, "cycle.only");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn only_the_gate_owner_ratifies_and_an_edit_returns_the_doc_to_draft(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [.., plan, _] = k.chain().await;
    let ratify = format!("docs/{}/ratify", id(&plan));
    expect(&k.post(&k.owner, &ratify, Value::Null).await, 403, "ratify.not_gate_owner");
    k.gate(0, k.member.id).await;
    k.gate(1, k.admin.id).await;
    expect(&k.post(&k.admin, &ratify, Value::Null).await, 403, "ratify.not_gate_owner");
    assert_eq!(k.doc(&k.member, &id(&plan)).await["canRatify"], true);
    assert_eq!(k.doc(&k.admin, &id(&plan)).await["canRatify"], false);
    let done = shaped(&k.post(&k.member, &ratify, Value::Null).await, 200, "Doc");
    assert_eq!(done["status"], "ratified");
    assert_eq!(done["ratifiedBy"]["id"], k.member.id.to_string());
    // a second ratify changes nothing
    let again = shaped(&k.post(&k.member, &ratify, Value::Null).await, 200, "Doc");
    assert_eq!(again["version"], done["version"]);

    let cycle = k
        .create(&k.member, json!({"parentId": plan["id"], "title": "261201-more"}))
        .await;
    let ratify_cycle = format!("docs/{}/ratify", id(&cycle));
    expect(
        &k.post(&k.member, &ratify_cycle, Value::Null).await,
        403,
        "ratify.not_gate_owner",
    );
    assert_eq!(k.post(&k.admin, &ratify_cycle, Value::Null).await.status, 200);

    let edited = shaped(
        &k.patch(&k.admin, &id(&plan), json!({"title": "Plan 1: renamed"})).await,
        200,
        "Doc",
    );
    assert_eq!(edited["status"], "draft");
    assert_eq!(edited["draftedBy"]["id"], k.admin.id.to_string());

    let free = k.free("Notes").await;
    k.gate(0, k.owner.id).await;
    let path = format!("docs/{}/ratify", id(&free));
    expect(&k.post(&k.owner, &path, Value::Null).await, 422, "ratify.not_chain");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn archive_and_trash_take_the_subtree_and_give_it_back(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let m = &k.member;
    let notes = k.free("Notes").await;
    let child = k.create(m, json!({"parentId": notes["id"], "title": "Child"})).await;
    let (notes_id, child_id) = (id(&notes), id(&child));

    let archive = format!("docs/{notes_id}/archive");
    assert_eq!(
        shaped(&k.post(m, &archive, Value::Null).await, 200, "Doc")["state"],
        "archived"
    );
    assert_eq!(titles(&k.tree(m).await, |_| true), Vec::<String>::new());
    let bin = shaped(&k.get(&k.guest, "docs/archived").await, 200, "BinList");
    assert_eq!(bin["items"][0]["id"], notes["id"]);
    assert_eq!(bin["items"][0]["children"], 1);
    expect(&k.patch(m, &child_id, json!({"title": "x"})).await, 409, "doc.archived");
    let under = json!({"parentId": notes["id"], "title": "x"});
    expect(&k.post(m, "docs", under).await, 409, "doc.archived");
    let part = format!("docs/{child_id}/unarchive");
    expect(&k.post(m, &part, Value::Null).await, 409, "doc.not_archive_root");
    let back = format!("docs/{notes_id}/unarchive");
    assert_eq!(shaped(&k.post(m, &back, Value::Null).await, 200, "Doc")["state"], "active");
    assert_eq!(titles(&k.tree(m).await, |_| true).len(), 2);

    // the child goes first, so it keeps its own root
    let gone = k.call(m, Method::DELETE, &format!("docs/{child_id}"), Value::Null).await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    let gone = k.call(m, Method::DELETE, &format!("docs/{notes_id}"), Value::Null).await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    assert_eq!(k.doc(m, &notes_id).await["state"], "deleted");
    expect(&k.get(m, "trash").await, 403, "role.forbidden");
    let bin = shaped(&k.get(&k.admin, "trash").await, 200, "BinList");
    assert_eq!(bin["items"].as_array().unwrap().len(), 2);
    assert!(bin["items"][0]["purgeAt"].is_string());
    let restore_child = format!("trash/{child_id}/restore");
    expect(
        &k.post(&k.admin, &restore_child, Value::Null).await,
        409,
        "trash.parent_deleted",
    );
    let restored = k.post(&k.admin, &format!("trash/{notes_id}/restore"), Value::Null).await;
    assert_eq!(shaped(&restored, 200, "Doc")["state"], "active");
    assert_eq!(titles(&k.tree(m).await, |_| true), ["Notes"]);

    expect(&k.call(m, Method::DELETE, "trash", Value::Null).await, 403, "role.forbidden");
    let emptied = k.call(&k.admin, Method::DELETE, "trash", Value::Null).await;
    assert_eq!(emptied.status, 204, "{}", emptied.body);
    expect(&k.get(m, &format!("docs/{child_id}")).await, 404, "not_found");
    assert_eq!(k.doc(m, &notes_id).await["state"], "active");
    let actions = k.w.actions().await;
    for action in [
        "doc.archived",
        "doc.unarchived",
        "doc.deleted",
        "doc.restored",
        "trash.emptied",
    ] {
        assert!(actions.iter().any(|a| a == action), "{action}");
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn owners_and_admins_edit_templates_and_reset_them(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let list = shaped(&k.get(&k.guest, "templates").await, 200, "DocTemplateList")["items"].clone();
    assert_eq!(list.as_array().unwrap().len(), 13);
    assert_eq!(list[0]["id"], "pillar");
    assert_eq!(list[0]["edited"], false);
    assert!(list[0]["markdown"].as_str().unwrap().contains("## Why this matters"));

    let body = json!({"markdown": "## Our free template\n"});
    expect(
        &k.call(&k.member, Method::PUT, "templates/free", body.clone()).await,
        403,
        "role.forbidden",
    );
    expect(
        &k.call(&k.admin, Method::PUT, "templates/nope", body.clone()).await,
        400,
        "validation.invalid",
    );
    for _ in 0..2 {
        let saved = shaped(
            &k.call(&k.admin, Method::PUT, "templates/free", body.clone()).await,
            200,
            "DocTemplate",
        );
        assert_eq!(saved["edited"], true);
        assert_eq!(saved["updatedBy"]["id"], k.admin.id.to_string());
    }
    let daily = json!({"markdown": "## Standup\n"});
    shaped(
        &k.call(&k.owner, Method::PUT, "templates/subdoc-daily", daily).await,
        200,
        "DocTemplate",
    );
    for _ in 0..2 {
        let reset = shaped(
            &k.call(&k.admin, Method::DELETE, "templates/free", Value::Null).await,
            200,
            "DocTemplate",
        );
        assert_eq!(reset["edited"], false);
    }
    let actions = k.w.actions().await;
    assert_eq!(actions.iter().filter(|a| *a == "template.reset").count(), 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_new_doc_starts_with_the_given_markdown_or_its_template(pool: PgPool) {
    let k = wiki(pool, &[]).await;
    let [pillar, _, _, _, cycle] = k.chain().await;
    assert!(k.body(&pillar).await.contains("## Why this matters"));
    let brief = k.sub(&cycle, "Brief").await;
    assert!(k.body(&brief).await.contains("## Purpose"));
    let daily = shaped(
        &k.post(&k.member, &format!("docs/{}/dailies", id(&cycle)), Value::Null).await,
        201,
        "Doc",
    );
    assert!(k.body(&daily).await.contains("## Done since yesterday"));
    let given = k
        .create(
            &k.member,
            json!({"root": "free", "title": "Given", "markdown": "# Hello\n\nfirst **bold**\n"}),
        )
        .await;
    assert!(k.body(&given).await.contains("first **bold**"));

    // an edited template reaches new docs; a reset leaves what was written
    for (template, markdown) in [("free", "## Our free template\n"), ("subdoc-daily", "## Standup\n")] {
        let saved = k
            .call(
                &k.admin,
                Method::PUT,
                &format!("templates/{template}"),
                json!({"markdown": markdown}),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body);
    }
    let ours = k.free("Ours").await;
    assert!(k.body(&ours).await.contains("## Our free template"));
    let standup = shaped(
        &k.post(&k.member, &format!("docs/{}/dailies", id(&cycle)), Value::Null).await,
        201,
        "Doc",
    );
    assert!(k.body(&standup).await.contains("## Standup"));
    let reset = k.call(&k.admin, Method::DELETE, "templates/free", Value::Null).await;
    assert!(reset.status < 300, "{}", reset.body);
    assert!(k.body(&ours).await.contains("## Our free template"));
}
