//! Every `/api` request: who is calling, and the CSRF check on cookie calls that change something.
use super::session::{self, Session};
use super::tokens;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

pub async fn guard(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let prefix = format!("{}/api/", state.config.base_path);
    let Some(path) = request.uri().path().strip_prefix(&prefix) else {
        return next.run(request).await;
    };
    let public = matches!(path, "health" | "openapi.json");
    match authenticate(&state, &mut request, public).await {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}

/// Puts the [`Actor`] and, for a cookie call, the [`Session`] on the request.
async fn authenticate(state: &AppState, request: &mut Request, public: bool) -> Result<()> {
    let actor = match bearer(request) {
        Some(secret) => Some(tokens::authenticate(state, &secret).await?),
        None => {
            let session = session::load(state, request.headers()).await?;
            if !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
                let given = request.headers().get(session::CSRF_HEADER).and_then(|v| v.to_str().ok());
                if !session
                    .as_ref()
                    .zip(given)
                    .is_some_and(|(s, token)| session::csrf_matches(s.id, token))
                {
                    return Err(csrf_invalid());
                }
            }
            match session {
                Some(session) => {
                    let actor = session_actor(state, &session).await?;
                    request.extensions_mut().insert(session);
                    actor
                }
                None => None,
            }
        }
    };
    match actor {
        Some(actor) => {
            request.extensions_mut().insert(actor);
            Ok(())
        }
        None if public => Ok(()),
        None => Err(ApiError::auth_required()),
    }
}

pub fn csrf_invalid() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "csrf.invalid")
}

pub fn disabled() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "user.disabled").detail("This account is disabled")
}

fn bearer(request: &Request) -> Option<String> {
    let value = request.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, secret) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| secret.trim().to_string())
}

/// `None` for an anonymous session. A disabled account's session ends at once.
pub async fn session_actor(state: &AppState, session: &Session) -> Result<Option<Actor>> {
    if let Some(id) = session.user_id {
        let user: Option<(String, bool, bool)> =
            sqlx::query_as("select handle::text, is_site_admin, disabled_at is not null from users where id = $1")
                .bind(id)
                .fetch_optional(&state.pool)
                .await?;
        return match user {
            Some((handle, site_admin, false)) => Ok(Some(Actor {
                user_id: Some(id),
                handle,
                site_admin,
                bootstrap: false,
                token: None,
            })),
            _ => {
                session::delete(state, session.id).await?;
                Err(disabled())
            }
        };
    }
    let Some(name) = &session.bootstrap_user else {
        return Ok(None);
    };
    if state.config.bootstrap.as_ref().is_some_and(|b| &b.user == name) {
        Ok(Some(super::bootstrap::actor(name)))
    } else {
        session::delete(state, session.id).await?;
        Ok(None)
    }
}
