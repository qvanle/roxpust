//! Browser sessions: one row each, named by the `ROXSESSION` cookie. 12 hours idle and 7 days in all, on the
//! application clock. The CSRF token is derived from the session id.
use crate::platform::config::Config;
use crate::platform::state::AppState;
use axum::http::{HeaderMap, HeaderValue, header};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const COOKIE: &str = "ROXSESSION";
pub const CSRF_HEADER: &str = "x-csrf-token";
pub const IDLE_HOURS: i64 = 12;
pub const ABSOLUTE_DAYS: i64 = 7;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Session {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub bootstrap_user: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub return_to: Option<String>,
    pub oidc_state: Option<String>,
    pub oidc_nonce: Option<String>,
    pub oidc_verifier: Option<String>,
    pub id_token: Option<String>,
}

fn cookie_id(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE)
        .filter_map(|(_, value)| STANDARD.decode(value).ok())
        .find_map(|bytes| Uuid::parse_str(std::str::from_utf8(&bytes).ok()?).ok())
}

/// The live session of the request, if any. An expired one is removed.
pub async fn load(state: &AppState, headers: &HeaderMap) -> Result<Option<Session>, sqlx::Error> {
    let Some(id) = cookie_id(headers) else {
        return Ok(None);
    };
    let found: Option<Session> = sqlx::query_as("select * from sessions where id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let Some(session) = found else {
        return Ok(None);
    };
    let now = state.clock.now();
    if now - session.last_seen_at > Duration::hours(IDLE_HOURS) || now - session.created_at >= Duration::days(ABSOLUTE_DAYS) {
        delete(state, session.id).await?;
        return Ok(None);
    }
    if now - session.last_seen_at >= Duration::minutes(1) {
        sqlx::query("update sessions set last_seen_at = $2 where id = $1")
            .bind(session.id)
            .bind(now)
            .execute(&state.pool)
            .await?;
    }
    Ok(Some(session))
}

/// A new session: signed in as a user or the bootstrap admin, or anonymous with neither.
pub async fn create(
    state: &AppState,
    user_id: Option<Uuid>,
    bootstrap_user: Option<&str>,
    id_token: Option<&str>,
) -> Result<Session, sqlx::Error> {
    sqlx::query_as(
        "insert into sessions (id, user_id, bootstrap_user, created_at, last_seen_at, id_token)
         values ($1, $2, $3, $4, $4, $5) returning *",
    )
    .bind(Uuid::new_v4())
    .bind(user_id)
    .bind(bootstrap_user)
    .bind(state.clock.now())
    .bind(id_token)
    .fetch_one(&state.pool)
    .await
}

pub async fn delete(state: &AppState, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("delete from sessions where id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(())
}

pub async fn delete_of_user(state: &AppState, user: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("delete from sessions where user_id = $1")
        .bind(user)
        .execute(&state.pool)
        .await?;
    Ok(())
}

fn cookie(config: &Config, value: &str, extra: &str) -> HeaderValue {
    let path = if config.base_path.is_empty() { "/" } else { &config.base_path };
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path={path}{extra}; HttpOnly{secure}; SameSite=Lax"
    ))
    .expect("ascii")
}

pub fn set_cookie(config: &Config, id: Uuid) -> (header::HeaderName, HeaderValue) {
    (header::SET_COOKIE, cookie(config, &STANDARD.encode(id.to_string()), ""))
}

pub fn clear_cookie(config: &Config) -> (header::HeaderName, HeaderValue) {
    (header::SET_COOKIE, cookie(config, "", "; Max-Age=0"))
}

pub fn csrf_token(session: Uuid) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(format!("roxpust-csrf-v1:{session}")))
}

/// Compared as digests, so the time taken says nothing about how much of the token was right.
pub fn csrf_matches(session: Uuid, given: &str) -> bool {
    Sha256::digest(given) == Sha256::digest(csrf_token(session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_cookie_among_others_and_checks_the_csrf_token() {
        let id = Uuid::new_v4();
        let mut headers = HeaderMap::new();
        let value = format!("a=1; {COOKIE}={}; b=2", STANDARD.encode(id.to_string()));
        headers.insert(header::COOKIE, value.parse().unwrap());
        assert_eq!(cookie_id(&headers), Some(id));
        assert!(csrf_matches(id, &csrf_token(id)));
        assert!(!csrf_matches(id, &csrf_token(Uuid::new_v4())) && !csrf_matches(id, ""));
        assert_eq!(csrf_token(id).len(), 43);
    }
}
