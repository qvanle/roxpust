//! CSV import and backlog export. An upload is kept
//! as a file of owner `import`, so these need Postgres and the stack's MinIO; without MinIO they say so and pass, unless
//! ROX_IT_STACK=required.
mod common;
use axum::http::Method;
use common::{Caller, Reply, World};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::io::Write;
use uuid::Uuid;

const BASE: &str = "/api/v1/projects/alpha";

fn ready() -> bool {
    let minio =
        std::net::TcpStream::connect_timeout(&"127.0.0.1:9000".parse().unwrap(), std::time::Duration::from_secs(1)).is_ok();
    if !minio {
        assert!(
            std::env::var("ROX_IT_STACK").as_deref() != Ok("required"),
            "import tests need MinIO on localhost:9000"
        );
        eprintln!("skipped: MinIO missing");
    }
    minio
}

struct E {
    w: World,
    owner: Caller,
    member: Caller,
    guest: Caller,
}

async fn setup(pool: PgPool) -> E {
    let bucket = format!("it-{}", &Uuid::new_v4().simple().to_string()[..16]);
    let w = World::new(
        pool,
        &[
            ("ROX_STORAGE_ENDPOINT", "http://localhost:9000"),
            ("ROX_STORAGE_BUCKET", &bucket),
            ("ROX_STORAGE_KEY", "roxpust"),
            ("ROX_STORAGE_SECRET", "roxpust-local-minio"),
            ("ROX_STORAGE_REGION", "us-east-1"),
        ],
    );
    let mut callers = Vec::new();
    for handle in ["own", "mem", "gst"] {
        let id = w.user(handle, false).await;
        callers.push(w.browser(id).await);
    }
    let [owner, member, guest] = callers.try_into().ok().unwrap();
    let made = w
        .call(
            &owner,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Alpha", "key": "alpha"}),
        )
        .await;
    assert_eq!(made.status, 201);
    for (handle, role) in [("mem", "member"), ("gst", "guest")] {
        let added = w
            .call(
                &owner,
                Method::POST,
                &format!("{BASE}/members"),
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201);
    }
    E { w, owner, member, guest }
}

const BOUNDARY: &str = "----rox";

