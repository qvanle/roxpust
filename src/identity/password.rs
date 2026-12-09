//! Email and password accounts: the sign-in page, the first site admin's setup, invites, resets and open sign-up.
//!
//! Every page is a small server-rendered form with the session's CSRF token, like the bootstrap admin's. One-time
//! links (setup, invite, reset) keep only a digest of their token. Passwords are hashed with Argon2id; five wrong
//! passwords for one email within 15 minutes lock that email for 15 minutes on this instance.
use super::{handles, session, signin};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::config::{LocalAuth, Signup};
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::platform::web::{self, ClientIp};
use crate::project::members;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::{Query, RawForm, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

pub const MIN_LENGTH: usize = 10;
pub const MAX_LENGTH: usize = 200;
const FAILURES: usize = 5;
const MINUTES: i64 = 15;
const SETUP_DAYS: i64 = 7;
pub const INVITE_DAYS: i64 = 7;
pub const RESET_HOURS: i64 = 24;

// ------------------------------------------------------------------------------------------------ passwords

/// Why a new password is refused, or `None` when it will do.
pub fn weakness(password: &str) -> Option<&'static str> {
    let n = password.chars().count();
    if n < MIN_LENGTH {
        Some("Use at least 10 characters")
    } else if n > MAX_LENGTH {
        Some("Use at most 200 characters")
    } else {
        None
    }
}

pub async fn hash(password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(ApiError::server)?;
        let hash = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(ApiError::server)?;
        Ok(hash.to_string())
    })
    .await
    .map_err(ApiError::server)?
}

/// Checks a password against a stored hash; with no hash it checks a dummy one, so an unknown email takes as long.
pub async fn verify(hash: Option<String>, password: String) -> Result<bool> {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let known = hash.is_some();
    let hash = match hash {
        Some(h) => h,
        None => DUMMY
            .get_or_init(|| {
                let salt = SaltString::encode_b64(&[7; 16]).expect("valid salt");
                Argon2::default()
                    .hash_password(b"no account has this password", &salt)
                    .expect("hashable")
                    .to_string()
            })
            .clone(),
    };
    let right = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
    })
    .await
    .map_err(ApiError::server)?;
    Ok(known && right)
}

// ------------------------------------------------------------------------------------------------ lockout

/// Wrong passwords per email, on this instance.
#[derive(Default)]
pub struct Lockouts(Mutex<HashMap<String, Failures>>);

/// Recent failures, and the end of a lockout.
type Failures = (Vec<DateTime<Utc>>, Option<DateTime<Utc>>);

impl Lockouts {
    fn locked(&self, key: &str, now: DateTime<Utc>) -> bool {
        let map = self.0.lock().expect("never poisoned");
        map.get(key).and_then(|(_, until)| *until).is_some_and(|until| now < until)
    }

    fn failed(&self, key: &str, now: DateTime<Utc>) {
        let mut map = self.0.lock().expect("never poisoned");
        if map.len() > 10_000 {
            map.retain(|_, (recent, until)| {
                until.is_some_and(|u| now < u) || recent.iter().any(|at| now - *at < Duration::minutes(MINUTES))
            });
        }
        let (recent, until) = map.entry(key.to_string()).or_default();
        recent.retain(|at| now - *at < Duration::minutes(MINUTES));
        recent.push(now);
        if recent.len() >= FAILURES {
            recent.clear();
            *until = Some(now + Duration::minutes(MINUTES));
        }
    }

    fn succeeded(&self, key: &str) {
        self.0.lock().expect("never poisoned").remove(key);
    }
}

// ------------------------------------------------------------------------------------------------ one-time links

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Setup,
    Invite,
    Reset,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Setup => "setup",
            Kind::Invite => "invite",
            Kind::Reset => "reset",
        }
    }
}

