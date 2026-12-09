//! Projects, members, invites, gates and access, on a real database.
mod common;
use axum::http::Method;
use common::{Caller, World, assert_schema, expect};
use roxpust::platform::access::Actor;
use roxpust::project::members;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct Person {
    id: Uuid,
    browser: Caller,
}

async fn person(w: &World, handle: &str, site_admin: bool) -> Person {
    let id = w.user(handle, site_admin).await;
    Person {
        id,
        browser: w.browser(id).await,
    }
}

async fn ok(w: &World, who: &Caller, method: Method, path: &str, body: Value, status: u16, schema: &str) -> Value {
    let reply = w.call(who, method, path, body).await;
    assert_eq!(reply.status, status, "{path}: {}", reply.body);
    if !schema.is_empty() {
        assert_schema(schema, &reply.body);
    }
    reply.body
}

async fn create(w: &World, who: &Caller, key: &str) -> Value {
    let body = json!({"name": format!("Project {key}"), "key": key});
    ok(w, who, Method::POST, "/api/v1/projects", body, 201, "Project").await
}

async fn add(w: &World, who: &Caller, key: &str, handle: &str, role: &str) {
    let path = format!("/api/v1/projects/{key}/members");
    let body = json!({"handle": handle, "role": role});
    ok(w, who, Method::POST, &path, body, 201, "MemberAdded").await;
}

