//! Email and password accounts: the first site admin's setup, sign-in and its lockout, invites, resets, open sign-up
//! and changing a password, on a real database.
mod common;
use axum::http::Method;
use chrono::Duration;
use common::{Caller, Reply, World, assert_schema, expect};
use serde_json::json;
use sqlx::PgPool;

const FORM: &str = "application/x-www-form-urlencoded";
const LOCAL: [(&str, &str); 1] = [("ROX_AUTH_LOCAL", "true")];
const OPEN: [(&str, &str); 2] = [("ROX_AUTH_LOCAL", "true"), ("ROX_AUTH_SIGNUP", "open")];

/// A browser that opened a form page: its cookie and the form's CSRF token.
struct Visitor {
    caller: Caller,
    csrf: String,
}

fn cookie_of(reply: &Reply) -> Option<String> {
    reply
        .headers
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string())
}

async fn open(w: &World, path: &str) -> (Reply, Visitor) {
    let page = w.get(&Caller::default(), path).await;
    let csrf = page
        .text
        .split("name=\"_csrf\" value=\"")
        .nth(1)
        .map(|rest| rest.split('"').next().unwrap().to_string())
        .unwrap_or_default();
    let caller = Caller {
        cookie: cookie_of(&page),
        ..Caller::default()
    };
    (page, Visitor { caller, csrf })
}

fn encode(fields: &[(&str, &str)]) -> String {
    serde_urlencoded::to_string(fields).unwrap()
}

async fn post(w: &World, v: &Visitor, path: &str, fields: &[(&str, &str)]) -> Reply {
    let mut all = fields.to_vec();
    all.push(("_csrf", v.csrf.as_str()));
    w.send(&v.caller, Method::POST, path, FORM, encode(&all)).await
}

/// The signed-in browser a sign-in redirect leaves behind, with its CSRF token from `/v1/me`.
async fn signed_in(w: &World, reply: &Reply) -> Caller {
    let caller = Caller {
        cookie: cookie_of(reply),
        ..Caller::default()
    };
    let me = w.get(&caller, "/api/v1/me").await;
    assert_eq!(me.status, 200, "{}", me.body);
    Caller {
        csrf: me.body["csrfToken"].as_str().map(str::to_string),
        ..caller
    }
}

fn token_in(url: &str) -> String {
    url.split("token=").nth(1).unwrap().to_string()
}

