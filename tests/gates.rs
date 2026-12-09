//! Status flow and gate approvals (AC-3.2), ported from the prototype's GateFlowIT.
mod common;
use axum::http::Method;
use common::{Caller, Reply, World, assert_schema, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct Person {
    id: Uuid,
    browser: Caller,
}

struct Gates {
    w: World,
    owner: Person,
    admin: Person,
    member: Person,
    guest: Person,
}

const BASE: &str = "/api/v1/projects/alpha";

async fn person(w: &World, handle: &str) -> Person {
    let id = w.user(handle, false).await;
    Person {
        id,
        browser: w.browser(id).await,
    }
}

async fn gates(pool: PgPool) -> Gates {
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
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&owner.browser, Method::POST, &format!("{BASE}/members"), body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    let g = Gates {
        w,
        owner,
        admin,
        member,
        guest,
    };
    for (no, who) in [
        (0, &g.owner),
        (3, &g.owner),
        (6, &g.owner),
        (1, &g.admin),
        (2, &g.admin),
        (4, &g.admin),
    ] {
        g.gate(no, Some(who.id)).await;
    }
    g.gate(5, Some(g.member.id)).await;
    g
}

impl Gates {
    async fn gate(&self, no: u8, who: Option<Uuid>) {
        let set = self
            .w
            .call(
                &self.owner.browser,
                Method::PUT,
                &format!("{BASE}/gates/{no}"),
                json!({"ownerUserId": who}),
            )
            .await;
        assert_eq!(set.status, 200, "{}", set.body);
    }

    async fn call(&self, who: &Person, method: Method, path: &str, body: Value) -> Reply {
        self.w.call(&who.browser, method, &format!("{BASE}{path}"), body).await
    }

    /// A story already at `status`, put there by SQL: the fixtures do the same.
    async fn story(&self, title: &str, status: &str) -> Value {
        let s = self
            .call(&self.member, Method::POST, "/stories", json!({"title": title}))
            .await;
        assert_eq!(s.status, 201, "{}", s.body);
        sqlx::query("update stories set status = $1 where id = $2::uuid")
            .bind(status)
            .bind(s.body["id"].as_str().unwrap())
            .execute(&self.w.state.pool)
            .await
            .unwrap();
        s.body
    }

    async fn move_to(&self, who: &Person, s: &Value, to: &str, comment: Option<&str>) -> Reply {
        let mut body = json!({"toStatus": to});
        if let Some(c) = comment {
            body["comment"] = json!(c);
        }
        let path = format!("/stories/{}/move", s["ref"].as_str().unwrap());
        let r = self.call(who, Method::POST, &path, body).await;
        if r.status < 300 {
            assert_schema("MoveResult", &r.body);
        }
        r
    }

    async fn decide(&self, who: &Person, id: &str, verb: &str, body: Value) -> Reply {
        let r = self.call(who, Method::POST, &format!("/approvals/{id}/{verb}"), body).await;
        if r.status == 200 {
            assert_schema("MoveResult", &r.body);
        }
        r
    }

    async fn status(&self, s: &Value) -> String {
        let got = self
            .call(
                &self.member,
                Method::GET,
                &format!("/stories/{}", s["ref"].as_str().unwrap()),
                Value::Null,
            )
            .await;
        got.body["status"].as_str().unwrap().to_string()
    }

    /// The story's history kinds, oldest first.
    async fn history(&self, s: &Value) -> Vec<String> {
        let path = format!("/stories/{}/activity", s["ref"].as_str().unwrap());
        let got = self.call(&self.member, Method::GET, &path, Value::Null).await;
        let mut kinds: Vec<String> = got.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["kind"].as_str().unwrap().to_string())
            .collect();
        kinds.reverse();
        kinds
    }

    async fn waiting(&self, who: &Person) -> Value {
        let got = self.call(who, Method::GET, "/approvals", Value::Null).await;
        assert_eq!(got.status, 200, "{}", got.body);
        assert_schema("ApprovalList", &got.body);
        got.body["items"].clone()
    }
}

fn approval(r: &Reply) -> String {
    r.body["approval"]["id"].as_str().unwrap().to_string()
}

