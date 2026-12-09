//! Events across instances, live streams, notices and jobs, on a real database.
mod common;
use axum::body::{Body, BodyDataStream};
use axum::http::{Method, Request};
use chrono::Duration;
use common::{Caller, World, assert_schema, expect};
use futures_util::StreamExt;
use roxpust::platform::{events, hub, jobs};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct Live {
    status: u16,
    body: BodyDataStream,
    text: String,
}

impl Live {
    async fn open(w: &World, who: &Caller, path: &str, after: Option<i64>) -> Live {
        let mut request = Request::get(format!("/pma/api{path}")).header("accept", "text/event-stream");
        if let Some(cookie) = &who.cookie {
            request = request.header("cookie", cookie);
        }
        if let Some(after) = after {
            request = request.header("last-event-id", after.to_string());
        }
        let response = w.app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        Live {
            status: response.status().as_u16(),
            body: response.into_body().into_data_stream(),
            text: String::new(),
        }
    }

    /// Reads until `wanted` has arrived, and gives all that was read.
    async fn until(&mut self, wanted: &str) -> &str {
        while !self.text.contains(wanted) {
            let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), self.body.next())
                .await
                .unwrap_or_else(|_| panic!("no {wanted:?} in {:?}", self.text))
                .unwrap_or_else(|| panic!("ended before {wanted:?}: {:?}", self.text))
                .unwrap();
            self.text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
        &self.text
    }

    async fn ends(&mut self) {
        let end = async { while self.body.next().await.is_some() {} };
        tokio::time::timeout(std::time::Duration::from_secs(5), end)
            .await
            .expect("the stream ends");
    }
}

/// Starts the listener of `w`'s instance and waits until it listens.
async fn listen(w: &World) {
    let mut listening = w.state.hub.listening();
    tokio::spawn(hub::listen(w.state.clone()));
    listening.wait_for(|n| *n > 0).await.unwrap();
}

async fn publish(w: &World, project: Option<Uuid>, topic: &str, kind: &str, payload: Value) -> i64 {
    let mut tx = w.state.pool.begin().await.unwrap();
    let id = events::publish(&mut tx, project, topic, kind, payload).await.unwrap();
    tx.commit().await.unwrap();
    id
}

async fn project(w: &World, owner: &Caller, key: &str) -> Uuid {
    let body = json!({"name": format!("Project {key}"), "key": key});
    let reply = w.call(owner, Method::POST, "/api/v1/projects", body).await;
    assert_eq!(reply.status, 201, "{}", reply.body);
    sqlx::query_scalar("select project_id from project_keys where key = $1::citext")
        .bind(key)
        .fetch_one(&w.state.pool)
        .await
        .unwrap()
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&w.state.pool).await.unwrap()
}