async fn setup_url(w: &World) -> String {
    roxpust::identity::password::new_setup_link(&w.state).await.unwrap()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn the_first_site_admin_comes_from_the_setup_link_once(pool: PgPool) {
    let w = World::new(pool, &LOCAL);
    let url = setup_url(&w).await;
    assert!(url.starts_with("http://localhost:8080/pma/auth/setup?token="), "{url}");
    let token = token_in(&url);

    let (page, _) = open(&w, "/auth/setup?token=wrong").await;
    assert_eq!(page.status, 410);
    let (page, v) = open(&w, &format!("/auth/setup?token={token}")).await;
    assert_eq!(page.status, 200);
    assert!(page.text.contains("Set up Roxpust"));

    let short = post(
        &w,
        &v,
        "/auth/setup",
        &[
            ("token", &token),
            ("name", "Ana"),
            ("email", "ana@x.co"),
            ("password", "short"),
        ],
    )
    .await;
    assert_eq!(short.status, 422);
    assert!(short.text.contains("at least 10 characters"));

    let made = post(
        &w,
        &v,
        "/auth/setup",
        &[
            ("token", &token),
            ("name", "Ana"),
            ("email", "Ana@X.co"),
            ("password", "a long password"),
        ],
    )
    .await;
    assert_eq!(made.status, 302, "{}", made.text);
    assert_eq!(made.headers["location"], "http://localhost:8080/pma/");
    assert_ne!(cookie_of(&made), v.caller.cookie, "the session id changes at sign-in");
    let ana = signed_in(&w, &made).await;
    let me = w.get(&ana, "/api/v1/me").await;
    assert_schema("Me", &me.body);
    assert_eq!(
        (&me.body["email"], &me.body["siteAdmin"], &me.body["password"]),
        (&json!("ana@x.co"), &json!(true), &json!(true))
    );

    // the link works once, and there is no second setup
    let (again, _) = open(&w, &format!("/auth/setup?token={token}")).await;
    assert_eq!(again.status, 410);
    assert!(roxpust::identity::password::new_setup_link(&w.state).await.is_err());
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_password_signs_in_and_five_wrong_ones_lock_the_email(pool: PgPool) {
    let w = World::new(pool, &LOCAL);
    let token = token_in(&setup_url(&w).await);
    let (_, v) = open(&w, &format!("/auth/setup?token={token}")).await;
    post(
        &w,
        &v,
        "/auth/setup",
        &[
            ("token", &token),
            ("name", "Ana"),
            ("email", "ana@x.co"),
            ("password", "a long password"),
        ],
    )
    .await;

    let (page, v) = open(&w, "/auth/login?return=/alpha/wiki").await;
    assert_eq!(page.status, 200);
    assert!(page.text.contains("name=\"return\" value=\"/alpha/wiki\""));
    assert!(!page.text.contains("single sign-on"), "no provider is set");
    assert!(!page.text.contains("/auth/signup"), "sign-up is by invite");

    let wrong = [
        ("email", "ana@x.co"),
        ("password", "not the password"),
        ("return", "/alpha/wiki"),
    ];
    let right = [
        ("email", "ANA@x.co"),
        ("password", "a long password"),
        ("return", "/alpha/wiki"),
    ];
    let unknown = post(
        &w,
        &v,
        "/auth/login",
        &[("email", "who@x.co"), ("password", "a long password")],
    )
    .await;
    assert!(unknown.headers["location"].to_str().unwrap().contains("/auth/login?error"));
    for _ in 0..5 {
        let r = post(&w, &v, "/auth/login", &wrong).await;
        assert!(r.headers["location"].to_str().unwrap().contains("/auth/login?error"));
    }
    let locked = post(&w, &v, "/auth/login", &right).await;
    assert!(
        locked.headers["location"].to_str().unwrap().contains("/auth/login?error"),
        "locked: even the right one"
    );

    w.state.clock.advance(Duration::minutes(16));
    let ok = post(&w, &v, "/auth/login", &right).await;
    assert_eq!(ok.headers["location"], "http://localhost:8080/pma/alpha/wiki");
    let ana = signed_in(&w, &ok).await;
    assert_eq!(w.get(&ana, "/api/v1/me").await.body["handle"], "ana");

    // a disabled account is told so
    sqlx::query("update users set disabled_at = now()")
        .execute(&w.state.pool)
        .await
        .unwrap();
    let (_, v) = open(&w, "/auth/login").await;
    let disabled = post(&w, &v, "/auth/login", &right).await;
    assert_eq!(
        disabled.headers["location"],
        "http://localhost:8080/pma/auth/error?reason=account_disabled"
    );

    let failed: i64 = sqlx::query_scalar("select count(*) from audit_log where action = 'user.signin_failed'")
        .fetch_one(&w.state.pool)
        .await
        .unwrap();
    assert_eq!(failed, 7);
    expect(
        &w.send(&Caller::default(), Method::POST, "/auth/login", FORM, encode(&right))
            .await,
        403,
        "csrf.invalid",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_site_admin_invites_and_resets_with_links(pool: PgPool) {
    let w = World::new(pool, &LOCAL);
    let admin = w.browser(w.user("root", true).await).await;
    let member = w.browser(w.user("mem", false).await).await;
    // a project invite waiting for the email is accepted with the account
    let project = w
        .call(
            &admin,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Alpha", "key": "alpha"}),
        )
        .await;
    assert_eq!(project.status, 201, "{}", project.body);
    let pending = w
        .call(
            &admin,
            Method::POST,
            "/api/v1/projects/alpha/members",
            json!({"email": "bo@x.co", "role": "member"}),
        )
        .await;
    assert!(pending.status < 300, "{}", pending.body);

    let body = json!({"email": "Bo@x.co"});
    expect(
        &w.call(&member, Method::POST, "/api/v1/admin/invites", body.clone()).await,
        403,
        "role.forbidden",
    );
    expect(
        &w.call(&admin, Method::POST, "/api/v1/admin/invites", json!({"email": "nope"}))
            .await,
        422,
        "email.invalid",
    );
    let link = w.call(&admin, Method::POST, "/api/v1/admin/invites", body.clone()).await;
    assert_eq!(link.status, 201, "{}", link.body);
    assert_schema("SignInLink", &link.body);
    let token = token_in(link.body["url"].as_str().unwrap());

    let (page, v) = open(&w, &format!("/auth/invite?token={token}")).await;
    assert!(page.text.contains("bo@x.co"));
    let made = post(
        &w,
        &v,
        "/auth/invite",
        &[("token", &token), ("name", "Bo"), ("password", "bo's long password")],
    )
    .await;
    assert_eq!(made.status, 302, "{}", made.text);
    let bo = signed_in(&w, &made).await;
    let mine = w.get(&bo, "/api/v1/projects").await;
    assert_eq!(mine.body["items"][0]["key"], "alpha", "{}", mine.body);
    let (again, _) = open(&w, &format!("/auth/invite?token={token}")).await;
    assert_eq!(again.status, 410);
    expect(
        &w.call(&admin, Method::POST, "/api/v1/admin/invites", body).await,
        409,
        "email.taken",
    );

    // a reset link sets a new password and ends Bo's sessions
    let users = w.get(&admin, "/api/v1/admin/users").await;
    let bo_row = users.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["handle"] == "bo")
        .unwrap()
        .clone();
    assert_eq!(bo_row["password"], true);
    let id = bo_row["id"].as_str().unwrap();
    let root_id = users.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["handle"] == "root")
        .unwrap()["id"]
        .clone();
    expect(
        &w.send(
            &admin,
            Method::POST,
            &format!("/api/v1/admin/users/{}/password-reset", root_id.as_str().unwrap()),
            "application/json",
            String::new(),
        )
        .await,
        422,
        "password.none",
    );
    let reset = w
        .send(
            &admin,
            Method::POST,
            &format!("/api/v1/admin/users/{id}/password-reset"),
            "application/json",
            String::new(),
        )
        .await;
    assert_eq!(reset.status, 201, "{}", reset.body);
    let token = token_in(reset.body["url"].as_str().unwrap());
    let (_, v) = open(&w, &format!("/auth/reset?token={token}")).await;
    let done = post(
        &w,
        &v,
        "/auth/reset",
        &[("token", &token), ("password", "a brand new password")],
    )
    .await;
    assert_eq!(done.status, 302, "{}", done.text);
    expect(&w.get(&bo, "/api/v1/me").await, 401, "auth.required");
    let (_, v) = open(&w, "/auth/login").await;
    let back = post(
        &w,
        &v,
        "/auth/login",
        &[("email", "bo@x.co"), ("password", "a brand new password")],
    )
    .await;
    assert_eq!(back.headers["location"], "http://localhost:8080/pma/");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn i_change_my_password_and_my_other_sessions_end(pool: PgPool) {
    let w = World::new(pool, &LOCAL);
    let token = token_in(&setup_url(&w).await);
    let (_, v) = open(&w, &format!("/auth/setup?token={token}")).await;
    let made = post(
        &w,
        &v,
        "/auth/setup",
        &[
            ("token", &token),
            ("name", "Ana"),
            ("email", "ana@x.co"),
            ("password", "a long password"),
        ],
    )
    .await;
    let here = signed_in(&w, &made).await;
    let (_, v) = open(&w, "/auth/login").await;
    let there = signed_in(
        &w,
        &post(
            &w,
            &v,
            "/auth/login",
            &[("email", "ana@x.co"), ("password", "a long password")],
        )
        .await,
    )
    .await;

    let change = |current: &str, new: &str| json!({"currentPassword": current, "newPassword": new});
    expect(
        &w.call(
            &here,
            Method::POST,
            "/api/v1/me/password",
            change("wrong one!", "another long one"),
        )
        .await,
        422,
        "password.wrong",
    );
    expect(
        &w.call(&here, Method::POST, "/api/v1/me/password", change("a long password", "short"))
            .await,
        422,
        "password.weak",
    );
    let ok = w
        .call(
            &here,
            Method::POST,
            "/api/v1/me/password",
            change("a long password", "another long one"),
        )
        .await;
    assert_eq!(ok.status, 204, "{}", ok.body);
    assert_eq!(w.get(&here, "/api/v1/me").await.status, 200, "this session stays");
    expect(&w.get(&there, "/api/v1/me").await, 401, "auth.required");

    // an account of the provider has no password to change
    let sso = w.browser(w.user("sso", false).await).await;
    expect(
        &w.call(&sso, Method::POST, "/api/v1/me/password", change("x", "another long one"))
            .await,
        422,
        "password.none",
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn sign_up_is_open_only_when_set(pool: PgPool) {
    let invite_only = World::new(pool.clone(), &LOCAL);
    expect(&invite_only.get(&Caller::default(), "/auth/signup").await, 404, "not_found");

    let w = World::new(pool, &OPEN);
    let (login, _) = open(&w, "/auth/login").await;
    assert!(login.text.contains("/auth/signup"));
    let (_, v) = open(&w, "/auth/signup").await;
    let fields = [("name", "Cy"), ("email", "cy@x.co"), ("password", "cy's long password")];
    let made = post(&w, &v, "/auth/signup", &fields).await;
    assert_eq!(made.status, 302, "{}", made.text);
    let cy = signed_in(&w, &made).await;
    assert_eq!(w.get(&cy, "/api/v1/me").await.body["siteAdmin"], false);
    let (_, v) = open(&w, "/auth/signup").await;
    let twice = post(&w, &v, "/auth/signup", &fields).await;
    assert_eq!(twice.status, 422);
    assert!(twice.text.contains("has an account already"));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn with_a_provider_too_the_form_offers_single_sign_on(pool: PgPool) {
    let w = World::new(
        pool,
        &[
            ("ROX_AUTH_LOCAL", "true"),
            ("ROX_OIDC_ISSUER", "http://127.0.0.1:1/realms/none"),
        ],
    );
    let (page, _) = open(&w, "/auth/login?return=/alpha").await;
    assert_eq!(page.status, 200);
    assert!(page.text.contains("/auth/sso?return=%2Falpha"), "{}", page.text);
    // the provider is down: /auth/sso says so, as /auth/login does without password accounts
    let sso = w.get(&Caller::default(), "/auth/sso").await;
    assert_eq!(sso.status, 503);
}