fn digest(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

/// A new link's token. Only its digest is stored.
pub async fn create_link(
    db: &mut PgConnection,
    kind: Kind,
    email: Option<&str>,
    user: Option<Uuid>,
    by: Option<Uuid>,
    now: DateTime<Utc>,
    lasts: Duration,
) -> Result<String> {
    let token = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
    sqlx::query(
        "insert into user_links (kind, token_hash, email, user_id, created_by, created_at, expires_at)
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(kind.name())
    .bind(digest(&token))
    .bind(email)
    .bind(user)
    .bind(by)
    .bind(now)
    .bind(now + lasts)
    .execute(db)
    .await?;
    Ok(token)
}

#[derive(sqlx::FromRow)]
struct Link {
    id: Uuid,
    email: Option<String>,
    user_id: Option<Uuid>,
}

/// The live link of this kind and token, locked until the transaction ends.
async fn live_link(db: &mut PgConnection, kind: Kind, token: &str, now: DateTime<Utc>) -> Result<Option<Link>> {
    Ok(sqlx::query_as(
        "select id, email::text, user_id from user_links
         where kind = $1 and token_hash = $2 and used_at is null and expires_at > $3 for update",
    )
    .bind(kind.name())
    .bind(digest(token))
    .bind(now)
    .fetch_optional(db)
    .await?)
}

async fn use_link(db: &mut PgConnection, id: Uuid, now: DateTime<Utc>) -> Result<()> {
    sqlx::query("update user_links set used_at = $2 where id = $1")
        .bind(id)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

pub fn link_url(state: &AppState, kind: Kind, token: &str) -> String {
    format!("{}/auth/{}?token={token}", state.config.base_url(), kind.name())
}

async fn no_users(db: &mut PgConnection) -> Result<bool> {
    Ok(!sqlx::query_scalar::<_, bool>("select exists (select 1 from users)")
        .fetch_one(db)
        .await?)
}

/// At start, on an instance with no users yet: a setup link for the first site admin, logged by whichever instance
/// makes it. Others say how to get a new one.
pub async fn announce_setup(state: &AppState) -> Result<()> {
    if state.config.local.is_none() {
        return Ok(());
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query("select pg_advisory_xact_lock(hashtext('roxpust-setup'))")
        .execute(&mut *tx)
        .await?;
    if !no_users(&mut tx).await? {
        return Ok(());
    }
    let now = state.clock.now();
    let live: bool = sqlx::query_scalar(
        "select exists (select 1 from user_links where kind = 'setup' and used_at is null and expires_at > $1)",
    )
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if live {
        tracing::warn!("no account yet: open the setup link another instance logged, or run `roxpust setup-link` for a new one");
        return Ok(());
    }
    let token = create_link(&mut tx, Kind::Setup, None, None, None, now, Duration::days(SETUP_DAYS)).await?;
    tx.commit().await?;
    tracing::warn!(
        "no account yet: make the first site admin at {} (valid {SETUP_DAYS} days)",
        link_url(state, Kind::Setup, &token)
    );
    Ok(())
}

/// `roxpust setup-link`: ends any earlier setup link and makes a new one, while there are no users.
pub async fn new_setup_link(state: &AppState) -> std::result::Result<String, String> {
    let fail = |e: ApiError| format!("{e:?}");
    let mut tx = state.pool.begin().await.map_err(|e| e.to_string())?;
    if !no_users(&mut tx).await.map_err(fail)? {
        return Err("there are accounts already: a site admin can invite people from the Admin page".into());
    }
    let now = state.clock.now();
    sqlx::query("update user_links set used_at = $1 where kind = 'setup' and used_at is null")
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    let token = create_link(&mut tx, Kind::Setup, None, None, None, now, Duration::days(SETUP_DAYS))
        .await
        .map_err(fail)?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(link_url(state, Kind::Setup, &token))
}

// ------------------------------------------------------------------------------------------------ accounts

pub fn email_ok(email: &str) -> bool {
    let email = email.trim();
    email.len() <= 254
        && !email.contains(char::is_whitespace)
        && email
            .split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.'))
}

async fn email_taken(db: &mut PgConnection, email: &str) -> Result<bool> {
    Ok(
        sqlx::query_scalar("select exists (select 1 from users where email = $1::citext)")
            .bind(email)
            .fetch_one(db)
            .await?,
    )
}

/// A new password account, with a free handle made from its email or name.
async fn create_user(
    db: &mut PgConnection,
    email: &str,
    name: &str,
    hash: &str,
    site_admin: bool,
    now: DateTime<Utc>,
) -> Result<Uuid> {
    let base = handles::base(Some(email), Some(name));
    for n in 1..1000 {
        let handle = handles::with_suffix(&base, n);
        let id: Option<Uuid> = sqlx::query_scalar(
            "insert into users (email, display_name, handle, password_hash, password_changed_at, is_site_admin,
                                last_login_at, created_at)
             values ($1, $2, $3::citext, $4, $5, $6, $5, $5) on conflict (handle) do nothing returning id",
        )
        .bind(email)
        .bind(name)
        .bind(&handle)
        .bind(hash)
        .bind(now)
        .bind(site_admin)
        .fetch_optional(&mut *db)
        .await?;
        if let Some(id) = id {
            return Ok(id);
        }
    }
    Err(ApiError::server(format!("no free handle for {base}")))
}

async fn actor_of(state: &AppState, id: Uuid) -> Result<Actor> {
    let (handle, site_admin): (String, bool) = sqlx::query_as("select handle::text, is_site_admin from users where id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    Ok(Actor {
        user_id: Some(id),
        handle,
        site_admin,
        bootstrap: false,
        token: None,
    })
}

// ------------------------------------------------------------------------------------------------ pages

type Form = HashMap<String, String>;

fn local(state: &AppState) -> Result<&LocalAuth> {
    state.config.local.as_ref().ok_or_else(ApiError::not_found)
}

fn form_of(raw: &[u8]) -> Result<Form> {
    serde_urlencoded::from_bytes(raw).map_err(|_| ApiError::contract())
}

fn field<'a>(form: &'a Form, name: &str) -> &'a str {
    form.get(name).map_or("", String::as_str)
}

