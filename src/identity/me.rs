//! `/v1/me`: the profile of whoever is calling.
use super::handles;
use super::session::{self, Session};
use crate::api::{Me, MeTheme, MeUpdate};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use uuid::Uuid;

const NO_PROFILE: &str = "The bootstrap admin has no profile";

#[derive(sqlx::FromRow)]
struct User {
    handle: String,
    display_name: String,
    email: Option<String>,
    avatar_url: Option<String>,
    theme: String,
    time_zone: Option<String>,
    password: bool,
}

async fn view(state: &AppState, actor: &Actor, session: Option<&Session>) -> Result<Me> {
    // a token call changes nothing that a CSRF token would protect
    let csrf_token = session
        .filter(|_| actor.token.is_none())
        .map_or_else(String::new, |s| session::csrf_token(s.id));
    let Some(id) = actor.user_id else {
        return Ok(Me {
            id: Uuid::nil(),
            handle: actor.handle.clone(),
            display_name: "Site admin (bootstrap)".into(),
            site_admin: true,
            bootstrap: true,
            csrf_token,
            email: None,
            avatar_url: None,
            theme: None,
            time_zone: None,
            password: None,
        });
    };
    let user: User = sqlx::query_as(
        "select handle::text, display_name, email::text, avatar_url, theme, time_zone, password_hash is not null as password
         from users where id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::auth_required)?;
    Ok(Me {
        id,
        handle: user.handle,
        display_name: user.display_name,
        site_admin: actor.site_admin,
        bootstrap: false,
        csrf_token,
        email: user.email,
        avatar_url: user.avatar_url,
        theme: user.theme.parse::<MeTheme>().ok(),
        time_zone: user.time_zone,
        password: Some(user.password),
    })
}

pub async fn get(State(state): State<AppState>, actor: Actor, session: Option<Extension<Session>>) -> Result<Json<Me>> {
    Ok(Json(view(&state, &actor, session.as_deref()).await?))
}

fn handle_taken() -> ApiError {
    ApiError::conflict("handle.taken").detail("That handle is taken")
}

pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    session: Option<Extension<Session>>,
    StrictJson(change): StrictJson<MeUpdate>,
) -> Result<Json<Me>> {
    let id = actor.user(NO_PROFILE)?;
    let handle = match change.handle {
        Some(h) if !h.eq_ignore_ascii_case(&actor.handle) => {
            let h = h.to_lowercase();
            if !handles::valid(&h) {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
                    .detail("A handle is 2 to 32 lowercase letters, digits, dots, hyphens or underscores")
                    .field("handle", "handle.invalid"));
            }
            Some(h)
        }
        _ => None,
    };
    if let Some(zone) = &change.time_zone
        && zone.parse::<chrono_tz::Tz>().is_err()
    {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
            .detail("Unknown time zone")
            .field("timeZone", "timezone.invalid"));
    }
    let saved = sqlx::query(
        "update users set handle = coalesce($2::citext, handle), theme = coalesce($3, theme),
         time_zone = coalesce($4, time_zone) where id = $1",
    )
    .bind(id)
    .bind(handle)
    .bind(change.theme.map(|t| t.to_string()))
    .bind(change.time_zone)
    .execute(&state.pool)
    .await;
    match saved {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(handle_taken()),
        other => other?,
    };
    Ok(Json(view(&state, &actor, session.as_deref()).await?))
}

pub async fn sign_out_everywhere(
    State(state): State<AppState>,
    actor: Actor,
    session: Option<Extension<Session>>,
) -> Result<Response> {
    actor.require_not_token()?;
    match actor.user_id {
        Some(user) => {
            session::delete_of_user(&state, user).await?;
            audit::Entry::new(Some(&actor), "user.signout_everywhere")
                .record(&state.pool)
                .await?;
        }
        // the bootstrap admin has no user to end the sessions of: only this one ends
        None => {
            if let Some(Extension(s)) = session {
                session::delete(&state, s.id).await?;
            }
        }
    }
    let (name, value) = session::clear_cookie(&state.config);
    Ok((StatusCode::NO_CONTENT, [(name, value)]).into_response())
}

/// `POST /v1/me/password`: checks the current password, sets the new one and ends my other sessions.
pub async fn change_password(
    State(state): State<AppState>,
    actor: Actor,
    session: Option<Extension<Session>>,
    StrictJson(change): StrictJson<crate::api::PasswordChange>,
) -> Result<StatusCode> {
    actor.require_not_token()?;
    let (Some(id), Some(session)) = (actor.user_id, session) else {
        return Err(ApiError::forbidden().detail(NO_PROFILE));
    };
    let hash: Option<String> = sqlx::query_scalar("select password_hash from users where id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if hash.is_none() {
        return Err(ApiError::rule("password.none").detail("This account signs in through the provider"));
    }
    if !super::password::verify(hash, change.current_password).await? {
        return Err(ApiError::rule("password.wrong").detail("The current password is wrong"));
    }
    if let Some(why) = super::password::weakness(&change.new_password) {
        return Err(ApiError::rule("password.weak").detail(why));
    }
    let hash = super::password::hash(change.new_password).await?;
    let mut db = state.pool.acquire().await?;
    super::password::set_password(&mut db, id, &hash, state.clock.now()).await?;
    sqlx::query("delete from sessions where user_id = $1 and id <> $2")
        .bind(id)
        .bind(session.id)
        .execute(&mut *db)
        .await?;
    audit::Entry::new(Some(&actor), "user.password_changed")
        .record(&mut *db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
