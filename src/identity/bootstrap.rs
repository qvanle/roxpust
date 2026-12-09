//! The break-glass site admin from the environment: a password form, no user row, and a lockout.
use super::{auth, session};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::config::Bootstrap;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::platform::web::{self, ClientIp};
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::extract::{Query, RawForm, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;

const FAILURES: usize = 5;
const MINUTES: i64 = 15;

/// Five failures within 15 minutes close the form for 15 minutes.
#[derive(Default)]
pub struct Lockout(Mutex<Failures>);

#[derive(Default)]
struct Failures {
    recent: Vec<DateTime<Utc>>,
    locked_until: Option<DateTime<Utc>>,
}

impl Lockout {
    fn locked(&self, now: DateTime<Utc>) -> bool {
        let failures = self.0.lock().expect("never poisoned");
        failures.locked_until.is_some_and(|until| now < until)
    }

    fn failed(&self, now: DateTime<Utc>) {
        let mut state = self.0.lock().expect("never poisoned");
        state.recent.retain(|at| now - *at < Duration::minutes(MINUTES));
        state.recent.push(now);
        if state.recent.len() >= FAILURES {
            *state = Failures {
                recent: Vec::new(),
                locked_until: Some(now + Duration::minutes(MINUTES)),
            };
        }
    }

    fn succeeded(&self) {
        *self.0.lock().expect("never poisoned") = Failures::default();
    }
}

pub fn actor(user: &str) -> Actor {
    Actor {
        user_id: None,
        handle: user.to_string(),
        site_admin: true,
        bootstrap: true,
        token: None,
    }
}

fn password_matches(hash: &str, password: &str) -> bool {
    if hash.starts_with("$argon2") {
        PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
    } else {
        bcrypt::verify(password, hash).unwrap_or(false)
    }
}

fn configured(state: &AppState) -> Result<&Bootstrap> {
    state.config.bootstrap.as_ref().ok_or_else(ApiError::not_found)
}

pub async fn form(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<Response> {
    configured(&state)?;
    // the form needs a session to hang its CSRF token on
    let (session, cookie) = match session::load(&state, &headers).await? {
        Some(s) => (s, None),
        None => {
            let s = session::create(&state, None, None, None).await?;
            let cookie = session::set_cookie(&state.config, s.id);
            (s, Some(cookie))
        }
    };
    let error = if query.contains_key("error") {
        r#"<p class="error">Wrong username or password, or too many attempts. Wait and try again.</p>"#
    } else {
        ""
    };
    let body = format!(
        r#"<h1>Site admin sign-in</h1>{error}<form method="post" action="{url}/admin/login"><label for="u">Username</label><input id="u" name="username" autocomplete="username" required><label for="p">Password</label><input id="p" name="password" type="password" autocomplete="current-password" required><input type="hidden" name="_csrf" value="{csrf}"><button type="submit">Sign in</button></form>"#,
        url = web::escape(&state.config.base_url()),
        csrf = session::csrf_token(session.id),
    );
    let mut response = web::page("Site admin sign-in", &body).into_response();
    if let Some((name, value)) = cookie {
        response.headers_mut().insert(name, value);
    }
    Ok(response)
}

pub async fn sign_in(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(form): RawForm,
) -> Result<Response> {
    let admin = configured(&state)?;
    let fields: HashMap<String, String> = serde_urlencoded::from_bytes(&form).map_err(|_| ApiError::contract())?;
    let field = |name: &str| fields.get(name).map_or("", String::as_str);
    let anonymous = session::load(&state, &headers)
        .await?
        .filter(|s| session::csrf_matches(s.id, field("_csrf")))
        .ok_or_else(auth::csrf_invalid)?;
    let now = state.clock.now();
    let locked = state.identity.lockout.locked(now);
    let ok = !locked && {
        let (hash, password) = (admin.hash.clone(), field("password").to_string());
        let right = tokio::task::spawn_blocking(move || password_matches(&hash, &password))
            .await
            .map_err(ApiError::server)?;
        right && field("username") == admin.user
    };
    let url = state.config.base_url();
    if !ok {
        if !locked {
            state.identity.lockout.failed(now);
        }
        let who = actor(field("username"));
        audit::Entry::new(Some(&who), "admin.signin_failed")
            .data(json!({"locked": locked}))
            .ip(ip)
            .record(&state.pool)
            .await?;
        return Ok(web::found(&format!("{url}/admin/login?error")));
    }
    state.identity.lockout.succeeded();
    // a new session id, so one planted before sign-in is worth nothing
    session::delete(&state, anonymous.id).await?;
    let session = session::create(&state, None, Some(&admin.user), None).await?;
    audit::Entry::new(Some(&actor(&admin.user)), "admin.signin")
        .ip(ip)
        .record(&state.pool)
        .await?;
    let mut response = web::found(&format!("{url}/"));
    let (name, value) = session::set_cookie(&state.config, session.id);
    response.headers_mut().insert(name, value);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_failures_in_the_window_lock_it() {
        let (lock, start) = (Lockout::default(), Utc::now());
        for m in 0..4 {
            lock.failed(start + Duration::minutes(m));
        }
        assert!(!lock.locked(start + Duration::minutes(4)));
        lock.failed(start + Duration::minutes(4));
        assert!(lock.locked(start + Duration::minutes(18)));
        assert!(!lock.locked(start + Duration::minutes(19)));
        // failures older than the window do not count
        for m in [0, 1, 2, 3, 16] {
            lock.failed(start + Duration::hours(1) + Duration::minutes(m));
        }
        assert!(!lock.locked(start + Duration::hours(1) + Duration::minutes(16)));
    }
}
