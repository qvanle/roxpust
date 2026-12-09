//! API tokens: `rox_<8>_<secret>`, stored as an argon2id hash and shown once.
use super::auth;
use crate::api::{Token, TokenAccess, TokenCreate, TokenCreateAccess, TokenCreated, TokenList};
use crate::platform::access::{Actor, TokenScope};
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use argon2::password_hash::SaltString;
use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

/// No letters or digits that read like another.
const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
const NO_TOKENS: &str = "The bootstrap admin cannot have API tokens";

/// Secrets that passed argon2 in the last minute, so a busy script does not pay for it on every call. The row is
/// read every time, so revoking and expiry take effect at once.
#[derive(Default)]
pub struct Verified(Mutex<HashMap<[u8; 32], DateTime<Utc>>>);

impl Verified {
    pub fn clear(&self) {
        self.0.lock().expect("never poisoned").clear();
    }
}

fn argon2() -> Argon2<'static> {
    let params = Params::new(16384, 2, 1, Some(32)).expect("valid parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// A new secret and its visible prefix.
fn generate() -> (String, String) {
    let id: String = (0..8)
        .map(|_| char::from(ALPHABET[rand::random_range(0..ALPHABET.len())]))
        .collect();
    let prefix = format!("rox_{id}");
    let secret = format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>()));
    (prefix, secret)
}

async fn hash(secret: String) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(ApiError::server)?;
        let hash = argon2().hash_password(secret.as_bytes(), &salt).map_err(ApiError::server)?;
        Ok(hash.to_string())
    })
    .await
    .map_err(ApiError::server)?
}

/// The visible prefix of a well-formed secret.
fn prefix_of(secret: &str) -> Option<String> {
    // the random part may hold underscores of its own
    match secret.splitn(3, '_').collect::<Vec<_>>()[..] {
        ["rox", id, rest] if !rest.is_empty() => Some(format!("rox_{id}")),
        _ => None,
    }
}

fn refused(code: &'static str, detail: &str) -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, code).detail(detail)
}

fn invalid() -> ApiError {
    refused("token.invalid", "This token is not valid")
}

#[derive(sqlx::FromRow)]
struct Stored {
    id: Uuid,
    user_id: Uuid,
    name: String,
    secret_hash: String,
    access: String,
    all_projects: bool,
    expires_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
}

/// The actor behind a bearer token, counted against its rate limit.
pub async fn authenticate(state: &AppState, secret: &str) -> Result<Actor> {
    let prefix = prefix_of(secret).ok_or_else(invalid)?;
    let token: Stored = sqlx::query_as(
        "select id, user_id, name, secret_hash, access, all_projects, expires_at, last_used_at, revoked_at
         from api_tokens where prefix = $1",
    )
    .bind(&prefix)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(invalid)?;
    let now = state.clock.now();
    check_secret(state, secret, token.secret_hash.clone(), now).await?;
    if token.revoked_at.is_some() {
        return Err(refused("token.revoked", "This token was revoked"));
    }
    if token.expires_at.is_some_and(|at| now >= at) {
        return Err(refused("token.expired", "This token expired"));
    }
    let (handle, site_admin): (String, bool) =
        sqlx::query_as("select handle::text, is_site_admin from users where id = $1 and disabled_at is null")
            .bind(token.user_id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(auth::disabled)?;
    if let Err(seconds) = state.identity.limiter.take(token.id, now) {
        let mut error =
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate.limited").detail("Over 300 calls a minute for this token");
        error.retry_after = Some(seconds);
        return Err(error);
    }
    if token.last_used_at.is_none_or(|at| now - at >= Duration::seconds(60)) {
        sqlx::query("update api_tokens set last_used_at = $2 where id = $1")
            .bind(token.id)
            .bind(now)
            .execute(&state.pool)
            .await?;
    }
    let projects: Option<Vec<Uuid>> = if token.all_projects {
        None
    } else {
        let ids = sqlx::query_scalar("select project_id from api_token_projects where token_id = $1")
            .bind(token.id)
            .fetch_all(&state.pool)
            .await?;
        Some(ids)
    };
    Ok(Actor {
        user_id: Some(token.user_id),
        handle,
        site_admin,
        bootstrap: false,
        token: Some(TokenScope {
            id: token.id,
            name: token.name,
            read_only: token.access == "read",
            projects,
        }),
    })
}

async fn check_secret(state: &AppState, secret: &str, stored: String, now: DateTime<Utc>) -> Result<()> {
    let key: [u8; 32] = Sha256::digest(secret).into();
    let cached = state.identity.verified.0.lock().expect("never poisoned").get(&key).copied();
    if cached.is_some_and(|until| now < until) {
        return Ok(());
    }
    let secret = secret.to_string();
    let right = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&stored).is_ok_and(|h| argon2().verify_password(secret.as_bytes(), &h).is_ok())
    })
    .await
    .map_err(ApiError::server)?;
    if !right {
        return Err(invalid());
    }
    let mut cache = state.identity.verified.0.lock().expect("never poisoned");
    cache.retain(|_, until| now < *until);
    cache.insert(key, now + Duration::minutes(1));
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    prefix: String,
    access: String,
    all_projects: bool,
    created_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    projects: Vec<String>,
}

/// A token's projects show under their current keys.
const COLUMNS: &str = "id, name, prefix, access, all_projects, created_at, expires_at, last_used_at,
    array(select k.key::text from api_token_projects t join project_keys k on k.project_id = t.project_id and k.is_current
          where t.token_id = api_tokens.id order by k.key) as projects";

