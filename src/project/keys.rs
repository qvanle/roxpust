//! Project keys: what a key may be, who holds it, and where an old one leads.
use super::access;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use chrono::{DateTime, Duration, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

/// How long a key stays with the project that gave it up.
pub const RESERVED_FOR: Duration = Duration::days(90);

/// Names the app's own paths use.
const RESERVED: [&str; 11] = [
    "admin", "api", "auth", "login", "logout", "assets", "static", "health", "settings", "new", "_",
];

pub fn check(key: &str) -> Result<()> {
    let invalid = |why: &str| Err(ApiError::rule("key.invalid").detail(why));
    if key.trim().is_empty() {
        return invalid("A key is required");
    }
    if RESERVED.contains(&key.to_lowercase().as_str()) {
        return Err(ApiError::rule("key.reserved").detail(format!("\"{key}\" is reserved for the app's own pages")));
    }
    if !(2..=32).contains(&key.chars().count()) {
        return invalid("A key is 2 to 32 characters long");
    }
    if key != key.to_lowercase() {
        return invalid("A key uses lowercase letters only");
    }
    if !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return invalid("A key may hold only lowercase letters, digits and hyphens");
    }
    if !key.starts_with(|c: char| c.is_ascii_lowercase()) {
        return invalid("A key starts with a letter");
    }
    Ok(())
}

fn taken(key: &str) -> ApiError {
    ApiError::rule("key.taken").detail(format!("Another project uses the key \"{key}\""))
}

/// Makes `key` the current key of the project. A project may take back its own old key; another may have it only
/// once the reservation ends. The caller retires the project's previous key first.
pub async fn claim(db: &mut PgConnection, key: &str, project: Uuid, now: DateTime<Utc>) -> Result<()> {
    let holder: Option<(Option<Uuid>, bool, Option<DateTime<Utc>>)> =
        sqlx::query_as("select project_id, is_current, reserved_until from project_keys where key = $1::citext for update")
            .bind(key)
            .fetch_optional(&mut *db)
            .await?;
    if let Some((holder, current, reserved_until)) = holder {
        if holder == Some(project) {
            sqlx::query("update project_keys set is_current = true, reserved_until = null where key = $1::citext")
                .bind(key)
                .execute(db)
                .await?;
            return Ok(());
        }
        if current {
            return Err(taken(key));
        }
        if reserved_until.is_none_or(|until| until > now) {
            return Err(
                ApiError::rule("key.reserved").detail(format!("\"{key}\" was used recently and stays reserved for 90 days"))
            );
        }
        sqlx::query("delete from project_keys where key = $1::citext")
            .bind(key)
            .execute(&mut *db)
            .await?;
    }
    let inserted = sqlx::query(
        "insert into project_keys (key, project_id, created_at) values ($1::citext, $2, $3) on conflict (key) do nothing",
    )
    .bind(key)
    .bind(project)
    .bind(now)
    .execute(db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(taken(key));
    }
    Ok(())
}

/// The current key behind an old one, for a caller who may see the project. Anyone else gets no hint.
pub async fn successor(state: &AppState, actor: &Actor, key: &str) -> Option<String> {
    let old: bool = sqlx::query_scalar(
        "select exists (select 1 from project_keys where key = $1::citext and not is_current and project_id is not null)",
    )
    .bind(key)
    .fetch_one(&state.pool)
    .await
    .ok()?;
    if !old {
        return None;
    }
    let found = access::resolve(&state.pool, actor, key).await.ok()?;
    found.via_old_key.then_some(found.key)
}

/// An API call under an old key is served, and told the new address.
pub async fn old_key_headers(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let prefix = format!("{}/api/v1/projects/", state.config.base_path);
    let successor_of = match (
        request.uri().path().strip_prefix(&prefix),
        request.extensions().get::<Actor>(),
    ) {
        (Some(rest), Some(actor)) => {
            let (key, rest) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            successor(&state, actor, key)
                .await
                .map(|new| format!("{}/api/v1/projects/{new}{rest}", state.config.base_url()))
        }
        _ => None,
    };
    let mut response = next.run(request).await;
    if let Some(url) = successor_of
        && let Ok(link) = HeaderValue::from_str(&format!("<{url}>; rel=\"successor-version\""))
    {
        response.headers_mut().insert("deprecation", HeaderValue::from_static("true"));
        response.headers_mut().insert(header::LINK, link);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_key_may_be() {
        for good in ["ab", "alpha-2", &"a".repeat(32)] {
            assert!(check(good).is_ok(), "{good}");
        }
        for bad in ["", " ", "a", &"a".repeat(33), "Alpha", "al pha", "al_pha", "1ab", "-ab", "é2"] {
            assert_eq!(check(bad).unwrap_err().code, "key.invalid", "{bad}");
        }
        for reserved in ["api", "Admin", "_", "new"] {
            assert_eq!(check(reserved).unwrap_err().code, "key.reserved", "{reserved}");
        }
    }
}
