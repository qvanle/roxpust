//! Sessions, CSRF, `/v1/me`, tokens, the bootstrap admin and user administration, on a real database. Signing in
//! with the provider is checked against Keycloak by `tests/stack.sh`.
mod common;
use axum::http::Method;
use chrono::Duration;
use common::{Caller, World, assert_schema, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn me_needs_a_session_and_carries_its_csrf_token(pool: PgPool) {
    let w = World::new(pool, &[]);
    expect(&w.get(&Caller::default(), "/api/v1/me").await, 401, "auth.required");
    expect(&w.get(&Caller::default(), "/api/nothing").await, 401, "auth.required");

    let id = w.user("mai", false).await;
    let mai = w.browser(id).await;
    let me = w.get(&mai, "/api/v1/me").await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_schema("Me", &me.body);
    assert_eq!(me.body["handle"], "mai");
    assert_eq!(me.body["csrfToken"], mai.csrf.clone().unwrap());
    assert!(me.body.get("email").is_none());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_cookie_call_that_changes_something_needs_the_csrf_token(pool: PgPool) {
    let w = World::new(pool, &[]);
    let mai = w.browser(w.user("mai", false).await).await;
    w.user("sam", false).await;
    for csrf in [None, Some("wrong".to_string())] {
        let forged = Caller { csrf, ..mai.clone() };
        expect(
            &w.call(&forged, Method::PATCH, "/api/v1/me", json!({"theme": "dark"})).await,
            403,
            "csrf.invalid",
        );
        expect(
            &w.call(&forged, Method::POST, "/api/v1/me", Value::Null).await,
            403,
            "csrf.invalid",
        );
    }

    let changed = w
        .call(
            &mai,
            Method::PATCH,
            "/api/v1/me",
            json!({"handle": "Mai.Le", "theme": "dark", "timeZone": "Europe/Paris"}),
        )
        .await;
    assert_eq!(changed.status, 200, "{}", changed.body);
    assert_schema("Me", &changed.body);
    assert_eq!(
        (&changed.body["handle"], &changed.body["theme"], &changed.body["timeZone"]),
        (&json!("mai.le"), &json!("dark"), &json!("Europe/Paris"))
    );
    let patch = |body| w.call(&mai, Method::PATCH, "/api/v1/me", body);
    let bad = patch(json!({"handle": "x"})).await;
    expect(&bad, 400, "validation.invalid");
    assert_eq!(bad.body["errors"][0]["code"], "handle.invalid");
    expect(&patch(json!({"handle": "SAM"})).await, 409, "handle.taken");
    let zone = patch(json!({"timeZone": "Mars/Base"})).await;
    assert_eq!(zone.body["errors"][0]["code"], "timezone.invalid");
    expect(&patch(json!({"siteAdmin": true})).await, 422, "validation.unknown_field");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_session_ends_after_12_hours_idle_or_7_days(pool: PgPool) {
    let w = World::new(pool, &[]);
    let id = w.user("mai", false).await;
    let idle = w.browser(id).await;
    w.state.clock.advance(Duration::hours(11));
    assert_eq!(w.get(&idle, "/api/v1/me").await.status, 200);
    w.state.clock.advance(Duration::hours(12) + Duration::minutes(1));
    expect(&w.get(&idle, "/api/v1/me").await, 401, "auth.required");

    let busy = w.browser(id).await;
    let mut alive = 0;
    for hours in (11..=7 * 24 + 11).step_by(11) {
        w.state.clock.advance(Duration::hours(11));
        if w.get(&busy, "/api/v1/me").await.status != 200 {
            break;
        }
        alive = hours;
    }
    assert!((6 * 24..=7 * 24).contains(&alive), "{alive}");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn sign_out_everywhere_ends_every_session(pool: PgPool) {
    let w = World::new(pool, &[]);
    let id = w.user("mai", false).await;
    let (here, there) = (w.browser(id).await, w.browser(id).await);
    let out = w
        .call(&here, Method::POST, "/api/v1/me/sign-out-everywhere", Value::Null)
        .await;
    assert_eq!(out.status, 204);
    assert!(out.headers["set-cookie"].to_str().unwrap().contains("Max-Age=0"));
    for caller in [&here, &there] {
        expect(&w.get(caller, "/api/v1/me").await, 401, "auth.required");
    }
    assert_eq!(w.actions().await, ["user.signout_everywhere"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn logout_takes_the_csrf_token_from_the_form(pool: PgPool) {
    let w = World::new(pool, &[]);
    let mai = w.browser(w.user("mai", false).await).await;
    let no_header = Caller {
        csrf: None,
        ..mai.clone()
    };
    let form = "application/x-www-form-urlencoded";
    let forged = w
        .send(&no_header, Method::POST, "/auth/logout", form, "_csrf=nope".into())
        .await;
    expect(&forged, 403, "csrf.invalid");
    let body = format!("_csrf={}", mai.csrf.clone().unwrap());
    let out = w.send(&no_header, Method::POST, "/auth/logout", form, body).await;
    assert_eq!(out.status, 302);
    assert_eq!(out.headers["location"], "http://localhost:8080/pma/");
    expect(&w.get(&mai, "/api/v1/me").await, 401, "auth.required");
    assert_eq!(w.actions().await, ["user.signout"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn tokens_are_made_used_and_revoked(pool: PgPool) {
    let w = World::new(pool, &[]);
    let mai = w.browser(w.user("mai", false).await).await;
    let (script, made) = w
        .token(&mai, json!({"name": "ci", "access": "read_write", "allProjects": true}))
        .await;
    let secret = script.bearer.clone().unwrap();
    assert_eq!((secret.len(), &secret[..4]), (56, "rox_"));
    assert!(made["token"]["expiresAt"].is_string());

    let me = w.get(&script, "/api/v1/me").await;
    assert_eq!((me.status, me.body["csrfToken"].as_str()), (200, Some("")), "{}", me.body);
    // no CSRF token is asked of a bearer call; what only a person may do is refused
    let child = json!({"name": "child", "access": "read", "allProjects": true});
    expect(
        &w.call(&script, Method::POST, "/api/v1/me/tokens", child.clone()).await,
        403,
        "token.scope",
    );
    expect(
        &w.call(&script, Method::POST, "/api/v1/me/sign-out-everywhere", Value::Null)
            .await,
        403,
        "token.scope",
    );

    let list = w.get(&mai, "/api/v1/me/tokens").await;
    assert_schema("TokenList", &list.body);
    assert_eq!(list.body["items"][0]["name"], "ci");
    assert!(list.body["items"][0]["lastUsedAt"].is_string());
    assert!(!list.body.to_string().contains(&secret[13..]), "the secret is shown once");

    let post = |body| w.call(&mai, Method::POST, "/api/v1/me/tokens", body);
    let ci = json!({"name": "ci", "access": "read", "allProjects": true});
    expect(&post(ci.clone()).await, 409, "token.name_taken");
    let odd = post(json!({"name": "x", "access": "read", "allProjects": true, "expiresInDays": 45})).await;
    assert_eq!(odd.body["errors"][0]["code"], "token.expiry");
    let none = post(json!({"name": "x", "access": "read", "allProjects": false})).await;
    assert_eq!(none.body["errors"][0]["field"], "projects");
    let unknown = post(json!({"name": "x", "access": "read", "allProjects": false, "projects": ["nope"]})).await;
    expect(&unknown, 422, "token.project_unknown");
    expect(
        &post(json!({"name": " ", "access": "read", "allProjects": true})).await,
        400,
        "validation.invalid",
    );

    let id = made["token"]["id"].as_str().unwrap();
    let path = format!("/api/v1/me/tokens/{id}");
    assert_eq!(w.call(&mai, Method::DELETE, &path, Value::Null).await.status, 204);
    expect(&w.get(&script, "/api/v1/me").await, 401, "token.revoked");
    expect(&w.call(&mai, Method::DELETE, &path, Value::Null).await, 404, "not_found");
    // the revoked token gave its name back
    w.token(&mai, ci).await;
    assert_eq!(w.actions().await, ["token.created", "token.revoked", "token.created"]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_token_expires_is_limited_and_dies_with_its_user(pool: PgPool) {
    let w = World::new(pool, &[]);
    let sam = w.user("sam", true).await;
    let id = w.user("mai", false).await;
    let mai = w.browser(id).await;
    let new = |name: &str, extra: Value| {
        let mut body = json!({"name": name, "access": "read", "allProjects": true});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body
    };
    let (month, _) = w.token(&mai, new("month", json!({"expiresInDays": 30}))).await;
    let (forever, made) = w.token(&mai, new("forever", json!({"noExpiry": true}))).await;
    assert!(made["token"].get("expiresAt").is_none());

    // wrong secrets and strangers
    let wrong = Caller {
        bearer: month.bearer.as_ref().map(|s| format!("{}x", &s[..s.len() - 1])),
        ..Caller::default()
    };
    expect(&w.get(&wrong, "/api/v1/me").await, 401, "token.invalid");
    let unknown = Caller {
        bearer: Some("rox_unknown".into()),
        ..Caller::default()
    };
    expect(
        &w.call(&unknown, Method::POST, "/api/v1/me", Value::Null).await,
        401,
        "token.invalid",
    );

    let mut limited = None;
    for _ in 0..400 {
        let reply = w.get(&forever, "/api/health").await;
        if reply.status != 200 {
            limited = Some(reply);
            break;
        }
    }
    let limited = limited.expect("over 300 calls a minute");
    expect(&limited, 429, "rate.limited");
    assert!(limited.headers.contains_key("retry-after"));

    w.state.clock.advance(Duration::days(31));
    expect(&w.get(&month, "/api/v1/me").await, 401, "token.expired");
    assert_eq!(w.get(&forever, "/api/v1/me").await.status, 200);

    let admin = w.browser(sam).await;
    let mai_now = w.browser(id).await;
    let path = format!("/api/v1/admin/users/{id}");
    let disabled = w.call(&admin, Method::PATCH, &path, json!({"disabled": true})).await;
    assert_eq!(disabled.status, 200, "{}", disabled.body);
    expect(&w.get(&forever, "/api/v1/me").await, 401, "user.disabled");
    // the sessions are gone
    expect(&w.get(&mai_now, "/api/v1/me").await, 401, "auth.required");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn site_admins_manage_users(pool: PgPool) {
    let hash = bcrypt::hash("unused", 4).unwrap();
    let w = World::new(
        pool,
        &[
            ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
            ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", hash.as_str()),
        ],
    );
    let sam = w.user("sam", true).await;
    let mai = w.user("mai", false).await;
    let (admin, member) = (w.browser(sam).await, w.browser(mai).await);
    expect(&w.get(&member, "/api/v1/admin/users").await, 403, "role.forbidden");
    let list = w.get(&admin, "/api/v1/admin/users").await;
    assert_schema("AdminUserList", &list.body);
    assert_eq!(list.body["items"][0]["handle"], "mai");

    let patch = |who: Caller, id: Uuid, body: Value| {
        let w = &w;
        async move { w.call(&who, Method::PATCH, &format!("/api/v1/admin/users/{id}"), body).await }
    };
    expect(
        &patch(member.clone(), sam, json!({"disabled": true})).await,
        403,
        "role.forbidden",
    );
    expect(&patch(admin.clone(), Uuid::new_v4(), json!({})).await, 404, "not_found");
    expect(
        &patch(admin.clone(), sam, json!({"disabled": true})).await,
        422,
        "user.self_disable",
    );
    let granted = patch(admin.clone(), mai, json!({"siteAdmin": true})).await;
    assert_schema("AdminUser", &granted.body);
    assert_eq!(granted.body["siteAdmin"], true);
    assert_eq!(w.get(&member, "/api/v1/admin/users").await.status, 200);
    assert_eq!(w.actions().await, ["user.site_admin_granted"]);

    // the bootstrap admin has no user row, so its audit rows must carry the address
    let root = w.bootstrap("root").await;
    assert_eq!(patch(root.clone(), mai, json!({"siteAdmin": false})).await.status, 200);
    assert_eq!(patch(root.clone(), mai, json!({"disabled": true})).await.status, 200);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_bootstrap_admin_signs_in_with_a_form_and_is_locked_out(pool: PgPool) {
    let hash = bcrypt::hash("right", 4).unwrap();
    let vars = [
        ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
        ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", hash.as_str()),
    ];
    let w = World::new(pool, &vars);
    let nobody = Caller::default();

    let form = w.get(&nobody, "/admin/login").await;
    assert_eq!(form.status, 200);
    assert!(form.text.contains("<h1>Site admin sign-in</h1>"));
    let cookie = form.headers["set-cookie"].to_str().unwrap();
    for part in ["Path=/pma", "HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    let visitor = Caller {
        cookie: Some(cookie.split(';').next().unwrap().to_string()),
        ..Caller::default()
    };
    let csrf = form
        .text
        .split("name=\"_csrf\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    let urlencoded = "application/x-www-form-urlencoded";
    let post = |who: Caller, body: String| {
        let w = &w;
        async move { w.send(&who, Method::POST, "/admin/login", urlencoded, body).await }
    };
    let wrong = format!("username=root&password=wrong&_csrf={csrf}");
    let right = format!("username=root&password=right&_csrf={csrf}");
    expect(
        &post(visitor.clone(), "username=root&password=right".into()).await,
        403,
        "csrf.invalid",
    );
    for _ in 0..5 {
        let reply = post(visitor.clone(), wrong.clone()).await;
        assert_eq!(reply.headers["location"], "http://localhost:8080/pma/admin/login?error");
    }
    // locked: the right password is refused too
    let locked = post(visitor.clone(), right.clone()).await;
    assert_eq!(locked.headers["location"], "http://localhost:8080/pma/admin/login?error");

    w.state.clock.advance(Duration::minutes(16));
    let signed = post(visitor.clone(), right).await;
    assert_eq!(signed.headers["location"], "http://localhost:8080/pma/");
    let admin_cookie = signed.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    assert_ne!(
        Some(&admin_cookie),
        visitor.cookie.as_ref(),
        "the session id changes at sign-in"
    );
    let admin = Caller {
        cookie: Some(admin_cookie),
        ..Caller::default()
    };
    let me = w.get(&admin, "/api/v1/me").await;
    assert_schema("Me", &me.body);
    assert_eq!((&me.body["handle"], &me.body["bootstrap"]), (&json!("root"), &json!(true)));
    let admin = Caller {
        csrf: me.body["csrfToken"].as_str().map(str::to_string),
        ..admin
    };
    let token = w.call(
        &admin,
        Method::POST,
        "/api/v1/me/tokens",
        json!({"name": "x", "access": "read", "allProjects": true}),
    );
    expect(&token.await, 403, "role.forbidden");
    expect(
        &w.call(&admin, Method::PATCH, "/api/v1/me", json!({"theme": "dark"})).await,
        403,
        "role.forbidden",
    );

    let rows: Vec<(String, String)> =
        sqlx::query_as("select action, host(source_ip) from audit_log where actor_type = 'bootstrap' order by id")
            .fetch_all(&w.state.pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 7, "{rows:?}");
    assert!(rows.iter().all(|(_, ip)| ip == "127.0.0.1"));
    assert_eq!(rows[6].0, "admin.signin");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn without_configuration_there_is_no_form_and_no_sign_in(pool: PgPool) {
    let w = World::new(pool, &[]);
    let nobody = Caller::default();
    expect(&w.get(&nobody, "/admin/login").await, 404, "not_found");
    let login = w.get(&nobody, "/auth/login").await;
    assert_eq!(login.status, 503);
    assert!(login.text.contains("Sign-in is not configured on this server."));
    let failed = w.get(&nobody, "/auth/error?reason=account_disabled").await;
    assert_eq!(failed.status, 401);
    assert!(failed.text.contains("Your account is disabled."));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_provider_that_is_down_is_said_so(pool: PgPool) {
    let w = World::new(pool, &[("ROX_OIDC_ISSUER", "http://127.0.0.1:1/realms/none")]);
    let login = w.get(&Caller::default(), "/auth/login").await;
    assert_eq!(login.status, 503);
    assert!(login.text.contains("The sign-in provider did not answer."));
}
