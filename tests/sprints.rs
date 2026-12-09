//! Sprints, their cycle docs and reports (AC-2.6, AC-3.4, AC-3.5), ported from the prototype's SprintIT, CycleSprintIT
//! and ReportIT.
mod common;
use axum::http::Method;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use common::{Caller, Reply, World, assert_schema, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct Person {
    id: Uuid,
    browser: Caller,
}

struct S {
    w: World,
    owner: Person,
    admin: Person,
    member: Person,
    guest: Person,
    plan: String,
    tactic: String,
}

const BASE: &str = "/api/v1/projects/alpha";
const HCM: chrono_tz::Tz = chrono_tz::Asia::Ho_Chi_Minh;

async fn person(w: &World, handle: &str) -> Person {
    let id = w.user(handle, false).await;
    Person {
        id,
        browser: w.browser(id).await,
    }
}

/// Owner, Admin, Member and Guest in ALPHA, with Reliability › Ops › Runbooks › Plan 1.
async fn setup(pool: PgPool, gate1: bool) -> S {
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
    let mut s = S {
        w,
        owner,
        admin,
        member,
        guest,
        plan: String::new(),
        tactic: String::new(),
    };
    if gate1 {
        s.gate1().await;
    }
    let pillar = s.doc(json!({"root": "chain", "title": "Reliability"})).await;
    let strategy = s.doc(json!({"parentId": pillar["id"], "title": "Ops"})).await;
    let tactic = s.doc(json!({"parentId": strategy["id"], "title": "Runbooks"})).await;
    let plan = s.doc(json!({"parentId": tactic["id"], "title": ""})).await;
    s.plan = id(&plan);
    s.tactic = id(&tactic);
    s
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

fn reference(v: &Value) -> String {
    v["ref"].as_str().unwrap().to_string()
}

fn refs(items: &Value) -> Vec<String> {
    let mut out: Vec<String> = items.as_array().unwrap().iter().map(reference).collect();
    out.sort();
    out
}

fn opens(b: &Value) -> Vec<i64> {
    b["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["open"].as_i64().unwrap())
        .collect()
}

impl S {
    async fn gate1(&self) {
        let set = self
            .call(&self.owner, Method::PUT, "/gates/1", json!({"ownerUserId": self.owner.id}))
            .await;
        assert_eq!(set.status, 200, "{}", set.body);
    }

    async fn call(&self, who: &Person, method: Method, path: &str, body: Value) -> Reply {
        self.w.call(&who.browser, method, &format!("{BASE}{path}"), body).await
    }

    async fn get(&self, who: &Person, path: &str) -> Value {
        let got = self.w.get(&who.browser, &format!("{BASE}{path}")).await;
        assert_eq!(got.status, 200, "{path}: {}", got.body);
        got.body
    }

    async fn doc(&self, body: Value) -> Value {
        let made = self.call(&self.member, Method::POST, "/docs", body).await;
        assert_eq!(made.status, 201, "{}", made.body);
        made.body
    }

    fn today(&self, zone: chrono_tz::Tz) -> NaiveDate {
        self.w.state.clock.now().with_timezone(&zone).date_naive()
    }

    /// A cycle under the plan from `start` to `end`; returns (sprint, cycle).
    async fn cycle(&self, start: NaiveDate, end: NaiveDate, goal: Option<&str>) -> (String, String) {
        let mut fields = json!({"start": start, "end": end});
        if let Some(g) = goal {
            fields["goal"] = json!(g);
        }
        let name = format!("{}-work", start.format("%y%m%d"));
        let c = self.doc(json!({"parentId": self.plan, "title": name, "cycle": fields})).await;
        let cycle = id(&c);
        let sprint: Uuid = sqlx::query_scalar("select id from sprints where cycle_doc_id = $1::uuid")
            .bind(&cycle)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap();
        (sprint.to_string(), cycle)
    }

    async fn sprint(&self, start: NaiveDate, days: i64) -> String {
        self.cycle(start, start + Duration::days(days), Some("Ship it")).await.0
    }

    async fn cycle_of(&self, sprint: &str) -> String {
        let c: Uuid = sqlx::query_scalar("select cycle_doc_id from sprints where id = $1::uuid")
            .bind(sprint)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap();
        c.to_string()
    }

    async fn ratify(&self, sprint: &str) {
        let cycle = self.cycle_of(sprint).await;
        let r = self
            .call(&self.owner, Method::POST, &format!("/docs/{cycle}/ratify"), Value::Null)
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }

    async fn start(&self, who: &Person, sprint: &str) -> Reply {
        let r = self
            .call(who, Method::POST, &format!("/sprints/{sprint}/start"), Value::Null)
            .await;
        if r.status == 200 {
            assert_schema("Sprint", &r.body);
        }
        r
    }

    async fn start_now(&self, sprint: &str) {
        self.ratify(sprint).await;
        let r = self.start(&self.admin, sprint).await;
        assert_eq!(r.status, 200, "{}", r.body);
    }

    async fn close(&self, who: &Person, sprint: &str, placements: Value) -> Reply {
        let r = self
            .call(
                who,
                Method::POST,
                &format!("/sprints/{sprint}/close"),
                json!({"placements": placements}),
            )
            .await;
        if r.status == 200 {
            assert_schema("Sprint", &r.body);
        }
        r
    }

    async fn header(&self, who: &Person, sprint: &str) -> Value {
        let h = self.get(who, &format!("/sprints/{sprint}")).await;
        assert_schema("Sprint", &h);
        h
    }

    async fn story(&self, title: &str, sprint: &str) -> Value {
        let made = self
            .call(
                &self.member,
                Method::POST,
                "/stories",
                json!({"title": title, "sprintId": sprint}),
            )
            .await;
        assert_eq!(made.status, 201, "{}", made.body);
        made.body
    }

    async fn walk(&self, s: &Value, statuses: &[&str]) {
        for st in statuses {
            let r = self
                .call(
                    &self.owner,
                    Method::POST,
                    &format!("/stories/{}/move", reference(s)),
                    json!({"toStatus": st}),
                )
                .await;
            assert_eq!(r.status, 200, "{st}: {}", r.body);
        }
    }

    async fn in_sprint(&self, sprint: &str) -> Value {
        self.get(&self.member, &format!("/stories?sprint={sprint}")).await["items"].clone()
    }

    async fn sprints_count(&self) -> i64 {
        sqlx::query_scalar("select count(*) from sprints")
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap()
    }

    async fn markdown(&self, doc: &str) -> String {
        let r = self
            .w
            .send_headers(
                &self.member.browser,
                Method::GET,
                &format!("{BASE}/docs/{doc}"),
                &[("accept", "text/markdown")],
                "",
                String::new(),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        r.text
    }

    async fn subdoc(&self, cycle: &str, kind: &str) -> String {
        let d: Uuid = sqlx::query_scalar("select id from docs where parent_id = $1::uuid and subdoc_kind = $2")
            .bind(cycle)
            .bind(kind)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap();
        d.to_string()
    }

    async fn archive(&self, doc: &str) -> Reply {
        self.call(&self.member, Method::POST, &format!("/docs/{doc}/archive"), Value::Null)
            .await
    }

    async fn new_sprint(&self, who: &Person, body: Value) -> Value {
        let r = self.call(who, Method::POST, "/sprints", body).await;
        assert_eq!(r.status, 201, "{}", r.body);
        assert_schema("Sprint", &r.body);
        r.body
    }

    // ---- reports, on the movable clock

    /// Moves the clock on; sessions would expire, so everyone signs in again.
    async fn advance(&mut self, by: Duration) {
        assert!(by >= Duration::zero(), "the clock only moves forward");
        self.w.state.clock.advance(by);
        for p in [&mut self.owner, &mut self.admin, &mut self.member, &mut self.guest] {
            p.browser = self.w.browser(p.id).await;
        }
    }

    /// To a local time in Ho Chi Minh City.
    async fn at(&mut self, day: NaiveDate, hour: u32, minute: u32) {
        let t: DateTime<Utc> = HCM
            .from_local_datetime(&day.and_hms_opt(hour, minute, 0).unwrap())
            .unwrap()
            .with_timezone(&Utc);
        let by = t - self.w.state.clock.now();
        self.advance(by).await;
    }

    async fn zone(&self, z: &str) {
        let v = self.get(&self.owner, "").await["version"].as_i64().unwrap();
        let r = self
            .w
            .send_with(
                &self.owner.browser,
                Method::PATCH,
                BASE,
                ("if-match", &format!("\"{v}\"")),
                json!({"timeZone": z}),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }

    /// A story in the sprint, walked to Review by the Owner.
    async fn ready_for_done(&self, sprint: &str, n: usize) -> String {
        let s = self.story(&format!("S{n}"), sprint).await;
        self.walk(&s, &["refining", "ready", "specifying", "implementing", "review"])
            .await;
        reference(&s)
    }

    async fn move_to(&self, r: &str, to: &str) {
        let m = self
            .call(
                &self.owner,
                Method::POST,
                &format!("/stories/{r}/move"),
                json!({"toStatus": to}),
            )
            .await;
        assert_eq!(m.status, 200, "{}", m.body);
    }

    async fn burndown(&self, sprint: &str) -> Value {
        let b = self.get(&self.member, &format!("/sprints/{sprint}/burndown")).await;
        assert_schema("Burndown", &b);
        b
    }
}

// ---- SprintIT (AC-3.4)

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_2_start_needs_a_ratified_cycle_doc_and_only_owners_and_admins_start_or_close(pool: PgPool) {
    let s = setup(pool, true).await;
    let sp = s.sprint(s.today(chrono_tz::UTC), 10).await;
    expect(&s.start(&s.admin, &sp).await, 422, "sprint.not_ratified");
    s.ratify(&sp).await;
    assert_eq!(s.start(&s.member, &sp).await.status, 403);
    assert_eq!(s.header(&s.member, &sp).await["canManage"], false);
    let started = s.start(&s.admin, &sp).await;
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(started.body["state"], "active");
    assert_eq!(started.body["canManage"], true);
    expect(&s.start(&s.admin, &sp).await, 409, "sprint.state");
    assert_eq!(s.close(&s.member, &sp, json!([])).await.status, 403);
    assert_eq!(s.close(&s.guest, &sp, json!([])).await.status, 403);
    assert!(s.w.actions().await.contains(&"sprint.started".to_string()));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_3_any_number_are_active_at_once(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let a = s.sprint(today, 10).await;
    let b = s.sprint(today + Duration::days(11), 10).await;
    s.start_now(&a).await;
    s.start_now(&b).await;
    let active = s.get(&s.guest, "/sprints?state=active").await;
    assert_schema("SprintList", &active);
    assert_eq!(active["items"].as_array().unwrap().len(), 2);
    let r = s.w.get(&s.guest.browser, &format!("{BASE}/sprints?state=nope")).await;
    assert_eq!(r.status, 400, "{}", r.body);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_4_a_story_is_in_one_sprint_at_a_time(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let a = s.sprint(today, 10).await;
    let b = s.sprint(today + Duration::days(11), 10).await;
    let st = s.story("Moving", &a).await;
    let r = s
        .call(
            &s.member,
            Method::POST,
            &format!("/stories/{}/plan", reference(&st)),
            json!({"sprintId": b}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(s.in_sprint(&a).await.as_array().unwrap().is_empty());
    assert_eq!(s.in_sprint(&b).await.as_array().unwrap().len(), 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_6_the_header_shows_dates_days_left_goal_and_done_of_total(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let sp = s.sprint(today - Duration::days(5), 10).await;
    let done = s.story("Done one", &sp).await;
    s.story("Open one", &sp).await;
    s.walk(&done, &["refining", "ready", "specifying", "implementing", "review", "done"])
        .await;
    let h = s.header(&s.guest, &sp).await;
    assert_eq!(h["start"], json!(today - Duration::days(5)));
    assert_eq!(h["end"], json!(today + Duration::days(5)));
    assert_eq!(h["daysLeft"], 5);
    assert_eq!(h["goal"], "Ship it");
    assert_eq!(h["done"], 1);
    assert_eq!(h["total"], 2);
    assert!(!h["slug"].as_str().unwrap().is_empty());
    assert_eq!(h["ratified"], false);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_11_close_sends_open_stories_to_the_next_planned_sprint_or_where_told(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let now = s.sprint(today, 10).await;
    let next = s.sprint(today + Duration::days(11), 10).await;
    s.start_now(&now).await;
    let a = s.story("A", &now).await;
    let b = s.story("B", &now).await;
    let c = s.story("C", &now).await;
    let d = s.story("Done", &now).await;
    s.walk(&d, &["refining", "ready", "specifying", "implementing", "review", "done"])
        .await;
    assert_eq!(s.header(&s.admin, &now).await["closeDefault"], next.as_str());
    let closed = s
        .close(&s.admin, &now, json!([{"story": reference(&c), "sprintId": null}]))
        .await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    assert_eq!(closed.body["state"], "closed");
    assert_eq!(closed.body["done"], 1);
    assert_eq!(closed.body["total"], 4);
    let mut want = vec![reference(&a), reference(&b)];
    want.sort();
    assert_eq!(refs(&s.in_sprint(&next).await), want);
    assert_eq!(refs(&s.in_sprint("none").await), vec![reference(&c)]);
    assert_eq!(s.in_sprint(&now).await.as_array().unwrap().len(), 1);
    assert!(s.w.actions().await.contains(&"sprint.closed".to_string()));
    let carried: i64 = sqlx::query_scalar("select count(*) from story_activity where kind = 'carried'")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(carried, 3);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_12_with_no_planned_sprint_the_default_is_the_backlog(pool: PgPool) {
    let s = setup(pool, true).await;
    let now = s.sprint(s.today(chrono_tz::UTC), 10).await;
    s.start_now(&now).await;
    s.story("Open", &now).await;
    let h = s.header(&s.admin, &now).await;
    assert!(h.get("closeDefault").is_none_or(Value::is_null));
    assert_eq!(s.close(&s.admin, &now, json!([])).await.status, 200);
    assert_eq!(s.in_sprint("none").await.as_array().unwrap().len(), 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_13_a_closed_sprint_is_read_only_but_its_stories_and_counts_still_show(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let now = s.sprint(today, 10).await;
    let next = s.sprint(today + Duration::days(11), 10).await;
    s.start_now(&now).await;
    let d = s.story("Done", &now).await;
    s.walk(&d, &["refining", "ready", "specifying", "implementing", "review", "done"])
        .await;
    assert_eq!(s.close(&s.admin, &now, json!([])).await.status, 200);
    let r = reference(&d);
    let moved = s
        .call(
            &s.owner,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "review", "comment": "Again"}),
        )
        .await;
    expect(&moved, 409, "sprint.closed");
    let patched = s
        .call(
            &s.member,
            Method::PATCH,
            &format!("/stories/{r}"),
            json!({"title": "Renamed"}),
        )
        .await;
    expect(&patched, 409, "sprint.closed");
    let planned = s
        .call(
            &s.member,
            Method::POST,
            &format!("/stories/{r}/plan"),
            json!({"sprintId": next}),
        )
        .await;
    expect(&planned, 409, "sprint.closed");
    let late = s
        .call(&s.member, Method::POST, "/stories", json!({"title": "Late", "sprintId": now}))
        .await;
    expect(&late, 409, "sprint.closed");
    expect(&s.close(&s.admin, &now, json!([])).await, 409, "sprint.state");
    let h = s.header(&s.guest, &now).await;
    assert_eq!(h["done"], 1);
    assert_eq!(h["total"], 1);
    assert_eq!(h["state"], "closed");
    assert!(h.get("daysLeft").is_none_or(Value::is_null));
    let items = s.get(&s.guest, &format!("/stories?sprint={now}")).await["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_15_a_pending_approval_travels_with_its_story_at_close(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let now = s.sprint(today, 10).await;
    let next = s.sprint(today + Duration::days(11), 10).await;
    s.start_now(&now).await;
    let st = s.story("Waiting", &now).await;
    s.walk(&st, &["refining", "ready", "specifying", "implementing", "review"])
        .await;
    // Gate 6 belongs to someone else, so the member's Done waits
    let gate = s
        .call(&s.owner, Method::PUT, "/gates/6", json!({"ownerUserId": s.owner.id}))
        .await;
    assert_eq!(gate.status, 200, "{}", gate.body);
    let r = reference(&st);
    let moved = s
        .call(
            &s.member,
            Method::POST,
            &format!("/stories/{r}/move"),
            json!({"toStatus": "done"}),
        )
        .await;
    assert_eq!(moved.status, 202, "{}", moved.body);
    let approval = moved.body["approval"]["id"].as_str().unwrap().to_string();
    let closed = s.close(&s.admin, &now, json!([{"story": r, "sprintId": next}])).await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    let pending = s.get(&s.guest, "/approvals?state=pending").await;
    assert!(
        pending["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == approval.as_str())
    );
    let ok = s
        .call(&s.owner, Method::POST, &format!("/approvals/{approval}/approve"), json!({}))
        .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    let after = s.get(&s.member, &format!("/stories/{r}")).await;
    assert_eq!(after["status"], "done");
    assert_eq!(after["sprintId"], next.as_str());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn placements_must_be_open_stories_of_this_sprint_and_targets_not_closed(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let now = s.sprint(today, 10).await;
    s.start_now(&now).await;
    let elsewhere = s.sprint(today + Duration::days(30), 3).await;
    let other = s.story("Elsewhere", &elsewhere).await;
    let here = s.story("Here", &now).await;
    expect(
        &s.close(&s.admin, &now, json!([{"story": reference(&other)}])).await,
        422,
        "sprint.placement",
    );
    expect(
        &s.close(&s.admin, &now, json!([{"story": "9999"}])).await,
        422,
        "sprint.placement",
    );
    expect(
        &s.close(&s.admin, &now, json!([{"story": reference(&here), "sprintId": now}]))
            .await,
        422,
        "sprint.placement",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_4_8_swimlanes_are_kept_per_user(pool: PgPool) {
    let s = setup(pool, true).await;
    let mine = s.get(&s.member, "/board-prefs").await;
    assert_schema("BoardPrefs", &mine);
    assert_eq!(mine["swimlanes"], false);
    let put = s
        .call(&s.member, Method::PUT, "/board-prefs", json!({"swimlanes": true}))
        .await;
    assert_eq!(put.status, 200, "{}", put.body);
    assert_eq!(s.get(&s.member, "/board-prefs").await["swimlanes"], true);
    assert_eq!(s.get(&s.admin, "/board-prefs").await["swimlanes"], false);
}

// ---- CycleSprintIT (AC-2.6)

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_1_a_member_makes_a_sprint_and_its_cycle_doc_with_sub_docs_come_with_it(pool: PgPool) {
    let s = setup(pool, false).await;
    let today = s.today(chrono_tz::UTC);
    let made = s
        .call(
            &s.member,
            Method::POST,
            "/sprints",
            json!({"planId": s.plan, "name": "261214-runbooks", "start": today,
                   "end": today + Duration::days(13), "goal": "Runbooks for every alert"}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    assert_schema("Sprint", &made.body);
    let sp = made.body;
    let title = sp["title"].as_str().unwrap();
    assert!(title.starts_with("Cycle ") && title.ends_with(": 261214-runbooks"), "{title}");
    assert_eq!(sp["state"], "planned");
    assert_eq!(sp["planId"], s.plan.as_str());
    assert_eq!(sp["goal"], "Runbooks for every alert");
    assert_eq!(sp["start"], json!(today));
    let kinds: Vec<String> = sqlx::query_scalar("select subdoc_kind from docs where parent_id = $1::uuid order by sort_key")
        .bind(sp["cycleId"].as_str().unwrap())
        .fetch_all(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(kinds.len(), 6);
    for k in ["scope", "kickoff", "review"] {
        assert!(kinds.contains(&k.to_string()), "{kinds:?}");
    }
    assert!(s.w.actions().await.contains(&"sprint.created".to_string()));

    let unnamed = s
        .new_sprint(&s.member, json!({"planId": s.plan, "start": "2027-01-04"}))
        .await;
    assert!(unnamed["title"].as_str().unwrap().ends_with(": 270104-sprint"));
    let r = s.call(&s.guest, Method::POST, "/sprints", json!({"planId": s.plan})).await;
    assert_eq!(r.status, 403);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_3_no_sprint_without_a_cycle_doc(pool: PgPool) {
    let s = setup(pool, false).await;
    let r = s
        .call(&s.member, Method::POST, "/sprints", json!({"name": "261214-orphan"}))
        .await;
    expect(&r, 422, "sprint.no_plan");
    let r = s.call(&s.member, Method::POST, "/sprints", json!({"planId": s.tactic})).await;
    assert_eq!(r.status, 422, "{}", r.body);
    assert_eq!(s.sprints_count().await, 0);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_4_a_cycle_edit_changes_its_sprint(pool: PgPool) {
    let s = setup(pool, false).await;
    let sp = s
        .new_sprint(&s.member, json!({"planId": s.plan, "name": "261214-dates"}))
        .await;
    let cycle = sp["cycleId"].as_str().unwrap();
    let r = s
        .call(
            &s.member,
            Method::PATCH,
            &format!("/docs/{cycle}"),
            json!({"cycle": {"start": "2026-12-14", "end": "2026-12-27", "goal": "New goal"}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let after = s.header(&s.guest, &id(&sp)).await;
    assert_eq!(after["start"], "2026-12-14");
    assert_eq!(after["end"], "2026-12-27");
    assert_eq!(after["goal"], "New goal");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_6_the_scope_sub_doc_lists_the_sprints_stories(pool: PgPool) {
    let s = setup(pool, false).await;
    let sp = s
        .new_sprint(&s.member, json!({"planId": s.plan, "name": "261214-scope"}))
        .await;
    let scope = s.subdoc(sp["cycleId"].as_str().unwrap(), "scope").await;
    assert!(s.markdown(&scope).await.contains(":::tasks {\"sprint\":\"cycle\"}"));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_9_a_cycle_with_an_active_sprint_is_not_archived_or_deleted(pool: PgPool) {
    let s = setup(pool, true).await;
    let sp = s
        .new_sprint(&s.member, json!({"planId": s.plan, "name": "261214-busy"}))
        .await;
    let cycle = sp["cycleId"].as_str().unwrap().to_string();
    s.start_now(&id(&sp)).await;
    expect(&s.archive(&cycle).await, 409, "cycle.sprint_active");
    let deleted = s
        .call(&s.member, Method::DELETE, &format!("/docs/{cycle}"), Value::Null)
        .await;
    expect(&deleted, 409, "cycle.sprint_active");
    expect(&s.archive(&s.plan).await, 409, "cycle.sprint_active");
    let state: String = sqlx::query_scalar("select state from docs where id = $1::uuid")
        .bind(&cycle)
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(state, "active");
    assert_eq!(s.close(&s.admin, &id(&sp), json!([])).await.status, 200);
    assert_eq!(s.archive(&cycle).await.status, 200);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_10_start_on_a_draft_cycle_names_the_gate_1_owner_and_an_edit_after_start_leaves_it_running(pool: PgPool) {
    let s = setup(pool, true).await;
    let sp = s
        .new_sprint(&s.member, json!({"planId": s.plan, "name": "261214-gate"}))
        .await;
    let refused = s.start(&s.admin, &id(&sp)).await;
    expect(&refused, 422, "sprint.not_ratified");
    let detail = refused.body["detail"].as_str().unwrap();
    assert!(detail.contains("@own") && detail.contains("Gate 1 owner"), "{detail}");

    s.start_now(&id(&sp)).await;
    assert_eq!(s.header(&s.member, &id(&sp)).await["changedSinceRatified"], false);
    // AC-2.6.11: an edit returns the cycle to Draft; the sprint goes on, and its header says so
    let cycle = sp["cycleId"].as_str().unwrap();
    let r = s
        .call(
            &s.member,
            Method::PATCH,
            &format!("/docs/{cycle}"),
            json!({"cycle": {"start": "2026-12-14", "end": "2026-12-28", "goal": "Changed"}}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let after = s.header(&s.member, &id(&sp)).await;
    assert_eq!(after["state"], "active");
    assert_eq!(after["ratified"], false);
    assert_eq!(after["changedSinceRatified"], true);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_6_12_close_writes_the_summary_into_review(pool: PgPool) {
    let s = setup(pool, true).await;
    let today = s.today(chrono_tz::UTC);
    let sp = s
        .new_sprint(
            &s.member,
            json!({"planId": s.plan, "name": "261214-close", "start": today, "end": today + Duration::days(13)}),
        )
        .await;
    let next = s
        .new_sprint(
            &s.member,
            json!({"planId": s.plan, "name": "261228-next", "start": today + Duration::days(14),
                   "end": today + Duration::days(27)}),
        )
        .await;
    let cycle = sp["cycleId"].as_str().unwrap().to_string();
    s.start_now(&id(&sp)).await;
    let done = s.story("Finished", &id(&sp)).await;
    s.story("Left over", &id(&sp)).await;
    let back = s.story("Back to backlog", &id(&sp)).await;
    sqlx::query("update stories set status = 'done', done_at = now() where id = $1::uuid")
        .bind(id(&done))
        .execute(&s.w.state.pool)
        .await
        .unwrap();
    let closed = s.close(&s.admin, &id(&sp), json!([{"story": reference(&back)}])).await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    let review = s.markdown(&s.subdoc(&cycle, "review").await).await;
    assert!(review.contains("## Sprint summary"), "{review}");
    assert!(
        review.contains(&format!("**Done:** 1 of 3 stories ({})", reference(&done))),
        "{review}"
    );
    assert!(
        review.contains(&format!(
            "**Carried over:** 2 (1 to {}, 1 to the backlog)",
            next["title"].as_str().unwrap()
        )),
        "{review}"
    );
    assert!(review.contains("**Velocity:** 1 done; the plan's average is 1.0"), "{review}");
    assert!(s.w.actions().await.contains(&"doc.content_written".to_string()));
}

// ---- ReportIT (AC-3.5), in Ho Chi Minh City

async fn reports(pool: PgPool) -> S {
    let s = setup(pool, true).await;
    s.zone("Asia/Ho_Chi_Minh").await;
    s
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_1_ten_stories_one_done_per_day_fall_from_ten_to_zero(pool: PgPool) {
    let mut s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, _) = s.cycle(d1, d1 + Duration::days(9), None).await;
    s.at(d1, 8, 0).await;
    let mut refs = Vec::new();
    for i in 0..10 {
        refs.push(s.ready_for_done(&sp, i).await);
    }
    s.start_now(&sp).await;
    for (i, r) in refs.iter().enumerate() {
        s.at(d1 + Duration::days(i as i64), 12, 0).await;
        s.move_to(r, "done").await;
    }
    let b = s.burndown(&sp).await;
    assert_eq!(b["scope"], 10);
    assert_eq!(opens(&b), [9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
    assert_eq!(b["points"][0]["day"], json!(d1));
    assert!(b["points"].as_array().unwrap().iter().all(|p| p["added"] == 0));
    assert_eq!(b["zone"], "Asia/Ho_Chi_Minh");
    assert_eq!(b["frozen"], false);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_2_two_added_on_day_three_raise_the_line_and_are_marked(pool: PgPool) {
    let mut s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, _) = s.cycle(d1, d1 + Duration::days(9), None).await;
    s.at(d1, 8, 0).await;
    let mut refs = Vec::new();
    for i in 0..10 {
        refs.push(s.ready_for_done(&sp, i).await);
    }
    s.start_now(&sp).await;
    let mut extra = Vec::new();
    for (i, r) in refs.iter().enumerate() {
        s.at(d1 + Duration::days(i as i64), 12, 0).await;
        s.move_to(r, "done").await;
        if i == 2 {
            extra.push(s.ready_for_done(&sp, 10).await);
            extra.push(s.ready_for_done(&sp, 11).await);
        }
        if i == 8 {
            s.move_to(&extra[0], "done").await;
        }
        if i == 9 {
            s.move_to(&extra[1], "done").await;
        }
    }
    let b = s.burndown(&sp).await;
    assert_eq!(opens(&b), [9, 8, 9, 8, 7, 6, 5, 4, 2, 0]);
    assert_eq!(b["points"][2]["added"], 2);
    let added: i64 = b["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["added"].as_i64().unwrap())
        .sum();
    assert_eq!(added, 2);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_3_velocity_shows_the_last_six_closed_sprints_in_date_order_and_the_average(pool: PgPool) {
    let s = reports(pool).await;
    let first = s.today(HCM) - Duration::days(200);
    // the oldest falls outside the last six
    for (i, done) in [3, 7, 9, 8, 10, 6, 9].iter().enumerate() {
        let start = first + Duration::days(i as i64 * 14);
        let (sp, _) = s.cycle(start, start + Duration::days(13), None).await;
        sqlx::query(
            "update sprints set state = 'closed', started_at = now(), closed_at = now(), burndown_final = $1
             where id = $2::uuid",
        )
        .bind(json!({"done": done}))
        .bind(&sp)
        .execute(&s.w.state.pool)
        .await
        .unwrap();
    }
    let today = s.today(HCM);
    s.cycle(today, today + Duration::days(13), None).await; // planned: not counted
    let v = s.get(&s.member, &format!("/plans/{}/velocity", s.plan)).await;
    assert_schema("Velocity", &v);
    let bars: Vec<i64> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["done"].as_i64().unwrap())
        .collect();
    assert_eq!(bars, [7, 9, 8, 10, 6, 9]);
    assert_eq!(v["average"], 8.2);
    let missing =
        s.w.get(&s.member.browser, &format!("{BASE}/plans/{}/velocity", Uuid::new_v4()))
            .await;
    assert_eq!(missing.status, 404);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_4_the_reports_table_lists_kickoff_dailies_and_review(pool: PgPool) {
    let s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, cycle) = s.cycle(d1, d1 + Duration::days(9), None).await;
    for _ in 0..2 {
        let r = s
            .call(&s.member, Method::POST, &format!("/docs/{cycle}/dailies"), Value::Null)
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
    }
    let list = s.get(&s.member, &format!("/sprints/{sp}/reports")).await;
    assert_schema("SprintReportList", &list);
    let items = list["items"].as_array().unwrap();
    let kinds: Vec<String> = items
        .iter()
        .map(|i| format!("{}:{}", i["kind"].as_str().unwrap(), i["title"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        ["kickoff:Kickoff", "daily:Daily 01", "daily:Daily 02", "review:Review"]
    );
    assert_eq!(items[1]["author"]["id"], s.member.id.to_string());
    assert!(!items[1]["slug"].as_str().unwrap().is_empty());
    assert!(!items[1]["createdAt"].as_str().unwrap().is_empty());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_5_and_3_5_7_a_closed_sprint_keeps_its_burndown_and_its_summary(pool: PgPool) {
    let mut s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, _) = s.cycle(d1, d1 + Duration::days(4), None).await;
    let (next, _) = s.cycle(d1 + Duration::days(5), d1 + Duration::days(9), None).await;
    s.at(d1, 8, 0).await;
    let a = s.ready_for_done(&sp, 0).await; // Ready at 08:00 on day 1
    let b = s.ready_for_done(&sp, 1).await;
    let c = s.ready_for_done(&sp, 2).await;
    let d = s.ready_for_done(&sp, 3).await;
    s.start_now(&sp).await;
    s.at(d1 + Duration::days(2), 8, 0).await;
    s.move_to(&a, "done").await; // two days from Ready
    s.at(d1 + Duration::days(4), 8, 0).await;
    s.move_to(&b, "done").await; // four days
    let closed = s.close(&s.owner, &sp, json!([{"story": d, "sprintId": null}])).await;
    assert_eq!(closed.status, 200, "{}", closed.body);
    let frozen = s.burndown(&sp).await;
    assert_eq!(frozen["frozen"], true);
    assert_eq!(opens(&frozen), [4, 4, 3, 3, 2]);
    let sum = &frozen["summary"];
    assert_eq!(sum["done"], 2);
    assert_eq!(sum["carried"], 1);
    assert_eq!(sum["returned"], 1);
    assert_eq!(sum["readyToDoneDays"], 3.0);

    // a story from it is reopened in the next sprint: the closed burndown does not move (AC-3.5.5)
    assert_eq!(s.get(&s.member, &format!("/stories/{c}")).await["sprintId"], next.as_str());
    let back = s
        .call(
            &s.owner,
            Method::POST,
            &format!("/stories/{c}/move"),
            json!({"toStatus": "refining", "comment": "Again"}),
        )
        .await;
    assert_eq!(back.status, 200, "{}", back.body);
    s.at(d1 + Duration::days(6), 8, 0).await;
    assert_eq!(s.burndown(&sp).await["points"], frozen["points"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_story_with_no_recorded_arrival_counts_from_the_start_and_stepping_out_and_back_is_not_added(pool: PgPool) {
    let mut s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, _) = s.cycle(d1, d1 + Duration::days(2), None).await;
    let (other, _) = s.cycle(d1 + Duration::days(10), d1 + Duration::days(12), None).await;
    s.at(d1, 8, 0).await;
    let a = s.ready_for_done(&sp, 0).await;
    // made before history was kept: in the sprint, with no activity at all
    sqlx::query(
        "insert into stories (id, project_id, number, title, status, sprint_id, sort_key, priority, created_at, updated_at)
         select gen_random_uuid(), project_id, 900, 'Legacy', 'ready', id, 'zz', 'medium', now() - interval '30 days', now()
         from sprints where id = $1::uuid",
    )
    .bind(&sp)
    .execute(&s.w.state.pool)
    .await
    .unwrap();
    s.start_now(&sp).await;
    s.at(d1 + Duration::days(1), 9, 0).await;
    for to in [&other, &sp] {
        let r = s
            .call(
                &s.member,
                Method::POST,
                &format!("/stories/{a}/plan"),
                json!({"sprintId": to}),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let b = s.burndown(&sp).await;
    assert_eq!(b["scope"], 2);
    assert_eq!(opens(&b), [2, 2]);
    assert!(b["points"].as_array().unwrap().iter().all(|p| p["added"] == 0));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_3_5_8_days_are_counted_in_the_projects_zone_and_follow_it_when_it_changes(pool: PgPool) {
    let mut s = reports(pool).await;
    let d1 = s.today(HCM) + Duration::days(2);
    let (sp, _) = s.cycle(d1, d1 + Duration::days(3), None).await;
    s.at(d1, 8, 0).await;
    let a = s.ready_for_done(&sp, 0).await;
    let b = s.ready_for_done(&sp, 1).await;
    s.ready_for_done(&sp, 2).await;
    s.start_now(&sp).await;
    s.at(d1 + Duration::days(1), 23, 30).await; // 16:30 UTC
    s.move_to(&a, "done").await;
    s.at(d1 + Duration::days(2), 0, 30).await; // 17:30 UTC, the same UTC day
    s.move_to(&b, "done").await;
    s.at(d1 + Duration::days(3), 12, 0).await;
    assert_eq!(opens(&s.burndown(&sp).await), [3, 2, 1, 1]);
    s.zone("UTC").await;
    let utc = s.burndown(&sp).await;
    assert_eq!(utc["zone"], "UTC");
    assert_eq!(opens(&utc), [3, 1, 1, 1]);
}