/// `wanted` appears in `all` in this order, not necessarily side by side.
fn in_order(all: &[String], wanted: &[&str]) -> bool {
    let mut it = all.iter();
    wanted.iter().all(|w| it.any(|a| a == w))
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_1_every_project_has_the_same_seven_statuses(pool: PgPool) {
    let g = gates(pool).await;
    let got = g.call(&g.guest, Method::GET, "/statuses", Value::Null).await;
    assert_schema("StatusList", &got.body);
    let names: Vec<&str> = got.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["idea", "refining", "ready", "specifying", "implementing", "review", "done"]
    );
    assert!(got.body["items"][0].get("gate").is_none());
    assert_eq!(got.body["items"][5]["gate"], 5);
    assert_eq!(got.body["items"][6]["gate"], 6);
    let added = g
        .call(&g.owner, Method::POST, "/statuses", json!({"status": "blocked"}))
        .await;
    assert!([404, 405].contains(&added.status));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_2_skipping_a_status_is_refused(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Ready one", "ready").await;
    expect(&g.move_to(&g.admin, &s, "implementing", None).await, 422, "status.one_step");
    assert_eq!(g.status(&s).await, "ready");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_4_and_5_a_member_asks_at_gate_6_and_the_owner_approves(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("In review", "review").await;
    let r = g.move_to(&g.member, &s, "done", None).await;
    assert_eq!(r.status, 202, "{}", r.body);
    assert_eq!(r.body["story"]["status"], "review");
    assert_eq!(r.body["story"]["waiting"]["owner"]["id"], g.owner.id.to_string());
    assert_eq!(r.body["approval"]["gate"], 6);
    let id = approval(&r);
    // only the owner decides
    expect(&g.decide(&g.member, &id, "approve", Value::Null).await, 403, "role.forbidden");
    expect(&g.decide(&g.admin, &id, "approve", Value::Null).await, 403, "role.forbidden");
    let done = g.decide(&g.owner, &id, "approve", Value::Null).await;
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(done.body["story"]["status"], "done");
    assert_eq!(done.body["approval"]["state"], "approved");
    // the owner hears about it in the bell, not by email (FR-3.6.6)
    let asked: i64 = sqlx::query_scalar("select count(*) from notifications where user_id = $1 and kind = 'approval_requested'")
        .bind(g.owner.id)
        .fetch_one(&g.w.state.pool)
        .await
        .unwrap();
    assert_eq!(asked, 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_6_a_rejection_keeps_the_status_and_the_note_becomes_the_owners_comment(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Rejected", "review").await;
    let id = approval(&g.move_to(&g.member, &s, "done", None).await);
    let r = g.decide(&g.owner, &id, "reject", json!({"note": "Missing tests"})).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["story"]["status"], "review");
    assert!(r.body["story"].get("waiting").is_none());
    let said: String = sqlx::query_scalar(
        "select c.author_id::text || ' ' || c.body_md from comments c join comment_threads t on t.id = c.thread_id
         where t.target_type = 'story' and t.target_id = $1::uuid",
    )
    .bind(s["id"].as_str().unwrap())
    .fetch_one(&g.w.state.pool)
    .await
    .unwrap();
    assert_eq!(said, format!("{} Missing tests", g.owner.id));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_7_the_gate_owners_own_move_passes_at_once_self_approved(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Idea", "idea").await;
    let r = g.move_to(&g.admin, &s, "refining", None).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["story"]["status"], "refining");
    assert_eq!(r.body["approval"]["state"], "self_approved");
    assert!(in_order(&g.history(&s).await, &["status", "self_approved"]));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_8_and_9_moving_back_needs_a_comment_and_guests_cannot(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Back", "review").await;
    expect(
        &g.move_to(&g.member, &s, "implementing", None).await,
        422,
        "move.comment_required",
    );
    expect(
        &g.move_to(&g.guest, &s, "implementing", Some("No")).await,
        403,
        "role.forbidden",
    );
    let r = g.move_to(&g.member, &s, "implementing", Some("Found a bug")).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["story"]["status"], "implementing");
    assert!(r.body.get("approval").is_none());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_10_a_gate_without_an_owner_is_approved_by_owners_and_admins(pool: PgPool) {
    let g = gates(pool).await;
    g.gate(4, None).await;
    let s = g.story("Ready", "ready").await;
    let r = g.move_to(&g.member, &s, "specifying", None).await;
    assert_eq!(r.status, 202, "{}", r.body);
    let id = approval(&r);
    expect(&g.decide(&g.member, &id, "approve", Value::Null).await, 403, "role.forbidden");
    assert_eq!(g.decide(&g.admin, &id, "approve", Value::Null).await.status, 200);
    assert_eq!(g.status(&s).await, "specifying");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_11_the_waiting_list_shows_gate_story_move_who_owner_and_when(pool: PgPool) {
    let g = gates(pool).await;
    let a = g.story("At five", "specifying").await;
    let b = g.story("At six", "review").await;
    assert_eq!(g.move_to(&g.owner, &a, "implementing", None).await.status, 202);
    assert_eq!(g.move_to(&g.member, &b, "done", None).await.status, 202);
    let items = g.waiting(&g.guest).await;
    assert_eq!(items.as_array().unwrap().len(), 2);
    let first = &items[0];
    assert_eq!(first["gate"], 5);
    assert_eq!(first["story"]["ref"], a["ref"]);
    assert_eq!(
        (first["fromStatus"].clone(), first["toStatus"].clone()),
        (json!("specifying"), json!("implementing"))
    );
    assert_eq!(first["requestedBy"]["id"], g.owner.id.to_string());
    assert_eq!(first["owner"]["id"], g.member.id.to_string());
    assert!(first["requestedAt"].as_str().is_some());
    assert_eq!(first["canDecide"], false);
    // the bell counts what each person can decide
    let bell = g.w.get(&g.member.browser, "/api/v1/me/notifications").await;
    assert_eq!(bell.body["approvalsWaiting"], 1, "{}", bell.body);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_12_a_new_gate_owner_takes_its_waiting_approvals(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Handed over", "review").await;
    let id = approval(&g.move_to(&g.member, &s, "done", None).await);
    g.gate(6, Some(g.member.id)).await;
    let w = &g.waiting(&g.member).await[0];
    assert_eq!(w["owner"]["id"], g.member.id.to_string());
    expect(&g.decide(&g.owner, &id, "approve", Value::Null).await, 403, "role.forbidden");
    assert_eq!(g.decide(&g.member, &id, "approve", Value::Null).await.status, 200);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_13_activity_keeps_every_request_decision_and_move_back(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("History", "review").await;
    let id1 = approval(&g.move_to(&g.member, &s, "done", None).await);
    assert_eq!(
        g.decide(&g.owner, &id1, "reject", json!({"note": "Missing tests"}))
            .await
            .status,
        200
    );
    let id2 = approval(&g.move_to(&g.member, &s, "done", None).await);
    assert_eq!(g.decide(&g.owner, &id2, "approve", Value::Null).await.status, 200);
    assert_eq!(g.move_to(&g.member, &s, "implementing", Some("Reopened")).await.status, 200);
    let kinds = g.history(&s).await;
    let wanted = [
        "approval_requested",
        "rejected",
        "approval_requested",
        "status",
        "approved",
        "moved_back",
    ];
    assert!(in_order(&kinds, &wanted), "{kinds:?}");
    let path = format!("/stories/{}/activity", s["ref"].as_str().unwrap());
    let items = g.call(&g.member, Method::GET, &path, Value::Null).await.body["items"].clone();
    for a in items.as_array().unwrap() {
        assert!(a["at"].as_str().is_some() && a["actor"]["id"].as_str().is_some());
    }
    let actions = g.w.actions().await;
    for action in [
        "approval.requested",
        "approval.rejected",
        "approval.approved",
        "story.moved_back",
    ] {
        assert!(actions.contains(&action.to_string()), "{action}");
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_15_a_second_request_while_one_waits_is_refused(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Waiting", "review").await;
    assert_eq!(g.move_to(&g.member, &s, "done", None).await.status, 202);
    expect(&g.move_to(&g.admin, &s, "done", None).await, 409, "approval.pending");
    let pending: i64 = sqlx::query_scalar("select count(*) from approvals where story_id = $1::uuid and state = 'pending'")
        .bind(s["id"].as_str().unwrap())
        .fetch_one(&g.w.state.pool)
        .await
        .unwrap();
    assert_eq!(pending, 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_16_moving_back_cancels_the_waiting_approval(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Cancel", "review").await;
    assert_eq!(g.move_to(&g.member, &s, "done", None).await.status, 202);
    assert_eq!(g.move_to(&g.member, &s, "implementing", Some("Not yet")).await.status, 200);
    assert_eq!(g.waiting(&g.member).await, json!([]));
    assert!(in_order(
        &g.history(&s).await,
        &["approval_requested", "cancelled", "moved_back"]
    ));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_2_17_a_blocked_story_may_ask_and_the_approval_names_its_blocker(pool: PgPool) {
    let g = gates(pool).await;
    let blocker = g.story("Blocker", "implementing").await;
    let s = g.story("Blocked", "ready").await;
    let links = format!("/stories/{}/links", blocker["ref"].as_str().unwrap());
    let linked = g
        .call(&g.member, Method::POST, &links, json!({"kind": "blocks", "to": s["ref"]}))
        .await;
    assert_eq!(linked.status, 201);
    let r = g.move_to(&g.member, &s, "specifying", None).await;
    assert_eq!(r.status, 202);
    let listed = &g.waiting(&g.admin).await[0];
    assert_eq!(listed["blocked"], true);
    assert_eq!(listed["blockedBy"][0]["ref"], blocker["ref"]);
    assert_eq!(listed["canDecide"], true);
    assert_eq!(r.body["approval"]["id"], listed["id"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_first_of_two_moves_wins_the_other_gets_409(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Raced", "idea").await;
    let path = format!("{BASE}/stories/{}", s["ref"].as_str().unwrap());
    let version = g.w.get(&g.member.browser, &path).await.body["version"].as_i64().unwrap();
    let tag = format!("\"{version}\"");
    let mv = format!("{path}/move");
    let body = json!({"toStatus": "refining"});
    let first =
        g.w.send_with(&g.admin.browser, Method::POST, &mv, ("if-match", &tag), body.clone())
            .await;
    assert_eq!(first.status, 200, "{}", first.body);
    let second =
        g.w.send_with(&g.admin.browser, Method::POST, &mv, ("if-match", &tag), body)
            .await;
    expect(&second, 409, "version.conflict");
    assert!(second.body["detail"].as_str().unwrap().contains("refining"));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_stale_approval_is_cancelled_and_stays_cancelled(pool: PgPool) {
    let g = gates(pool).await;
    let s = g.story("Moved meanwhile", "review").await;
    let id = approval(&g.move_to(&g.member, &s, "done", None).await);
    // the story moves while it waits, without going through the move (as an import or a fix by hand would)
    sqlx::query("update stories set status = 'implementing' where id = $1::uuid")
        .bind(s["id"].as_str().unwrap())
        .execute(&g.w.state.pool)
        .await
        .unwrap();
    expect(&g.decide(&g.owner, &id, "approve", Value::Null).await, 409, "approval.stale");
    let state: String = sqlx::query_scalar("select state from approvals where id = $1::uuid")
        .bind(&id)
        .fetch_one(&g.w.state.pool)
        .await
        .unwrap();
    assert_eq!(state, "cancelled");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn two_moves_at_the_same_moment_one_applies_the_other_gets_409(pool: PgPool) {
    let g = gates(pool).await;
    for round in 0..5 {
        let s = g.story(&format!("Raced {round}"), "ready").await;
        let path = format!("{BASE}/stories/{}", s["ref"].as_str().unwrap());
        let version = g.w.get(&g.owner.browser, &path).await.body["version"].as_i64().unwrap();
        let tag = format!("\"{version}\"");
        let mv = format!("{path}/move");
        // a step back needs only a comment, and admin owns Gate 4 forward: each applies at once if it gets the story
        let back = json!({"toStatus": "refining", "comment": "Not ready"});
        let forward = json!({"toStatus": "specifying"});
        let (a, b) = tokio::join!(
            g.w.send_with(&g.owner.browser, Method::POST, &mv, ("if-match", &tag), back),
            g.w.send_with(&g.admin.browser, Method::POST, &mv, ("if-match", &tag), forward),
        );
        let mut statuses = [a.status, b.status];
        statuses.sort();
        assert_eq!(statuses, [200, 409], "{} / {}", a.body, b.body);
        let loser = if a.status == 409 { &a } else { &b };
        expect(loser, 409, "version.conflict");
        let winner = if a.status == 200 { &a } else { &b };
        let now = g.w.get(&g.member.browser, &path).await.body;
        assert_eq!(now["status"], winner.body["story"]["status"]);
        assert_eq!(now["version"], version + 1);
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_n_3_gate_owner_changes_approvals_rejections_and_deletes_are_audited(pool: PgPool) {
    let g = gates(pool).await;
    g.gate(4, Some(g.owner.id)).await;
    let approved = g.story("Approved", "review").await;
    let id = approval(&g.move_to(&g.member, &approved, "done", None).await);
    assert_eq!(g.decide(&g.owner, &id, "approve", Value::Null).await.status, 200);
    let rejected = g.story("Rejected", "review").await;
    let id = approval(&g.move_to(&g.member, &rejected, "done", None).await);
    let r = g.decide(&g.owner, &id, "reject", json!({"note": "Not yet"})).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let path = format!("/stories/{}", rejected["ref"].as_str().unwrap());
    assert_eq!(g.call(&g.admin, Method::DELETE, &path, Value::Null).await.status, 204);
    let rows: Vec<(String, Option<String>, Option<String>)> =
        sqlx::query_as("select action, target_type, target_id from audit_log order by id")
            .fetch_all(&g.w.state.pool)
            .await
            .unwrap();
    let has = |action: &str, target: &str| rows.iter().any(|(a, _, t)| a == action && t.as_deref() == Some(target));
    assert!(rows.iter().filter(|(a, ..)| a == "gate.owner_set").count() >= 8, "{rows:?}");
    // decisions are recorded against the story
    let (yes, no) = (approved["id"].as_str().unwrap(), rejected["id"].as_str().unwrap());
    assert!(has("approval.requested", yes) && has("approval.requested", no), "{rows:?}");
    assert!(has("approval.approved", yes), "{rows:?}");
    assert!(has("approval.rejected", no), "{rows:?}");
    assert!(has("story.deleted", rejected["id"].as_str().unwrap()), "{rows:?}");
}