async fn run(w: &World, name: &str) -> u64 {
    let job = w.state.jobs.iter().find(|j| j.name == name).copied().unwrap();
    jobs::run_locked(&w.state, &job)
        .await
        .unwrap()
        .expect("nobody holds the lock")
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn another_instance_receives_what_is_committed(pool: PgPool) {
    let one = World::new(pool.clone(), &[]);
    let two = World::new(pool, &[]);
    let olivia = one.user("olivia", false).await;
    let browser = one.browser(olivia).await;
    let alpha = project(&one, &browser, "alpha").await;
    listen(&two).await;

    let mut stream = Live::open(&two, &browser, "/v1/projects/alpha/events", None).await;
    assert_eq!(stream.status, 200);
    stream.until("retry: 3000").await;
    assert!(stream.text.starts_with(": open"), "{}", stream.text);

    // a rollback sends nothing
    let mut tx = one.state.pool.begin().await.unwrap();
    events::publish(&mut tx, Some(alpha), "project", "rolled.back", json!({}))
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let id = publish(&one, Some(alpha), "project", "project.updated", json!({"n": 1})).await;
    let read = stream.until("project.updated").await;
    assert!(read.contains(&format!("id: {id}\n")), "{read}");
    assert!(read.contains("event: project\n"), "{read}");
    assert!(!read.contains("rolled.back"));
    let data = read.lines().find_map(|l| l.strip_prefix("data: ")).unwrap();
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!((data["id"].as_i64(), &data["payload"]), (Some(id), &json!({"n": 1})));
    assert!(data["at"].as_str().unwrap().ends_with('Z'));

    // what is for someone else, or for a higher role, is held back
    publish(
        &one,
        Some(alpha),
        "member",
        "for.another",
        json!({"forUsers": [Uuid::new_v4()]}),
    )
    .await;
    publish(&one, None, "project", "no.project", json!({})).await;
    publish(&one, Some(alpha), "member", "after", json!({"minRole": "owner"})).await;
    let read = stream.until("after").await;
    assert!(!read.contains("for.another") && !read.contains("no.project"), "{read}");

    // the server stopping ends the stream
    two.state.hub.close();
    stream.ends().await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_lost_listener_reconnects_and_misses_nothing(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = w.user("olivia", false).await;
    let browser = w.browser(olivia).await;
    let alpha = project(&w, &browser, "alpha").await;
    listen(&w).await;
    let mut stream = Live::open(&w, &browser, "/v1/projects/alpha/events", None).await;
    let mut listening = w.state.hub.listening();
    let dropped = count(
        &w,
        "select count(pg_terminate_backend(pid)) from pg_stat_activity
         where application_name = 'roxpust-events' and datname = current_database()",
    )
    .await;
    assert_eq!(dropped, 1);
    publish(&w, Some(alpha), "project", "while.away", json!({})).await;
    listening.wait_for(|n| *n > 1).await.unwrap();
    stream.until("while.away").await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_reconnect_replays_the_last_day(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = w.user("olivia", false).await;
    let mai = w.user("mai", false).await;
    let owner = w.browser(olivia).await;
    let alpha = project(&w, &owner, "alpha").await;
    let first = publish(&w, Some(alpha), "project", "seen", json!({})).await;
    let old = publish(&w, Some(alpha), "project", "too.old", json!({})).await;
    sqlx::query("update events set at = now() - interval '25 hours' where id = $1")
        .bind(old)
        .execute(&w.state.pool)
        .await
        .unwrap();
    publish(&w, Some(alpha), "project", "missed", json!({})).await;
    publish(&w, None, "notification", "mine", json!({"forUsers": [olivia]})).await;
    publish(&w, None, "notification", "theirs", json!({"forUsers": [mai]})).await;

    let mut replay = Live::open(&w, &owner, "/v1/projects/alpha/events", Some(first)).await;
    let read = replay.until("missed").await;
    assert!(!read.contains("seen") && !read.contains("too.old"), "{read}");

    let mut mine = Live::open(&w, &owner, "/v1/me/events", Some(0)).await;
    let read = mine.until("\"kind\":\"mine\"").await;
    assert!(!read.contains("theirs") && !read.contains("missed"), "{read}");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn who_may_open_a_stream(pool: PgPool) {
    let w = World::new(
        pool,
        &[
            ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
            ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", HASH),
        ],
    );
    let olivia = w.user("olivia", false).await;
    let oscar = w.user("oscar", false).await;
    let owner = w.browser(olivia).await;
    project(&w, &owner, "alpha").await;
    let outsider = w.browser(oscar).await;
    let nobody = Caller {
        cookie: None,
        csrf: None,
        bearer: None,
    };
    let root = w.bootstrap("root").await;
    for (who, path, status) in [
        (&nobody, "/v1/me/events", 401),
        (&nobody, "/v1/projects/alpha/events", 401),
        (&outsider, "/v1/projects/alpha/events", 404),
        (&root, "/v1/me/events", 403),
        (&outsider, "/v1/me/events", 200),
    ] {
        assert_eq!(Live::open(&w, who, path, None).await.status, status, "{path}");
    }
    expect(&w.get(&root, "/api/v1/me/notifications").await, 403, "role.forbidden");
}

const HASH: &str = "$2b$04$abcdefghijklmnopqrstuuJ3nVwA0cbOZ4rQ1nQ2yXhYc2mQwq5aW";

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn notices_are_listed_and_marked_read(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = w.user("olivia", false).await;
    let oscar = w.user("oscar", false).await;
    let owner = w.browser(olivia).await;
    project(&w, &owner, "alpha").await;
    for step in ["archive", "restore", "archive", "restore"] {
        let path = format!("/api/v1/projects/alpha/{step}");
        assert_eq!(w.call(&owner, Method::POST, &path, Value::Null).await.status, 200);
    }
    sqlx::query("update notifications set data = jsonb_set(data, '{data,path}', '\"/settings\"')")
        .execute(&w.state.pool)
        .await
        .unwrap();
    let rename = json!({"key": "beta"});
    assert_eq!(
        w.call(&owner, Method::PATCH, "/api/v1/projects/alpha", rename).await.status,
        200
    );

    let list = w.get(&owner, "/api/v1/me/notifications").await.body;
    assert_schema("NotificationList", &list);
    assert_eq!(
        (list["unread"].as_i64(), list["approvalsWaiting"].as_i64()),
        (Some(2), Some(0))
    );
    let newest = &list["items"][0];
    assert_eq!(
        (newest["projectKey"].as_str(), newest["link"].as_str()),
        (Some("beta"), Some("/beta/settings"))
    );
    assert!(newest["text"].as_str().unwrap().contains("Project alpha"));

    let read = "/api/v1/me/notifications/read";
    // someone else's id changes nothing, and sends nothing
    let other = w.browser(oscar).await;
    let ids = json!({"ids": [newest["id"]]});
    assert_eq!(w.call(&other, Method::POST, read, ids.clone()).await.status, 204);
    assert_eq!(
        count(&w, "select count(*) from events where kind = 'notification.read'").await,
        0
    );
    assert_eq!(w.call(&owner, Method::POST, read, ids).await.status, 204);
    let unread = w.get(&owner, "/api/v1/me/notifications?unread=true").await.body;
    assert_eq!(
        (unread["items"].as_array().unwrap().len(), unread["unread"].as_i64()),
        (1, Some(1))
    );
    assert_eq!(w.call(&owner, Method::POST, read, json!({"all": true})).await.status, 204);
    assert_eq!(w.get(&owner, "/api/v1/me/notifications").await.body["unread"], 0);
    assert_eq!(
        count(&w, "select count(*) from events where kind = 'notification.read'").await,
        2
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn one_instance_runs_a_job(pool: PgPool) {
    let one = World::new(pool.clone(), &[]);
    let two = World::new(pool, &[]);
    let job = one.state.jobs[0];
    sqlx::query("insert into job_locks values ($1, now() + interval '1 minute', now(), 'another')")
        .bind(job.name)
        .execute(&one.state.pool)
        .await
        .unwrap();
    assert_eq!(jobs::run_locked(&two.state, &job).await.unwrap(), None);
    // an owner that died holds it only until it runs out
    sqlx::query("update job_locks set lock_until = now() - interval '1 second'")
        .execute(&one.state.pool)
        .await
        .unwrap();
    assert_eq!(jobs::run_locked(&two.state, &job).await.unwrap(), Some(0));
    // and a finished run lets go
    assert_eq!(jobs::run_locked(&one.state, &job).await.unwrap(), Some(0));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_deleted_project_is_warned_about_then_purged(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = w.user("olivia", false).await;
    let owner = w.browser(olivia).await;
    let alpha = project(&w, &owner, "alpha").await;
    for (step, body) in [("archive", Value::Null), ("delete", json!({"confirmKey": "alpha"}))] {
        let path = format!("/api/v1/projects/alpha/{step}");
        assert_eq!(w.call(&owner, Method::POST, &path, body).await.status, 200);
    }
    assert_eq!((run(&w, "purge-warning").await, run(&w, "project-purge").await), (0, 0));
    w.state.clock.advance(Duration::days(6) + Duration::hours(1));
    assert_eq!((run(&w, "purge-warning").await, run(&w, "purge-warning").await), (1, 0));
    assert_eq!(
        count(
            &w,
            "select count(*) from notifications where data->'data'->>'event' = 'purge_tomorrow'"
        )
        .await,
        1
    );
    assert_eq!(run(&w, "project-purge").await, 0);
    w.state.clock.advance(Duration::days(1));
    assert_eq!(run(&w, "project-purge").await, 1);
    assert_eq!(count(&w, "select count(*) from projects").await, 0);
    let purged: (Uuid, String, String) =
        sqlx::query_as("select project_id, actor_type, target_id from audit_log where action = 'project.purged'")
            .fetch_one(&w.state.pool)
            .await
            .unwrap();
    assert_eq!(purged, (alpha, "system".to_string(), "alpha".to_string()));

    // the key stays reserved for 90 days, then goes
    assert_eq!(run(&w, "key-release").await, 0);
    w.state.clock.advance(Duration::days(91));
    assert_eq!(run(&w, "key-release").await, 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_other_jobs_remove_or_warn_what_is_due(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = w.user("olivia", false).await;
    let owner = w.browser(olivia).await;
    project(&w, &owner, "alpha").await;
    let invite = json!({"email": "new@example.test", "role": "member"});
    assert_eq!(
        w.call(&owner, Method::POST, "/api/v1/projects/alpha/members", invite)
            .await
            .status,
        201
    );
    w.token(
        &owner,
        json!({"name": "short", "access": "read", "allProjects": true, "projects": [], "expiresInDays": 30}),
    )
    .await;
    publish(&w, None, "test", "x", json!({})).await;

    assert_eq!(run(&w, "token-warnings").await, 0);
    assert_eq!(run(&w, "event-retention").await, 0);
    assert_eq!(run(&w, "session-sweep").await, 0);
    w.state.clock.advance(Duration::days(24));
    assert_eq!((run(&w, "token-warnings").await, run(&w, "token-warnings").await), (1, 0));
    let text: String = sqlx::query_scalar("select data->>'text' from notifications where kind = 'token_expiry'")
        .fetch_one(&w.state.pool)
        .await
        .unwrap();
    assert!(text.starts_with("Your API token \"short\" expires on 20"), "{text}");
    // the warning wrote an event too; by the application's clock all of them are days old
    let events = count(&w, "select count(*) from events").await;
    assert_eq!(run(&w, "event-retention").await, events as u64);
    assert_eq!(count(&w, "select count(*) from events").await, 0);
    assert_eq!(run(&w, "session-sweep").await, 1);
    // expired 14 days after sending, kept 30 more
    assert_eq!(run(&w, "invite-expiry").await, 0);
    w.state.clock.advance(Duration::days(21));
    assert_eq!(run(&w, "invite-expiry").await, 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_clock_and_job_endpoints_exist_only_for_e2e(pool: PgPool) {
    let off = World::new(pool.clone(), &[]);
    let olivia = off.user("olivia", false).await;
    let browser = off.browser(olivia).await;
    expect(&off.get(&browser, "/api/test/clock").await, 404, "not_found");
    let run = off
        .call(&browser, Method::POST, "/api/test/jobs/key-release", Value::Null)
        .await;
    expect(&run, 404, "not_found");

    let on = World::new(pool, &[("ROX_E2E", "1")]);
    let (token, _) = on
        .token(
            &browser,
            json!({"name": "clock", "access": "read_write", "allProjects": true, "projects": [], "noExpiry": true}),
        )
        .await;
    let moved = on
        .call(&token, Method::POST, "/api/test/clock?advance=P1DT1H", Value::Null)
        .await;
    assert_eq!(
        (moved.status, moved.body["offset"].as_str()),
        (200, Some("PT90000S")),
        "{}",
        moved.body
    );
    let back = on.call(&token, Method::DELETE, "/api/test/clock", Value::Null).await;
    assert_eq!(back.body["offset"], "PT0S");
    let ran = on.call(&token, Method::POST, "/api/test/jobs/key-release", Value::Null).await;
    assert_eq!(ran.body, json!({"job": "key-release", "changed": 0}));
    let unknown = on.call(&token, Method::POST, "/api/test/jobs/nothing", Value::Null).await;
    expect(&unknown, 404, "not_found");
}