/// The session behind a posted form, if its CSRF token is right.
async fn posted_session(state: &AppState, headers: &HeaderMap, form: &Form) -> Result<session::Session> {
    session::load(state, headers)
        .await?
        .filter(|s| session::csrf_matches(s.id, field(form, "_csrf")))
        .ok_or_else(super::auth::csrf_invalid)
}

/// Ends the form's session and signs the user in with a new one, then goes to `to` inside the app.
async fn sign_in(state: &AppState, old: Uuid, user: Uuid, to: &str, ip: std::net::IpAddr, how: &str) -> Result<Response> {
    session::delete(state, old).await?;
    let new = session::create(state, Some(user), None, None).await?;
    sqlx::query("update users set last_login_at = $2 where id = $1")
        .bind(user)
        .bind(state.clock.now())
        .execute(&state.pool)
        .await?;
    let actor = actor_of(state, user).await?;
    audit::Entry::new(Some(&actor), "user.signin")
        .data(json!({"method": how}))
        .ip(ip)
        .record(&state.pool)
        .await?;
    let mut response = web::found(&format!(
        "{}{}",
        state.config.base_url(),
        signin::safe_return(Some(&to.to_string()))
    ));
    let (name, value) = session::set_cookie(&state.config, new.id);
    response.headers_mut().insert(name, value);
    Ok(response)
}

fn input(id: &str, label: &str, kind: &str, auto: &str, value: &str) -> String {
    format!(
        r#"<label for="{id}">{label}</label><input id="{id}" name="{id}" type="{kind}" autocomplete="{auto}" value="{value}" required>"#,
        value = web::escape(value)
    )
}

fn new_password_fields() -> String {
    format!(
        "{}<p><small>At least {MIN_LENGTH} characters.</small></p>",
        input("password", "Password", "password", "new-password", "")
    )
}