async fn refuse(w: &World, who: &Caller, method: Method, path: &str, body: Value, status: u16, code: &str) {
    expect(&w.call(who, method, path, body).await, status, code);
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&w.state.pool).await.unwrap()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_new_project_has_its_creator_as_owner_and_seven_gates(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await.browser;
    let made = w
        .call(
            &olivia,
            Method::POST,
            "/api/v1/projects",
            json!({"name": " Alpha ", "key": "alpha"}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.headers["location"], "projects/alpha");
    assert_eq!(
        (made.body["name"].as_str(), made.body["role"].as_str()),
        (Some("Alpha"), Some("owner"))
    );
    assert_eq!(made.body["timeZone"], "Asia/Ho_Chi_Minh");

    let gates = ok(
        &w,
        &olivia,
        Method::GET,
        "/api/v1/projects/ALPHA/gates",
        Value::Null,
        200,
        "GateList",
    )
    .await;
    assert_eq!(gates["items"].as_array().unwrap().len(), 7);
    let mine = ok(&w, &olivia, Method::GET, "/api/v1/projects", Value::Null, 200, "ProjectList").await;
    assert_eq!(mine["items"][0]["key"], "alpha");

    for (key, code) in [("A", "key.invalid"), ("api", "key.reserved"), ("alpha", "key.taken")] {
        let body = json!({"name": "x", "key": key});
        refuse(&w, &olivia, Method::POST, "/api/v1/projects", body, 422, code).await;
    }
    let blank = json!({"name": "  ", "key": "blank"});
    refuse(
        &w,
        &olivia,
        Method::POST,
        "/api/v1/projects",
        blank,
        400,
        "validation.invalid",
    )
    .await;
    assert_eq!(count(&w, "select count(*) from projects").await, 1);
    assert_eq!(w.actions().await, ["project.created"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_outsider_sees_the_same_404_everywhere(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let oscar = person(&w, "oscar", false).await.browser;
    create(&w, &olivia.browser, "alpha").await;
    let nobody = Uuid::new_v4();
    let calls = [
        (Method::GET, "".to_string(), Value::Null),
        (Method::PATCH, "".into(), json!({"name": "x"})),
        (Method::POST, "/archive".into(), Value::Null),
        (Method::POST, "/restore".into(), Value::Null),
        (Method::POST, "/delete".into(), json!({"confirmKey": "alpha"})),
        (Method::POST, "/cancel-deletion".into(), Value::Null),
        (Method::GET, "/audit".into(), Value::Null),
        (Method::GET, "/members".into(), Value::Null),
        (Method::POST, "/members".into(), json!({"handle": "oscar", "role": "owner"})),
        (Method::PATCH, format!("/members/{}", olivia.id), json!({"role": "guest"})),
        (Method::DELETE, format!("/members/{}", olivia.id), Value::Null),
        (Method::GET, "/invites".into(), Value::Null),
        (Method::DELETE, format!("/invites/{nobody}"), Value::Null),
        (Method::GET, "/gates".into(), Value::Null),
        (Method::PUT, "/gates/1".into(), json!({})),
    ];
    for (method, rest, body) in calls {
        for key in ["alpha", "missing"] {
            let path = format!("/api/v1/projects/{key}{rest}");
            let reply = w.call(&oscar, method.clone(), &path, body.clone()).await;
            expect(&reply, 404, "not_found");
        }
    }
    let prefs = json!({"lastTab": "wiki"});
    refuse(&w, &oscar, Method::PUT, "/api/v1/me/prefs/alpha", prefs, 404, "not_found").await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn roles_grant_their_rights(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let adam = person(&w, "adam", false).await;
    let mai = person(&w, "mai", false).await;
    let gia = person(&w, "gia", false).await;
    w.user("sam", false).await;
    create(&w, &olivia.browser, "alpha").await;
    add(&w, &olivia.browser, "alpha", "@Adam", "admin").await;
    add(&w, &adam.browser, "alpha", "mai", "member").await;
    add(&w, &adam.browser, "alpha", "gia", "guest").await;

    let list = ok(
        &w,
        &gia.browser,
        Method::GET,
        "/api/v1/projects/alpha/members",
        Value::Null,
        200,
        "MemberList",
    )
    .await;
    let roles: Vec<_> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["owner", "admin", "member", "guest"]);

    let base = "/api/v1/projects/alpha";
    let members = format!("{base}/members");
    for who in [&mai, &gia] {
        let body = json!({"handle": "sam", "role": "guest"});
        refuse(&w, &who.browser, Method::POST, &members, body, 403, "role.forbidden").await;
        let rename = json!({"name": "x"});
        refuse(&w, &who.browser, Method::PATCH, base, rename, 403, "role.forbidden").await;
        refuse(
            &w,
            &who.browser,
            Method::GET,
            &format!("{base}/audit"),
            Value::Null,
            403,
            "role.forbidden",
        )
        .await;
    }
    let owner = json!({"handle": "sam", "role": "owner"});
    refuse(&w, &adam.browser, Method::POST, &members, owner, 403, "role.forbidden").await;
    let again = json!({"handle": "mai", "role": "guest"});
    refuse(&w, &adam.browser, Method::POST, &members, again, 409, "member.exists").await;
    let unknown = json!({"handle": "nobody", "role": "guest"});
    refuse(
        &w,
        &adam.browser,
        Method::POST,
        &members,
        unknown,
        422,
        "member.unknown_handle",
    )
    .await;
    refuse(
        &w,
        &adam.browser,
        Method::POST,
        &members,
        json!({"role": "guest"}),
        400,
        "validation.invalid",
    )
    .await;
    let archive = format!("{base}/archive");
    refuse(&w, &mai.browser, Method::POST, &archive, Value::Null, 403, "role.forbidden").await;

    // the last owner can neither step down nor leave
    let me = format!("{members}/{}", olivia.id);
    refuse(
        &w,
        &olivia.browser,
        Method::PATCH,
        &me,
        json!({"role": "admin"}),
        422,
        "owner.last",
    )
    .await;
    refuse(&w, &olivia.browser, Method::DELETE, &me, Value::Null, 422, "owner.last").await;
    // an admin cannot touch an owner; with two owners, one may leave
    let adam_path = format!("{members}/{}", adam.id);
    let changed = ok(
        &w,
        &olivia.browser,
        Method::PATCH,
        &adam_path,
        json!({"role": "owner"}),
        200,
        "Member",
    )
    .await;
    assert_eq!(changed["role"], "owner");
    ok(&w, &olivia.browser, Method::DELETE, &me, Value::Null, 204, "").await;
    refuse(&w, &olivia.browser, Method::GET, base, Value::Null, 404, "not_found").await;
    // anyone may leave
    let mai_path = format!("{members}/{}", mai.id);
    ok(&w, &mai.browser, Method::DELETE, &mai_path, Value::Null, 204, "").await;
    let actions = w.actions().await;
    for action in ["member.added", "member.role_changed", "member.left"] {
        assert!(actions.iter().any(|a| a == action), "{action} in {actions:?}");
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_database_keeps_an_owner(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    create(&w, &olivia.browser, "alpha").await;
    let error = sqlx::query("delete from memberships")
        .execute(&w.state.pool)
        .await
        .unwrap_err();
    let refused = roxpust::platform::error::ApiError::from(error);
    assert_eq!((refused.status.as_u16(), refused.code), (422, "owner.last"));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn archive_delete_and_cancel(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let adam = person(&w, "adam", false).await;
    create(&w, &olivia.browser, "alpha").await;
    add(&w, &olivia.browser, "alpha", "adam", "admin").await;
    let base = "/api/v1/projects/alpha";
    let at = |rest: &str| format!("{base}{rest}");
    let delete = json!({"confirmKey": "alpha"});
    let owner = &olivia.browser;
    let admin = &adam.browser;

    refuse(
        &w,
        owner,
        Method::POST,
        &at("/delete"),
        delete.clone(),
        409,
        "project.not_archived",
    )
    .await;
    refuse(
        &w,
        owner,
        Method::POST,
        &at("/restore"),
        Value::Null,
        409,
        "project.not_archived",
    )
    .await;
    let archived = ok(&w, admin, Method::POST, &at("/archive"), Value::Null, 200, "Project").await;
    assert_eq!(archived["state"], "archived");
    refuse(
        &w,
        owner,
        Method::POST,
        &at("/archive"),
        Value::Null,
        409,
        "project.not_active",
    )
    .await;
    // archived is read-only, and only those who could have written learn why
    refuse(&w, owner, Method::PATCH, base, json!({"name": "x"}), 409, "project.archived").await;
    ok(&w, admin, Method::GET, base, Value::Null, 200, "Project").await;
    let listed = ok(&w, owner, Method::GET, "/api/v1/projects", Value::Null, 200, "ProjectList").await;
    assert_eq!(listed["items"], json!([]));
    let all = ok(
        &w,
        owner,
        Method::GET,
        "/api/v1/projects?archived=true",
        Value::Null,
        200,
        "ProjectList",
    )
    .await;
    assert_eq!(all["items"][0]["state"], "archived");

    refuse(&w, admin, Method::POST, &at("/delete"), delete.clone(), 403, "role.forbidden").await;
    let wrong = json!({"confirmKey": "beta"});
    refuse(&w, owner, Method::POST, &at("/delete"), wrong, 422, "confirm.mismatch").await;
    let pending = ok(&w, owner, Method::POST, &at("/delete"), delete, 200, "Project").await;
    assert_eq!(pending["state"], "deletion_pending");
    assert!(pending["purgeAt"].is_string());
    // hidden from everyone but its owners
    refuse(&w, admin, Method::GET, base, Value::Null, 404, "not_found").await;
    ok(&w, owner, Method::GET, base, Value::Null, 200, "Project").await;
    refuse(&w, owner, Method::POST, &at("/restore"), Value::Null, 403, "role.forbidden").await;
    let cancelled = ok(&w, owner, Method::POST, &at("/cancel-deletion"), Value::Null, 200, "Project").await;
    assert_eq!(cancelled["state"], "archived");
    ok(&w, owner, Method::POST, &at("/restore"), Value::Null, 200, "Project").await;

    assert_eq!(count(&w, "select count(*) from events where topic = 'project'").await, 4);
    // owners are told of the archive and the deletion request, nobody else
    assert_eq!(count(&w, "select count(*) from notifications").await, 2);
    assert_eq!(
        count(&w, "select count(*) from notifications where kind = 'project_lifecycle'").await,
        2
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn renaming_checks_the_version_and_old_keys_keep_working(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let oscar = person(&w, "oscar", false).await.browser;
    let owner = &olivia.browser;
    create(&w, owner, "alpha").await;

    let renamed = w
        .call(owner, Method::PATCH, "/api/v1/projects/alpha", json!({"name": "A2"}))
        .await;
    assert_eq!(
        (renamed.status, renamed.body["version"].as_i64()),
        (200, Some(1)),
        "{}",
        renamed.body
    );
    assert_eq!(renamed.headers["etag"], "\"1\"");
    let stale = w
        .send_with(
            owner,
            Method::PATCH,
            "/api/v1/projects/alpha",
            ("if-match", "\"0\""),
            json!({"name": "A3"}),
        )
        .await;
    expect(&stale, 409, "version.conflict");
    let zone = json!({"timeZone": "Mars/Olympus"});
    refuse(
        &w,
        owner,
        Method::PATCH,
        "/api/v1/projects/alpha",
        zone,
        400,
        "validation.invalid",
    )
    .await;

    let moved = ok(
        &w,
        owner,
        Method::PATCH,
        "/api/v1/projects/alpha",
        json!({"key": "gamma"}),
        200,
        "Project",
    )
    .await;
    assert_eq!(moved["key"], "gamma");
    let old = w.get(owner, "/api/v1/projects/alpha/members?x=1").await;
    assert_eq!(old.status, 200, "{}", old.body);
    assert_eq!(old.headers["deprecation"], "true");
    assert_eq!(
        old.headers["link"],
        "<http://localhost:8080/pma/api/v1/projects/gamma/members>; rel=\"successor-version\""
    );
    assert!(
        w.get(owner, "/api/v1/projects/gamma")
            .await
            .headers
            .get("deprecation")
            .is_none()
    );
    assert!(
        w.get(&oscar, "/api/v1/projects/alpha")
            .await
            .headers
            .get("deprecation")
            .is_none()
    );

    // nobody else may take the old key for 90 days; the project itself may take it back
    let body = json!({"name": "x", "key": "alpha"});
    refuse(
        &w,
        &oscar,
        Method::POST,
        "/api/v1/projects",
        body.clone(),
        422,
        "key.reserved",
    )
    .await;
    ok(
        &w,
        owner,
        Method::PATCH,
        "/api/v1/projects/gamma",
        json!({"key": "alpha"}),
        200,
        "Project",
    )
    .await;
    ok(
        &w,
        owner,
        Method::PATCH,
        "/api/v1/projects/alpha",
        json!({"key": "delta"}),
        200,
        "Project",
    )
    .await;
    w.state.clock.advance(chrono::Duration::days(91));
    let later = w.browser(person_id(&w, "oscar").await).await;
    ok(&w, &later, Method::POST, "/api/v1/projects", body, 201, "Project").await;
}

async fn person_id(w: &World, handle: &str) -> Uuid {
    sqlx::query_scalar("select id from users where handle = $1::citext")
        .bind(handle)
        .fetch_one(&w.state.pool)
        .await
        .unwrap()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_email_with_no_account_is_invited_and_joins_on_sign_in(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let owner = &olivia.browser;
    create(&w, owner, "alpha").await;
    let members_path = "/api/v1/projects/alpha/members";
    let invites_path = "/api/v1/projects/alpha/invites";

    let owner_invite = json!({"email": "new@example.test", "role": "owner"});
    refuse(&w, owner, Method::POST, members_path, owner_invite, 422, "invite.owner").await;
    let bad = json!({"email": "nope", "role": "member"});
    refuse(&w, owner, Method::POST, members_path, bad, 400, "validation.invalid").await;
    let invite = json!({"email": "New@Example.test", "role": "member"});
    let made = ok(&w, owner, Method::POST, members_path, invite.clone(), 201, "MemberAdded").await;
    assert_eq!(
        (made["invite"]["email"].as_str(), made["invite"]["status"].as_str()),
        (Some("new@example.test"), Some("open"))
    );
    assert!(made.get("member").is_none());
    refuse(&w, owner, Method::POST, members_path, invite, 409, "invite.exists").await;

    let other = json!({"email": "gone@example.test", "role": "guest"});
    let gone = ok(&w, owner, Method::POST, members_path, other, 201, "MemberAdded").await;
    let gone_path = format!("{invites_path}/{}", gone["invite"]["id"].as_str().unwrap());
    ok(&w, owner, Method::DELETE, &gone_path, Value::Null, 204, "").await;
    refuse(&w, owner, Method::DELETE, &gone_path, Value::Null, 404, "not_found").await;

    // signing in accepts it; the provider half of sign-in is checked against Keycloak
    let user = person(&w, "newbie", false).await;
    let actor = Actor {
        user_id: Some(user.id),
        handle: "newbie".into(),
        site_admin: false,
        bootstrap: false,
        token: None,
    };
    members::accept_invites(&w.state, &actor, "new@example.test").await.unwrap();
    ok(
        &w,
        &user.browser,
        Method::GET,
        "/api/v1/projects/alpha",
        Value::Null,
        200,
        "Project",
    )
    .await;
    let open = ok(&w, owner, Method::GET, invites_path, Value::Null, 200, "InviteList").await;
    assert_eq!(open["items"], json!([]));

    // an expired invite shows as such, and is not accepted
    let late = json!({"email": "late@example.test", "role": "member"});
    ok(&w, owner, Method::POST, members_path, late, 201, "MemberAdded").await;
    w.state.clock.advance(chrono::Duration::days(15));
    let owner = w.browser(olivia.id).await;
    let open = ok(&w, &owner, Method::GET, invites_path, Value::Null, 200, "InviteList").await;
    assert_eq!(open["items"][0]["status"], "expired");
    let before = count(&w, "select count(*) from memberships").await;
    members::accept_invites(&w.state, &actor, "late@example.test").await.unwrap();
    assert_eq!(count(&w, "select count(*) from memberships").await, before);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn gate_owners_must_be_members(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let oscar = person(&w, "oscar", false).await;
    let owner = &olivia.browser;
    create(&w, owner, "alpha").await;
    let gate = "/api/v1/projects/alpha/gates/3";
    let outsider = json!({"ownerUserId": oscar.id});
    refuse(&w, owner, Method::PUT, gate, outsider, 422, "gate.owner_not_member").await;
    let set = ok(&w, owner, Method::PUT, gate, json!({"ownerUserId": olivia.id}), 200, "Gate").await;
    assert_eq!(set["owner"]["handle"], "olivia");
    let cleared = ok(&w, owner, Method::PUT, gate, json!({"ownerUserId": null}), 200, "Gate").await;
    assert!(cleared.get("owner").is_none());
    refuse(
        &w,
        owner,
        Method::PUT,
        "/api/v1/projects/alpha/gates/7",
        json!({}),
        404,
        "not_found",
    )
    .await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn site_admins_prefs_audit_and_the_bootstrap_admin(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let mai = person(&w, "mai", false).await;
    let root = person(&w, "root", true).await;
    let owner = &olivia.browser;
    create(&w, owner, "alpha").await;
    create(&w, owner, "zeta").await;
    add(&w, owner, "alpha", "mai", "member").await;

    let prefs = json!({"lastTab": "task"});
    ok(&w, owner, Method::PUT, "/api/v1/me/prefs/zeta", prefs, 204, "").await;
    let mine = ok(&w, owner, Method::GET, "/api/v1/projects", Value::Null, 200, "ProjectList").await;
    assert_eq!(mine["items"][0]["key"], "zeta");
    assert!(mine["items"][0]["lastVisitedAt"].is_string());
    let zeta = ok(&w, owner, Method::GET, "/api/v1/projects/zeta", Value::Null, 200, "Project").await;
    assert_eq!(zeta["lastTab"], "task");

    // a site admin reads, and the visit is on record; writing needs membership
    let seen = ok(
        &w,
        &root.browser,
        Method::GET,
        "/api/v1/projects/alpha",
        Value::Null,
        200,
        "Project",
    )
    .await;
    assert_eq!((seen["siteAdminView"].as_bool(), seen.get("role")), (Some(true), None));
    let rename = json!({"name": "x"});
    refuse(
        &w,
        &root.browser,
        Method::PATCH,
        "/api/v1/projects/alpha",
        rename,
        403,
        "role.forbidden",
    )
    .await;
    let all = ok(
        &w,
        &root.browser,
        Method::GET,
        "/api/v1/admin/projects",
        Value::Null,
        200,
        "AdminProjectList",
    )
    .await;
    assert_eq!(all["items"][0]["members"], 2);
    refuse(
        &w,
        owner,
        Method::GET,
        "/api/v1/admin/projects",
        Value::Null,
        403,
        "role.forbidden",
    )
    .await;

    let audit = "/api/v1/projects/alpha/audit";
    let first = ok(
        &w,
        &root.browser,
        Method::GET,
        &format!("{audit}?limit=2"),
        Value::Null,
        200,
        "AuditPage",
    )
    .await;
    assert_eq!(first["items"][0]["action"], "project.visited_by_site_admin");
    let cursor = first["nextCursor"].as_str().unwrap();
    let path = format!("{audit}?limit=2&cursor={cursor}");
    let rest = ok(&w, owner, Method::GET, &path, Value::Null, 200, "AuditPage").await;
    assert_eq!(rest["items"].as_array().unwrap().len(), 1);
    assert_eq!(rest["items"][0]["actor"]["handle"], "olivia");
    assert!(rest.get("nextCursor").is_none());
    refuse(
        &w,
        owner,
        Method::GET,
        &format!("{audit}?limit=0"),
        Value::Null,
        400,
        "validation.invalid",
    )
    .await;
    refuse(&w, &mai.browser, Method::GET, audit, Value::Null, 403, "role.forbidden").await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_token_reaches_only_its_projects(pool: PgPool) {
    let w = World::new(pool, &[]);
    let olivia = person(&w, "olivia", false).await;
    let owner = &olivia.browser;
    create(&w, owner, "alpha").await;
    create(&w, owner, "beta").await;
    let wanted = json!({"name": "one", "access": "read_write", "allProjects": false, "projects": ["alpha"]});
    let (token, made) = w.token(owner, wanted).await;
    assert_eq!(made["token"]["projects"], json!(["alpha"]));
    let (reader, _) = w
        .token(
            owner,
            json!({"name": "r", "access": "read", "allProjects": true, "projects": []}),
        )
        .await;

    ok(&w, &token, Method::GET, "/api/v1/projects/alpha", Value::Null, 200, "Project").await;
    refuse(
        &w,
        &token,
        Method::GET,
        "/api/v1/projects/beta",
        Value::Null,
        404,
        "not_found",
    )
    .await;
    let mine = ok(&w, &token, Method::GET, "/api/v1/projects", Value::Null, 200, "ProjectList").await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    // a rename moves the token with the project
    ok(
        &w,
        &token,
        Method::PATCH,
        "/api/v1/projects/alpha",
        json!({"key": "gamma"}),
        200,
        "Project",
    )
    .await;
    let listed = ok(&w, owner, Method::GET, "/api/v1/me/tokens", Value::Null, 200, "TokenList").await;
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["projects"] == json!(["gamma"]))
    );

    let rename = json!({"name": "x"});
    refuse(
        &w,
        &reader,
        Method::PATCH,
        "/api/v1/projects/beta",
        rename,
        403,
        "token.scope",
    )
    .await;
    let member = json!({"handle": "olivia", "role": "guest"});
    refuse(
        &w,
        &token,
        Method::POST,
        "/api/v1/projects/gamma/members",
        member,
        403,
        "token.scope",
    )
    .await;
    refuse(
        &w,
        &token,
        Method::GET,
        "/api/v1/admin/projects",
        Value::Null,
        403,
        "token.scope",
    )
    .await;
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_bootstrap_admin_cannot_create_projects(pool: PgPool) {
    let w = World::new(
        pool,
        &[
            ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
            ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", HASH),
        ],
    );
    let root = w.bootstrap("root").await;
    let body = json!({"name": "x", "key": "xx"});
    refuse(&w, &root, Method::POST, "/api/v1/projects", body, 403, "role.forbidden").await;
    let mine = ok(&w, &root, Method::GET, "/api/v1/projects", Value::Null, 200, "ProjectList").await;
    assert_eq!(mine["items"], json!([]));
    ok(
        &w,
        &root,
        Method::GET,
        "/api/v1/admin/projects",
        Value::Null,
        200,
        "AdminProjectList",
    )
    .await;
}

/// Any well-formed bcrypt hash: nobody signs in with it here.
const HASH: &str = "$2b$04$abcdefghijklmnopqrstuuJ3nVwA0cbOZ4rQ1nQ2yXhYc2mQwq5aW";
