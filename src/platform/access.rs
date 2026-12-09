//! Who is calling. Resolved once per request, from the session cookie or a bearer token.
use super::error::{ApiError, Result};
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::request::Parts;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// `None` for the bootstrap admin, which has no user row.
    pub user_id: Option<Uuid>,
    pub handle: String,
    pub site_admin: bool,
    pub bootstrap: bool,
    pub token: Option<TokenScope>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokenScope {
    pub id: Uuid,
    pub name: String,
    pub read_only: bool,
    /// `None` reaches every project the user reaches.
    pub projects: Option<Vec<Uuid>>,
}

impl Actor {
    pub fn token_reaches(&self, project: Uuid) -> bool {
        match &self.token {
            Some(TokenScope {
                projects: Some(list), ..
            }) => list.contains(&project),
            _ => true,
        }
    }

    /// For what only a person in the app may do.
    pub fn require_not_token(&self) -> Result<()> {
        match self.token {
            Some(_) => Err(ApiError::new(StatusCode::FORBIDDEN, "token.scope").detail("API tokens cannot do this; use the app")),
            None => Ok(()),
        }
    }

    /// The user row behind the actor; the bootstrap admin is refused with `why`.
    pub fn user(&self, why: &str) -> Result<Uuid> {
        self.user_id.ok_or_else(|| ApiError::forbidden().detail(why))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Actor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Actor> {
        parts.extensions.get::<Actor>().cloned().ok_or_else(ApiError::auth_required)
    }
}