/// A form page with the session's CSRF token, and the cookie of a new session when the visitor had none. With an
/// error it answers 422.
async fn form_page(
    state: &AppState,
    headers: &HeaderMap,
    title: &str,
    action: &str,
    error: Option<&str>,
    fields: &str,
    after: &str,
) -> Result<Response> {
    let (session, cookie) = signin::session_for(state, headers).await?;
    let status = if error.is_some() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    let error = error.map_or_else(String::new, |e| format!(r#"<p class="error">{}</p>"#, web::escape(e)));
    let body = format!(
        r#"<h1>{title}</h1>{error}<form method="post" action="{url}{action}">{fields}<input type="hidden" name="_csrf" value="{csrf}"><button type="submit">{title}</button></form>{after}"#,
        url = web::escape(&state.config.base_url()),
        action = web::escape(action),
        csrf = session::csrf_token(session.id),
    );
    let response = (status, web::page(title, &body)).into_response();
    Ok(signin::with_cookie(response, cookie))
}

fn gone(state: &AppState, what: &str) -> Response {
    let body = format!(
        r#"<h1>This link does not work</h1><p>{what} links work once and expire. Ask a site admin for a new one.</p><p><a class="button" href="{url}/auth/login">Sign in</a></p>"#,
        url = web::escape(&state.config.base_url()),
    );
    (StatusCode::GONE, web::page("Link expired", &body)).into_response()
}

// -------------------------------------------------------------------------------- sign in

/// `GET /auth/login`: the password form, with the provider's button when there is one. Without password accounts it
/// goes straight to the provider.
pub async fn login_page(state: State<AppState>, query: Query<Form>, headers: HeaderMap) -> Result<Response> {
    let Some(auth) = &state.config.local else {
        return signin::login(state, query, headers).await;
    };
    let back = signin::safe_return(query.get("return")).to_string();
    let url = state.config.base_url();
    let mut after = String::new();
    if state.config.oidc.is_some() {
        after.push_str(&format!(
            r#"<p><a class="button" href="{}/auth/sso?return={}">Sign in with single sign-on</a></p>"#,
            web::escape(&url),
            web::escape(&urlencode(&back))
        ));
    }
    if auth.signup == Signup::Open {
        after.push_str(&format!(
            r#"<p>No account? <a href="{}/auth/signup">Make one</a></p>"#,
            web::escape(&url)
        ));
    }
    let error = query
        .contains_key("error")
        .then_some("Wrong email or password, or too many attempts. Wait and try again.");
    let fields = format!(
        r#"{}{}<input type="hidden" name="return" value="{}">"#,
        input(
            "email",
            "Email",
            "email",
            "username",
            query.get("email").map_or("", String::as_str)
        ),
        input("password", "Password", "password", "current-password", ""),
        web::escape(&back)
    );
    form_page(&state, &headers, "Sign in", "/auth/login", error, &fields, &after).await
}

fn urlencode(text: &str) -> String {
    serde_urlencoded::to_string([("v", text)])
        .unwrap_or_default()
        .trim_start_matches("v=")
        .to_string()
}

/// `POST /auth/login`.
pub async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(raw): RawForm,
) -> Result<Response> {
    local(&state)?;
    let form = form_of(&raw)?;
    let visitor = posted_session(&state, &headers, &form).await?;
    let email = field(&form, "email").trim().to_lowercase();
    let back = signin::safe_return(form.get("return")).to_string();
    let now = state.clock.now();
    let locked = state.identity.lockouts.locked(&email, now);
    let found: Option<(Uuid, Option<String>, bool)> = sqlx::query_as(
        "select id, password_hash, disabled_at is not null from users where email = $1::citext and password_hash is not null",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await?;
    let right = verify(found.as_ref().and_then(|f| f.1.clone()), field(&form, "password").to_string()).await?;
    let user = found.filter(|_| right && !locked);
    let Some((id, _, disabled)) = user else {
        if !locked {
            state.identity.lockouts.failed(&email, now);
        }
        audit::Entry::new(None, "user.signin_failed")
            .data(json!({"method": "password", "locked": locked}))
            .ip(ip)
            .record(&state.pool)
            .await?;
        let to = format!(
            "{}/auth/login?error&email={}&return={}",
            state.config.base_url(),
            urlencode(&email),
            urlencode(&back)
        );
        return Ok(web::found(&to));
    };
    if disabled {
        return Ok(web::found(&format!(
            "{}/auth/error?reason=account_disabled",
            state.config.base_url()
        )));
    }
    state.identity.lockouts.succeeded(&email);
    sign_in(&state, visitor.id, id, &back, ip, "password").await
}

// -------------------------------------------------------------------------------- setup, invite, reset, sign-up

fn token_of(query: &Form) -> &str {
    query.get("token").map_or("", String::as_str)
}

/// `GET /auth/setup?token=`: the first site admin, while there are no users.
pub async fn setup_page(State(state): State<AppState>, Query(query): Query<Form>, headers: HeaderMap) -> Result<Response> {
    local(&state)?;
    let mut db = state.pool.acquire().await?;
    if !no_users(&mut db).await?
        || live_link(&mut db, Kind::Setup, token_of(&query), state.clock.now())
            .await?
            .is_none()
    {
        return Ok(gone(&state, "Setup"));
    }
    drop(db);
    let fields = format!(
        r#"<p>Make the first account. It is a site admin and can invite everyone else.</p>{}{}{}<input type="hidden" name="token" value="{}">"#,
        input("name", "Your name", "text", "name", ""),
        input("email", "Email", "email", "username", ""),
        new_password_fields(),
        web::escape(token_of(&query))
    );
    form_page(&state, &headers, "Set up Roxpust", "/auth/setup", None, &fields, "").await
}

/// `GET /auth/invite?token=`: an invited person names themselves and picks a password.
pub async fn invite_page(State(state): State<AppState>, Query(query): Query<Form>, headers: HeaderMap) -> Result<Response> {
    local(&state)?;
    let mut db = state.pool.acquire().await?;
    let Some(link) = live_link(&mut db, Kind::Invite, token_of(&query), state.clock.now()).await? else {
        return Ok(gone(&state, "Invite"));
    };
    drop(db);
    let fields = format!(
        r#"<p>You are invited as <b>{}</b>.</p>{}{}<input type="hidden" name="token" value="{}">"#,
        web::escape(link.email.as_deref().unwrap_or("")),
        input("name", "Your name", "text", "name", ""),
        new_password_fields(),
        web::escape(token_of(&query))
    );
    form_page(&state, &headers, "Make your account", "/auth/invite", None, &fields, "").await
}

/// `GET /auth/reset?token=`: a new password.
pub async fn reset_page(State(state): State<AppState>, Query(query): Query<Form>, headers: HeaderMap) -> Result<Response> {
    local(&state)?;
    let mut db = state.pool.acquire().await?;
    if live_link(&mut db, Kind::Reset, token_of(&query), state.clock.now())
        .await?
        .is_none()
    {
        return Ok(gone(&state, "Password reset"));
    }
    drop(db);
    let fields = format!(
        r#"{}<input type="hidden" name="token" value="{}">"#,
        new_password_fields(),
        web::escape(token_of(&query))
    );
    form_page(&state, &headers, "Set a new password", "/auth/reset", None, &fields, "").await
}

/// `GET /auth/signup`, when sign-up is open.
pub async fn signup_page(State(state): State<AppState>, headers: HeaderMap) -> Result<Response> {
    if local(&state)?.signup != Signup::Open {
        return Err(ApiError::not_found());
    }
    let fields = format!(
        "{}{}{}",
        input("name", "Your name", "text", "name", ""),
        input("email", "Email", "email", "username", ""),
        new_password_fields()
    );
    form_page(&state, &headers, "Make an account", "/auth/signup", None, &fields, "").await
}

/// The same form again with what went wrong, keeping what was typed except the password.
async fn again(
    state: &AppState,
    headers: &HeaderMap,
    title: &str,
    action: &str,
    error: &str,
    fields: String,
) -> Result<Response> {
    form_page(state, headers, title, action, Some(error), &fields, "").await
}

/// What a new-account form must hold, or why it does not.
fn new_account(form: &Form, with_email: bool) -> std::result::Result<(String, String, String), &'static str> {
    let name = field(form, "name").trim().to_string();
    let email = field(form, "email").trim().to_lowercase();
    let password = field(form, "password").to_string();
    if name.is_empty() || name.chars().count() > 100 {
        return Err("Give a name of up to 100 characters");
    }
    if with_email && !email_ok(&email) {
        return Err("Give a valid email address");
    }
    if let Some(why) = weakness(&password) {
        return Err(why);
    }
    Ok((name, email, password))
}

/// `POST /auth/setup`.
pub async fn setup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(raw): RawForm,
) -> Result<Response> {
    local(&state)?;
    let form = form_of(&raw)?;
    let visitor = posted_session(&state, &headers, &form).await?;
    let token = field(&form, "token").to_string();
    let (name, email, password) = match new_account(&form, true) {
        Ok(v) => v,
        Err(why) => {
            let fields = format!(
                r#"{}{}{}<input type="hidden" name="token" value="{}">"#,
                input("name", "Your name", "text", "name", field(&form, "name")),
                input("email", "Email", "email", "username", field(&form, "email")),
                new_password_fields(),
                web::escape(&token)
            );
            return again(&state, &headers, "Set up Roxpust", "/auth/setup", why, fields).await;
        }
    };
    let hash = hash(password).await?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    sqlx::query("select pg_advisory_xact_lock(hashtext('roxpust-setup'))")
        .execute(&mut *tx)
        .await?;
    let link = live_link(&mut tx, Kind::Setup, &token, now).await?;
    let (Some(link), true) = (link, no_users(&mut tx).await?) else {
        return Ok(gone(&state, "Setup"));
    };
    let id = create_user(&mut tx, &email, &name, &hash, true, now).await?;
    use_link(&mut tx, link.id, now).await?;
    tx.commit().await?;
    sign_in(&state, visitor.id, id, "/", ip, "setup").await
}