fn view(row: Row, now: DateTime<Utc>) -> Token {
    Token {
        id: row.id,
        name: row.name,
        prefix: row.prefix,
        access: if row.access == "read" {
            TokenAccess::Read
        } else {
            TokenAccess::ReadWrite
        },
        all_projects: row.all_projects,
        projects: row.projects,
        created_at: row.created_at,
        expires_at: row.expires_at,
        last_used_at: row.last_used_at,
        expires_soon: Some(row.expires_at.is_some_and(|at| at < now + Duration::days(7))),
    }
}

pub async fn list(State(state): State<AppState>, actor: Actor) -> Result<Json<TokenList>> {
    let user = actor.user(NO_TOKENS)?;
    let sql = format!("select {COLUMNS} from api_tokens where user_id = $1 and revoked_at is null order by created_at desc");
    let rows: Vec<Row> = sqlx::query_as(&sql).bind(user).fetch_all(&state.pool).await?;
    let now = state.clock.now();
    Ok(Json(TokenList {
        items: rows.into_iter().map(|r| view(r, now)).collect(),
    }))
}

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    StrictJson(request): StrictJson<TokenCreate>,
) -> Result<Response> {
    actor.require_not_token()?;
    let user = actor.user(NO_TOKENS)?;
    let name = request.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::invalid_field("name", "notblank"));
    }
    if request.name.chars().count() > 60 {
        return Err(ApiError::invalid_field("name", "size"));
    }
    let days = match (request.no_expiry.unwrap_or(false), request.expires_in_days) {
        (true, _) => None,
        (false, None) => Some(90),
        (false, Some(d @ (30 | 90 | 365))) => Some(d),
        _ => {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
                .detail("Expiry is 30, 90 or 365 days, or none")
                .field("expiresInDays", "token.expiry"));
        }
    };
    let mut projects = Vec::new();
    if !request.all_projects {
        if request.projects.is_empty() {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
                .detail("Choose at least one project, or all projects")
                .field("projects", "validation.required"));
        }
        for key in &request.projects {
            let id: Uuid = sqlx::query_scalar(
                "select project_id from project_keys where key = $1::citext and is_current and project_id is not null",
            )
            .bind(key)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| ApiError::rule("token.project_unknown").detail(format!("No project with key {key}")))?;
            projects.push(id);
        }
    }
    let access = match request.access {
        TokenCreateAccess::Read => "read",
        TokenCreateAccess::ReadWrite => "read_write",
    };
    let (prefix, secret) = generate();
    let hash = hash(secret.clone()).await?;
    let now = state.clock.now();
    let expires_at = days.map(|d| now + Duration::days(d));
    let taken = || ApiError::conflict("token.name_taken").detail("You already have a token with this name");

    let mut tx = state.pool.begin().await?;
    // a revoked token gives its name back
    sqlx::query("delete from api_tokens where user_id = $1 and name = $2 and revoked_at is not null")
        .bind(user)
        .bind(&name)
        .execute(&mut *tx)
        .await?;
    let sql = "insert into api_tokens (user_id, name, prefix, secret_hash, access, all_projects, expires_at, created_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (user_id, name) do nothing returning id";
    let id: Uuid = sqlx::query_scalar(sql)
        .bind(user)
        .bind(&name)
        .bind(&prefix)
        .bind(&hash)
        .bind(access)
        .bind(request.all_projects)
        .bind(expires_at)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(taken)?;
    sqlx::query(
        "insert into api_token_projects (token_id, project_id) select $1, p from unnest($2::uuid[]) as p
         on conflict do nothing",
    )
    .bind(id)
    .bind(&projects)
    .execute(&mut *tx)
    .await?;
    let row: Row = sqlx::query_as(&format!("select {COLUMNS} from api_tokens where id = $1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let expires = expires_at.map_or_else(|| "never".to_string(), |at| at.to_rfc3339_opts(SecondsFormat::Millis, true));
    audit::Entry::new(Some(&actor), "token.created")
        .target("token", row.id)
        .data(json!({"name": name, "access": access, "expires": expires}))
        .record(&mut *tx)
        .await?;
    tx.commit().await?;

    let location = format!("tokens/{}", row.id);
    let body = TokenCreated {
        token: view(row, now),
        secret,
    };
    Ok((StatusCode::CREATED, [(header::LOCATION, location)], Json(body)).into_response())
}

pub async fn revoke(State(state): State<AppState>, actor: Actor, Path(token): Path<Uuid>) -> Result<StatusCode> {
    let user = actor.user(NO_TOKENS)?;
    let mut tx = state.pool.begin().await?;
    let revoked = sqlx::query("update api_tokens set revoked_at = $3 where id = $1 and user_id = $2 and revoked_at is null")
        .bind(token)
        .bind(user)
        .bind(state.clock.now())
        .execute(&mut *tx)
        .await?;
    if revoked.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    audit::Entry::new(Some(&actor), "token.revoked")
        .target("token", token)
        .record(&mut *tx)
        .await?;
    tx.commit().await?;
    state.identity.verified.clear();
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_have_the_published_shape() {
        let (prefix, secret) = generate();
        assert_eq!((prefix.len(), secret.len()), (12, 12 + 1 + 43));
        assert!(prefix[4..].bytes().all(|b| ALPHABET.contains(&b)));
        assert_eq!(prefix_of(&secret), Some(prefix));
        assert_eq!(prefix_of("rox_abc_x_y"), Some("rox_abc".into()));
        for bad in ["rox_abc", "rox_abc_", "pat_abc_x", ""] {
            assert_eq!(prefix_of(bad), None, "{bad}");
        }
    }
}
