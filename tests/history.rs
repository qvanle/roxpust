//! Versions, compare, restore, snapshots and their jobs, and the Trash purge.
mod common;
use axum::http::Method;
use chrono::{Duration, Timelike};
use common::{Caller, World, expect};
use roxpust::blocks::{self, Owner};
use roxpust::wiki::jobs;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, OffsetKind, Options, ReadTxn, Text, Transact, Update};

const BASE: &str = "/api/v1/projects/alpha";

struct History {
    w: World,
    owner: Caller,
    admin: Caller,
    member: Caller,
    guest: Caller,
}

async fn history(pool: PgPool) -> History {
    let w = World::new(pool, &[]);
    let mut people = Vec::new();
    for handle in ["olive", "adam", "mina", "gus"] {
        let id = w.user(handle, false).await;
        people.push(w.browser(id).await);
    }
    let [owner, admin, member, guest]: [Caller; 4] = people.try_into().ok().unwrap();
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(w.call(&owner, Method::POST, "/api/v1/projects", body).await.status, 201);
    for (handle, role) in [("adam", "admin"), ("mina", "member"), ("gus", "guest")] {
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&owner, Method::POST, &format!("{BASE}/members"), body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    History {
        w,
        owner,
        admin,
        member,
        guest,
    }
}

/// The JSON body of a reply with this status, matching this schema of the contract.
fn shaped(reply: &common::Reply, status: u16, schema: &str) -> Value {
    assert_eq!(reply.status, status, "{}", reply.body);
    common::assert_schema(schema, &reply.body);
    reply.body.clone()
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_string()
}

fn names(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect()
}

impl History {
    async fn get(&self, who: &Caller, path: &str) -> common::Reply {
        self.w.get(who, &format!("{BASE}/{path}")).await
    }

    async fn post(&self, who: &Caller, path: &str, body: Value) -> common::Reply {
        self.w.call(who, Method::POST, &format!("{BASE}/{path}"), body).await
    }

    async fn delete(&self, who: &Caller, path: &str) -> common::Reply {
        self.w.call(who, Method::DELETE, &format!("{BASE}/{path}"), Value::Null).await
    }

    async fn create(&self, title: &str, markdown: &str, parent: Option<&str>) -> String {
        let mut body = json!({"title": title, "markdown": markdown});
        match parent {
            Some(parent) => body["parentId"] = parent.into(),
            None => body["root"] = "free".into(),
        }
        id(&shaped(&self.post(&self.member, "docs", body).await, 201, "Doc"))
    }

    async fn live(&self, doc: &str) -> String {
        let doc = Uuid::parse_str(doc).unwrap();
        let mut db = self.w.state.pool.acquire().await.unwrap();
        let project = sqlx::query_scalar("select project_id from docs where id = $1")
            .bind(doc)
            .fetch_one(&mut *db)
            .await
            .unwrap();
        let owner = Owner::doc(project, "alpha", doc);
        blocks::markdown_of(&mut db, &owner).await.unwrap()
    }

    /// Someone replaces the words of the doc's first block, stored as the socket would store it.
    async fn retype(&self, doc: &str, words: &str, with: &str) {
        let (block, state): (Uuid, Vec<u8>) =
            sqlx::query_as("select id, ytext from blocks where owner_id = $1 and deleted_at is null order by sort_key limit 1")
                .bind(Uuid::parse_str(doc).unwrap())
                .fetch_one(&self.w.state.pool)
                .await
                .unwrap();
        let held = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let text = held.get_or_insert_text("t");
        held.transact_mut().apply_update(Update::decode_v1(&state).unwrap()).unwrap();
        let before = held.transact().state_vector();
        let at = text.get_string(&held.transact()).find(words).unwrap() as u32;
        {
            let mut txn = held.transact_mut();
            text.remove_range(&mut txn, at, words.len() as u32);
            text.insert(&mut txn, at, with);
        }
        let update = held.transact().encode_state_as_update_v1(&before);
        sqlx::query(
            "insert into block_updates (project_id, block_id, update, at)
             select project_id, id, $2, $3 from blocks where id = $1",
        )
        .bind(block)
        .bind(update)
        .bind(self.w.state.clock.now())
        .execute(&self.w.state.pool)
        .await
        .unwrap();
    }

    async fn count(&self, table: &str, column: &str, doc: &str) -> i64 {
        sqlx::query_scalar(&format!("select count(*) from {table} where {column} = $1"))
            .bind(Uuid::parse_str(doc).unwrap())
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap()
    }

    async fn audited(&self, action: &str) -> i64 {
        sqlx::query_scalar("select count(*) from audit_log where action = $1")
            .bind(action)
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_version_is_saved_listed_compared_and_restored(pool: PgPool) {
    let h = history(pool).await;
    let doc = h.create("Notes", "weekly sync notes\n\nsecond line\n", None).await;
    let versions = format!("docs/{doc}/versions");
    let body = json!({"name": "Before review", "note": "as agreed"});
    let saved = shaped(&h.post(&h.member, &versions, body).await, 201, "DocVersion");
    assert_eq!(saved["kind"], "named");
    assert_eq!(saved["note"], "as agreed");
    assert_eq!(saved["title"], "Notes");
    assert_eq!(saved["createdBy"]["handle"], "mina");
    let first = id(&saved);
    let read = shaped(
        &h.get(&h.guest, &format!("{versions}/{first}")).await,
        200,
        "DocVersionContent",
    );
    assert!(read["markdown"].as_str().unwrap().contains("weekly sync notes"));

    h.retype(&doc, "sync", "stand-up").await;
    h.w.state.clock.advance(Duration::minutes(1));
    assert_eq!(h.post(&h.member, &versions, json!({"name": "After"})).await.status, 201);
    let list = shaped(&h.get(&h.guest, &versions).await, 200, "DocVersionList");
    assert_eq!(names(&list), ["After", "Before review"]);

    let diff = format!("docs/{doc}/diff");
    let compared = h.get(&h.guest, &format!("{diff}?from={first}&to=live")).await;
    let parts = shaped(&compared, 200, "DocDiff")["parts"].clone();
    assert!(
        parts.as_array().unwrap().contains(&json!({"op": "del", "text": "sync"})),
        "{parts}"
    );
    assert!(
        parts.as_array().unwrap().contains(&json!({"op": "ins", "text": "stand-up"})),
        "{parts}"
    );
    expect(
        &h.get(&h.guest, &format!("{diff}?from=nope&to=live")).await,
        422,
        "validation.version",
    );
    expect(
        &h.get(&h.guest, &format!("{diff}?from=live")).await,
        422,
        "validation.required",
    );

    let restore = format!("{versions}/{first}/restore");
    assert_eq!(h.post(&h.guest, &restore, Value::Null).await.status, 403);
    h.w.state.clock.advance(Duration::minutes(1));
    shaped(&h.post(&h.member, &restore, Value::Null).await, 200, "Doc");
    let now = h.live(&doc).await;
    assert!(now.contains("weekly sync notes") && !now.contains("stand-up"), "{now}");
    assert!(now.contains("second line"), "{now}");
    let list = h.get(&h.member, &versions).await.body;
    assert_eq!(list["items"][0]["name"], "Before restore");
    assert_eq!(list["items"][0]["kind"], "before_restore");
    let kept = h.get(&h.member, &format!("{versions}/{}", id(&list["items"][0]))).await.body;
    assert!(kept["markdown"].as_str().unwrap().contains("stand-up"));
    assert_eq!(h.audited("doc.version_saved").await, 2);
    assert_eq!(h.audited("doc.version_restored").await, 1);

    expect(
        &h.post(&h.member, &versions, json!({"name": "  "})).await,
        422,
        "validation.required",
    );
    let long = json!({"name": "x".repeat(201)});
    assert!(h.post(&h.member, &versions, long).await.status >= 400);
    let missing = format!("{versions}/{}", Uuid::new_v4());
    assert_eq!(h.get(&h.member, &missing).await.status, 404);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ratifying_keeps_a_version(pool: PgPool) {
    let h = history(pool).await;
    let owner: Uuid = sqlx::query_scalar("select id from users where handle = 'olive'")
        .fetch_one(&h.w.state.pool)
        .await
        .unwrap();
    let set =
        h.w.call(
            &h.owner,
            Method::PUT,
            &format!("{BASE}/gates/0"),
            json!({"ownerUserId": owner}),
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.body);
    let body = json!({"root": "chain", "title": "Reliability", "markdown": "agreed words\n"});
    let doc = id(&h.post(&h.member, "docs", body).await.body);
    assert_eq!(h.post(&h.owner, &format!("docs/{doc}/ratify"), Value::Null).await.status, 200);
    let list = h.get(&h.member, &format!("docs/{doc}/versions")).await.body;
    assert_eq!(names(&list), ["Ratified"]);
    assert_eq!(list["items"][0]["kind"], "ratified");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn daily_snapshots_are_hidden_kept_30_days_and_restored_by_admins(pool: PgPool) {
    let h = history(pool).await;
    let doc = h.create("Notes", "the plan for today\n", None).await;
    assert_eq!(jobs::snapshot_now(h.w.state.clone()).await.unwrap(), 1);
    assert_eq!(jobs::snapshot_now(h.w.state.clone()).await.unwrap(), 0, "one a day");
    let snapshots = format!("docs/{doc}/snapshots");
    let list = shaped(&h.get(&h.admin, &snapshots).await, 200, "DocSnapshotList");
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    // not among the versions, and not for members or guests
    assert_eq!(
        h.get(&h.member, &format!("docs/{doc}/versions")).await.body["items"],
        json!([])
    );
    assert_eq!(h.get(&h.member, &snapshots).await.status, 403);
    assert_eq!(h.get(&h.guest, &snapshots).await.status, 403);

    // a bad paste wipes it; an admin reads the snapshot and restores it
    h.retype(&doc, "the plan for today", "oops").await;
    assert!(!h.live(&doc).await.contains("the plan"));
    let one = format!("{snapshots}/{}", id(&list["items"][0]));
    let read = shaped(&h.get(&h.admin, &one).await, 200, "DocSnapshotContent");
    assert!(read["markdown"].as_str().unwrap().contains("the plan for today"));
    assert_eq!(h.post(&h.member, &format!("{one}/restore"), Value::Null).await.status, 403);
    shaped(&h.post(&h.admin, &format!("{one}/restore"), Value::Null).await, 200, "Doc");
    let now = h.live(&doc).await;
    assert!(now.contains("the plan for today") && !now.contains("oops"), "{now}");
    let versions = h.get(&h.member, &format!("docs/{doc}/versions")).await.body;
    assert_eq!(names(&versions), ["Before restore"]);
    assert_eq!(h.audited("doc.snapshot_restored").await, 1);

    assert_eq!(jobs::snapshot_expiry(h.w.state.clone()).await.unwrap(), 0);
    h.w.state.clock.advance(Duration::days(31));
    assert_eq!(jobs::snapshot_expiry(h.w.state.clone()).await.unwrap(), 1);
    assert_eq!(h.count("doc_snapshots", "doc_id", &doc).await, 0);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_scheduled_snapshot_waits_for_midnight_in_the_project(pool: PgPool) {
    let h = history(pool).await;
    let doc = h.create("Notes", "words\n", None).await;
    // the project is in Ho Chi Minh City, 7 hours ahead of UTC (new projects default to UTC): go to half past noon there
    sqlx::query("update projects set time_zone = 'Asia/Ho_Chi_Minh'")
        .execute(&h.w.state.pool)
        .await
        .unwrap();
    let local = h.w.state.clock.now() + Duration::hours(7);
    let into_day = i64::from(local.time().num_seconds_from_midnight());
    h.w.state
        .clock
        .advance(Duration::seconds(86_400 - into_day + 12 * 3600 + 1800));
    assert_eq!(jobs::daily_snapshot(h.w.state.clone()).await.unwrap(), 0, "not midnight");
    // half past midnight: the day that ended is kept
    h.w.state.clock.advance(Duration::hours(12));
    h.retype(&doc, "words", "later words").await;
    sqlx::query("update block_updates set at = at - interval '2 hours'")
        .execute(&h.w.state.pool)
        .await
        .unwrap();
    assert_eq!(jobs::daily_snapshot(h.w.state.clone()).await.unwrap(), 1);
    let ended = (h.w.state.clock.now() + Duration::hours(7)).date_naive() - Duration::days(1);
    // the first sign-in has expired by now
    let adam = sqlx::query_scalar("select id from users where handle = 'adam'")
        .fetch_one(&h.w.state.pool)
        .await
        .unwrap();
    let admin = h.w.browser(adam).await;
    let listed = h.get(&admin, &format!("docs/{doc}/snapshots")).await.body;
    assert_eq!(listed["items"][0]["day"], ended.to_string());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn trash_is_erased_after_seven_days_with_versions_and_snapshots(pool: PgPool) {
    let h = history(pool).await;
    let notes = h.create("Notes", "top\n", None).await;
    let meeting = h.create("Meeting", "minutes\n", Some(&notes)).await;
    let named = json!({"name": "v1"});
    assert_eq!(h.post(&h.member, &format!("docs/{notes}/versions"), named).await.status, 201);
    assert_eq!(jobs::snapshot_now(h.w.state.clone()).await.unwrap(), 2);
    assert_eq!(h.delete(&h.member, &format!("docs/{notes}")).await.status, 204);

    h.w.state.clock.advance(Duration::days(6));
    assert_eq!(jobs::trash_purge(h.w.state.clone()).await.unwrap(), 0);
    assert_eq!(h.count("docs", "id", &notes).await, 1);
    h.w.state.clock.advance(Duration::days(1) + Duration::minutes(1));
    assert_eq!(jobs::trash_purge(h.w.state.clone()).await.unwrap(), 2);
    for doc in [&notes, &meeting] {
        assert_eq!(h.count("docs", "id", doc).await, 0);
        assert_eq!(h.count("doc_versions", "doc_id", doc).await, 0);
        assert_eq!(h.count("doc_snapshots", "doc_id", doc).await, 0);
        assert_eq!(h.count("blocks", "owner_id", doc).await, 0);
    }
    assert_eq!(h.audited("doc.purged").await, 1);
}