/// `POST /auth/invite`.
pub async fn accept_invite(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(raw): RawForm,
) -> Result<Response> {
    local(&state)?;
    let form = form_of(&raw)?;
    let visitor = posted_session(&state, &headers, &form).await?;
    let token = field(&form, "token").to_string();
    let (name, _, password) = match new_account(&form, false) {
        Ok(v) => v,
        Err(why) => {
            let fields = format!(
                r#"{}{}<input type="hidden" name="token" value="{}">"#,
                input("name", "Your name", "text", "name", field(&form, "name")),
                new_password_fields(),
                web::escape(&token)
            );
            return again(&state, &headers, "Make your account", "/auth/invite", why, fields).await;
        }
    };
    let hash = hash(password).await?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let Some(link) = live_link(&mut tx, Kind::Invite, &token, now).await? else {
        return Ok(gone(&state, "Invite"));
    };
    let email = link.email.clone().unwrap_or_default();
    if email_taken(&mut tx, &email).await? {
        use_link(&mut tx, link.id, now).await?;
        tx.commit().await?;
        return Ok(gone(&state, "Invite"));
    }
    let id = create_user(&mut tx, &email, &name, &hash, false, now).await?;
    use_link(&mut tx, link.id, now).await?;
    tx.commit().await?;
    members::accept_invites(&state, &actor_of(&state, id).await?, &email).await?;
    sign_in(&state, visitor.id, id, "/", ip, "invite").await
}