/// A multipart body: text fields, and one file.
fn form(fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut b = Vec::new();
    for (k, v) in fields {
        write!(
            b,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
        )
        .unwrap();
    }
    if let Some((name, bytes)) = file {
        write!(
            b,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .unwrap();
        b.extend_from_slice(bytes);
        b.extend_from_slice(b"\r\n");
    }
    write!(b, "--{BOUNDARY}--\r\n").unwrap();
    b
}

impl E {
    async fn upload(&self, who: &Caller, csv: &str) -> Reply {
        self.w
            .send_bytes(
                who,
                Method::POST,
                &format!("{BASE}/imports"),
                &format!("multipart/form-data; boundary={BOUNDARY}"),
                form(&[("kind", "csv")], Some(("stories.csv", csv.as_bytes()))),
            )
            .await
    }

    async fn commit(&self, who: &Caller, id: &str, body: Value) -> Reply {
        self.w
            .call(who, Method::POST, &format!("{BASE}/imports/{id}/commit"), body)
            .await
    }

    async fn stories(&self) -> Vec<Value> {
        let r = self.w.get(&self.member, &format!("{BASE}/stories?limit=200")).await;
        assert_eq!(r.status, 200);
        r.body["items"].as_array().unwrap().clone()
    }
}

const OK: &str = "Task,Notes,Bucket,Assigned to,Prio,Tags,Deadline,Project,Vikunja ID
Rotate the logs,Keep 7 days,Todo,mem,high,infra,2026-12-20,,VK-101
Patch the kernel,,In Review,@own,4,\"infra, ops\",,,VK-102
Check the backups,,Done,mem,,ops,2026-12-01,,VK-103
";

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn a_member_may_not_import_and_an_owner_may(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    assert_eq!(e.upload(&e.member, OK).await.status, 403);
    assert_eq!(e.upload(&e.guest, OK).await.status, 403);
    let r = e.upload(&e.owner, OK).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["csv"]["total"], 3);
    assert_eq!(r.body["csv"]["failing"], 0);
    assert_eq!(r.body["csv"]["mapping"]["title"], "Task");
    assert_eq!(r.body["csv"]["mapping"]["vikunja_id"], "Vikunja ID");
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn the_commit_keeps_statuses_makes_labels_and_notes_the_vikunja_id(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let id = e.upload(&e.owner, OK).await.body["id"].as_str().unwrap().to_string();
    let r = e.commit(&e.owner, &id, json!({})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "committed");
    assert_eq!(r.body["created"].as_array().unwrap().len(), 3);
    let stories = e.stories().await;
    let by = |t: &str| stories.iter().find(|s| s["title"] == t).unwrap().clone();
    let logs = by("Rotate the logs");
    assert_eq!(logs["status"], "idea");
    assert_eq!(logs["priority"], "high");
    assert_eq!(logs["dueDate"], "2026-12-20");
    assert_eq!(logs["assignee"]["handle"], "mem");
    let kernel = by("Patch the kernel");
    assert_eq!(kernel["status"], "review");
    assert_eq!(kernel["priority"], "urgent");
    assert_eq!(kernel["assignee"]["handle"], "own");
    assert_eq!(by("Check the backups")["status"], "done");
    let labels = e.w.get(&e.member, &format!("{BASE}/labels")).await;
    let names: Vec<&str> = labels.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"infra") && names.contains(&"ops"), "{names:?}");
    let history =
        e.w.get(
            &e.member,
            &format!("{BASE}/stories/{}/activity", kernel["ref"].as_str().unwrap_or("")),
        )
        .await;
    assert_eq!(history.status, 200, "{}", history.text);
    assert_eq!(history.body["items"][0]["kind"], "imported");
    // a closed import takes no second commit
    assert_eq!(e.commit(&e.owner, &id, json!({})).await.status, 409);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn one_failing_row_stops_everything_unless_it_is_skipped(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let csv = "title,status,assignee\nOne,idea,mem\nTwo,idea,nobody@example.test\nThree,nonsense,\n";
    let r = e.upload(&e.owner, csv).await;
    assert_eq!(r.body["csv"]["failing"], 2);
    assert_eq!(r.body["csv"]["rows"][1]["error"], "unknown assignee nobody@example.test");
    let id = r.body["id"].as_str().unwrap().to_string();
    let refused = e.commit(&e.owner, &id, json!({})).await;
    assert_eq!(refused.status, 422);
    assert_eq!(refused.body["code"], "import.refused");
    assert!(refused.body["detail"].as_str().unwrap().contains("row 2"), "{}", refused.text);
    assert_eq!(e.stories().await.len(), 0);
    let done = e.commit(&e.owner, &id, json!({"skip": [2, 3]})).await;
    assert_eq!(done.status, 200, "{}", done.text);
    assert_eq!(e.stories().await.len(), 1);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn rows_matching_a_live_title_are_flagged_and_a_mapping_can_be_changed(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let first = e.upload(&e.owner, "name,what\nAlpha,x\n").await.body["id"]
        .as_str()
        .unwrap()
        .to_string();
    e.commit(&e.owner, &first, json!({})).await;
    let again = e.upload(&e.owner, "name,what\nAlpha,x\nBeta,y\n").await;
    assert_eq!(again.body["csv"]["rows"][0]["duplicate"], true);
    assert_eq!(again.body["csv"]["rows"][1]["duplicate"], false);
    let id = again.body["id"].as_str().unwrap();
    let mapped =
        e.w.call(
            &e.owner,
            Method::PUT,
            &format!("{BASE}/imports/{id}/mapping"),
            json!({"mapping": {"title": "what"}}),
        )
        .await;
    assert_eq!(mapped.status, 200, "{}", mapped.text);
    assert_eq!(mapped.body["csv"]["rows"][0]["title"], "x");
    let bad =
        e.w.call(
            &e.owner,
            Method::PUT,
            &format!("{BASE}/imports/{id}/mapping"),
            json!({"mapping": {"title": "missing"}}),
        )
        .await;
    assert_eq!(bad.status, 422);
    assert_eq!(bad.body["code"], "import.mapping");
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn an_export_imports_back_and_defuses_formulas(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let csv = "title,description,status,assignee,priority,labels,due_date,tactic,vikunja_id\n\"=HYPERLINK(1)\",,review,mem,low,\"b, a\",2026-01-02,,VK-9\nPlain,Some text,idea,,medium,,,,\n";
    let id = e.upload(&e.owner, csv).await.body["id"].as_str().unwrap().to_string();
    assert_eq!(e.commit(&e.owner, &id, json!({})).await.status, 200);
    let out = e.w.get(&e.guest, &format!("{BASE}/stories/export.csv")).await;
    assert_eq!(out.status, 200, "{}", out.text);
    assert!(out.headers["content-type"].to_str().unwrap().starts_with("text/csv"));
    let lines: Vec<&str> = out.text.lines().collect();
    assert_eq!(
        lines[0],
        "title,description,status,assignee,priority,labels,due_date,tactic,vikunja_id"
    );
    assert_eq!(lines[1], "'=HYPERLINK(1),,review,mem,low,\"a, b\",2026-01-02,,VK-9");
    assert_eq!(lines[2], "Plain,Some text,idea,,medium,,,,");
    // and it reads back to the same stories
    let back = e.upload(&e.owner, &out.text).await;
    assert_eq!(back.status, 201, "{}", back.text);
    assert_eq!(back.body["csv"]["failing"], 0);
    assert_eq!(back.body["csv"]["rows"][0]["title"], "=HYPERLINK(1)");
    assert_eq!(back.body["csv"]["rows"][0]["duplicate"], true);
    assert_eq!(back.body["csv"]["mapping"].as_object().unwrap().len(), 9);
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs Postgres"]
async fn an_empty_or_headerless_file_is_refused(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e.upload(&e.owner, "a,b\n1,2\n").await;
    assert_eq!(r.status, 422);
    assert_eq!(r.body["code"], "import.mapping");
    let r = e.upload(&e.owner, "").await;
    assert_eq!(r.status, 422);
}
