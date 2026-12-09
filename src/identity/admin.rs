//! What site admins do with users.
use super::password::{self, Kind};
use super::session;
use crate::api::{AccountInviteCreate, AdminUser, AdminUserList, AdminUserUpdate, SignInLink};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Duration;
use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    handle: String,
    display_name: String,
    email: Option<String>,
    is_site_admin: bool,
    disabled: bool,
    last_login_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    password: bool,
}

const USERS: &str = "select id, handle::text, display_name, email::text, is_site_admin, disabled_at is not null as disabled,
                     last_login_at, created_at, password_hash is not null as password from users";

fn view(row: Row) -> AdminUser {
    AdminUser {
        id: row.id,
        handle: row.handle,
        display_name: row.display_name,
        email: row.email,
        site_admin: row.is_site_admin,
        disabled: row.disabled,
        last_login_at: row.last_login_at,
        created_at: row.created_at,
        password: Some(row.password),
    }
}

fn require_site_admin(actor: &Actor, why: &str) -> Result<()> {
    actor.require_not_token()?;
    if actor.site_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden().detail(why))
    }
}

pub async fn list_users(State(state): State<AppState>, actor: Actor) -> Result<Json<AdminUserList>> {
    require_site_admin(&actor, "Only site admins can list every user")?;
    let rows: Vec<Row> = sqlx::query_as(&format!("{USERS} order by display_name, handle"))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(AdminUserList {
        items: rows.into_iter().map(view).collect(),
    }))
}

pub async fn update_user(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(user): Path<Uuid>,
    StrictJson(change): StrictJson<AdminUserUpdate>,
) -> Result<Json<AdminUser>> {
    require_site_admin(&actor, "Only site admins can do this")?;
    let by_id = format!("{USERS} where id = $1");
    let mut tx = state.pool.begin().await?;
    let before: Row = sqlx::query_as(&format!("{by_id} for update"))
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if let Some(admin) = change.site_admin.filter(|a| *a != before.is_site_admin) {
        sqlx::query("update users set is_site_admin = $2 where id = $1")
            .bind(user)
            .bind(admin)
            .execute(&mut *tx)
            .await?;
        let action = if admin {
            "user.site_admin_granted"
        } else {
            "user.site_admin_revoked"
        };
        audit::Entry::new(Some(&actor), action)
            .target("user", user)
            .ip(ip)
            .record(&mut *tx)
            .await?;
    }
    let disabling = change.disabled.filter(|d| *d != before.disabled);
    if let Some(disabled) = disabling {
        if disabled && actor.user_id == Some(user) {
            return Err(ApiError::rule("user.self_disable").detail("You cannot disable your own account"));
        }
        sqlx::query("update users set disabled_at = $2 where id = $1")
            .bind(user)
            .bind(disabled.then(|| state.clock.now()))
            .execute(&mut *tx)
            .await?;
        let action = if disabled { "user.disabled" } else { "user.enabled" };
        audit::Entry::new(Some(&actor), action)
            .target("user", user)
            .ip(ip)
            .record(&mut *tx)
            .await?;
    }
    let after: Row = sqlx::query_as(&by_id).bind(user).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    if disabling == Some(true) {
        session::delete_of_user(&state, user).await?;
        state.identity.verified.clear();
    }
    Ok(Json(view(after)))
}

fn local_off() -> ApiError {
    ApiError::rule("auth.local_off").detail("Password accounts are off on this server")
}

/// `POST /v1/admin/invites`: a link that makes a password account for this email.
pub async fn invite(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    StrictJson(body): StrictJson<AccountInviteCreate>,
) -> Result<(StatusCode, Json<SignInLink>)> {
    require_site_admin(&actor, "Only site admins can invite people")?;
    state.config.local.as_ref().ok_or_else(local_off)?;
    let email = body.email.trim().to_lowercase();
    if !password::email_ok(&email) {
        return Err(ApiError::rule("email.invalid").detail("That is not an email address"));
    }
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let taken: bool = sqlx::query_scalar("select exists (select 1 from users where email = $1::citext)")
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;
    if taken {
        return Err(ApiError::conflict("email.taken").detail("That email has an account already"));
    }
    let lasts = Duration::days(password::INVITE_DAYS);
    let token = password::create_link(&mut tx, Kind::Invite, Some(&email), None, actor.user_id, now, lasts).await?;
    audit::Entry::new(Some(&actor), "user.invited")
        .data(serde_json::json!({"email": email}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(SignInLink {
            url: password::link_url(&state, Kind::Invite, &token),
            expires_at: now + lasts,
        }),
    ))
}

/// `POST /v1/admin/users/{userId}/password-reset`: a link that sets a new password.
pub async fn password_reset(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(user): Path<Uuid>,
) -> Result<(StatusCode, Json<SignInLink>)> {
    require_site_admin(&actor, "Only site admins can reset passwords")?;
    state.config.local.as_ref().ok_or_else(local_off)?;
    let has: Option<bool> = sqlx::query_scalar("select password_hash is not null from users where id = $1")
        .bind(user)
        .fetch_optional(&state.pool)
        .await?;
    match has {
        None => return Err(ApiError::not_found()),
        Some(false) => {
            return Err(ApiError::rule("password.none").detail("This account signs in through the provider"));
        }
        Some(true) => {}
    }
    let now = state.clock.now();
    let lasts = Duration::hours(password::RESET_HOURS);
    let mut tx = state.pool.begin().await?;
    // a new link ends any earlier one
    sqlx::query("update user_links set used_at = $2 where kind = 'reset' and user_id = $1 and used_at is null")
        .bind(user)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let token = password::create_link(&mut tx, Kind::Reset, None, Some(user), actor.user_id, now, lasts).await?;
    audit::Entry::new(Some(&actor), "user.password_reset_link")
        .target("user", user)
        .ip(ip)
        .record(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(SignInLink {
            url: password::link_url(&state, Kind::Reset, &token),
            expires_at: now + lasts,
        }),
    ))
}