/// `POST /auth/reset`: the new password ends every session of the account.
pub async fn reset(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(raw): RawForm,
) -> Result<Response> {
    local(&state)?;
    let form = form_of(&raw)?;
    let visitor = posted_session(&state, &headers, &form).await?;
    let token = field(&form, "token").to_string();
    let password = field(&form, "password").to_string();
    if let Some(why) = weakness(&password) {
        let fields = format!(
            r#"{}<input type="hidden" name="token" value="{}">"#,
            new_password_fields(),
            web::escape(&token)
        );
        return again(&state, &headers, "Set a new password", "/auth/reset", why, fields).await;
    }
    let hash = hash(password).await?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let link = live_link(&mut tx, Kind::Reset, &token, now).await?;
    let Some((link, user)) = link.and_then(|l| l.user_id.map(|u| (l, u))) else {
        return Ok(gone(&state, "Password reset"));
    };
    let disabled: bool = sqlx::query_scalar("select disabled_at is not null from users where id = $1")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    set_password(&mut tx, user, &hash, now).await?;
    use_link(&mut tx, link.id, now).await?;
    tx.commit().await?;
    session::delete_of_user(&state, user).await?;
    if disabled {
        return Ok(web::found(&format!(
            "{}/auth/error?reason=account_disabled",
            state.config.base_url()
        )));
    }
    sign_in(&state, visitor.id, user, "/", ip, "reset").await
}

/// `POST /auth/signup`, when sign-up is open.
pub async fn signup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(raw): RawForm,
) -> Result<Response> {
    if local(&state)?.signup != Signup::Open {
        return Err(ApiError::not_found());
    }
    let form = form_of(&raw)?;
    let visitor = posted_session(&state, &headers, &form).await?;
    let fields = || {
        format!(
            "{}{}{}",
            input("name", "Your name", "text", "name", field(&form, "name")),
            input("email", "Email", "email", "username", field(&form, "email")),
            new_password_fields()
        )
    };
    let (name, email, password) = match new_account(&form, true) {
        Ok(v) => v,
        Err(why) => return again(&state, &headers, "Make an account", "/auth/signup", why, fields()).await,
    };
    let hash = hash(password).await?;
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    if email_taken(&mut tx, &email).await? {
        drop(tx);
        let why = "That email has an account already: sign in, or ask a site admin for a password reset";
        return again(&state, &headers, "Make an account", "/auth/signup", why, fields()).await;
    }
    let id = create_user(&mut tx, &email, &name, &hash, false, now).await?;
    tx.commit().await?;
    members::accept_invites(&state, &actor_of(&state, id).await?, &email).await?;
    sign_in(&state, visitor.id, id, "/", ip, "signup").await
}

pub async fn set_password(db: &mut PgConnection, user: Uuid, hash: &str, now: DateTime<Utc>) -> Result<()> {
    sqlx::query("update users set password_hash = $2, password_changed_at = $3 where id = $1")
        .bind(user)
        .bind(hash)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_10_to_200_characters() {
        assert!(weakness("short").is_some());
        assert!(weakness("ten chars!").is_none());
        assert!(weakness("ééééééééééé").is_none(), "characters, not bytes");
        assert!(weakness(&"x".repeat(201)).is_some());
    }

    #[test]
    fn emails_are_checked_loosely() {
        for good in ["a@b.co", "first.last+tag@sub.example.com"] {
            assert!(email_ok(good), "{good}");
        }
        for bad in ["", "a", "a@b", "@b.co", "a b@c.co", "a@.co", "a@co."] {
            assert!(!email_ok(bad), "{bad}");
        }
    }

    #[test]
    fn only_a_digest_of_a_link_is_kept() {
        let d = digest("secret");
        assert_ne!(d, "secret");
        assert_eq!(d, digest("secret"));
        assert_eq!(d.len(), 43);
    }

    #[test]
    fn five_wrong_passwords_lock_that_email_only() {
        let (lock, start) = (Lockouts::default(), Utc::now());
        for m in 0..5 {
            lock.failed("a@x.co", start + Duration::minutes(m));
        }
        assert!(lock.locked("a@x.co", start + Duration::minutes(5)));
        assert!(!lock.locked("b@x.co", start + Duration::minutes(5)));
        assert!(!lock.locked("a@x.co", start + Duration::minutes(20)));
        lock.succeeded("a@x.co");
        assert!(!lock.locked("a@x.co", start + Duration::minutes(5)));
    }

    #[tokio::test]
    async fn a_hash_verifies_only_its_password() {
        let h = hash("correct horse".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify(Some(h.clone()), "correct horse".into()).await.unwrap());
        assert!(!verify(Some(h), "wrong horse".into()).await.unwrap());
        assert!(!verify(None, "no account has this password".into()).await.unwrap());
    }
}
