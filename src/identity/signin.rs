//! Signing in with the provider, and out again.
use super::session::{self, Session};
use super::{auth, handles};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::config::Oidc;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::platform::web::{self, ClientIp};
use crate::project::members;
use axum::extract::{Query, RawForm, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use uuid::Uuid;

type Params = Query<HashMap<String, String>>;

/// A path of this app, never another site.
pub(super) fn safe_return(value: Option<&String>) -> &str {
    match value {
        Some(v) if v.starts_with('/') && !v.starts_with("//") && !v.contains(['\\', '\r', '\n']) => v,
        _ => "/",
    }
}

fn failure_page(state: &AppState, status: StatusCode, reason: &str) -> Response {
    let why = match reason {
        "domain_not_allowed" => {
            "Your email domain is not allowed to sign in here. Ask an administrator if you think this is wrong."
        }
        "account_disabled" => "Your account is disabled. Ask a site admin to enable it.",
        "not_configured" => "Sign-in is not configured on this server.",
        _ => "The sign-in provider did not answer. Try again in a moment.",
    };
    let body = format!(
        r#"<h1>Could not sign you in</h1><p>{why}</p><p><a class="button" href="{url}/auth/login">Try again</a></p>"#,
        url = web::escape(&state.config.base_url()),
    );
    (status, web::page("Sign-in failed", &body)).into_response()
}

pub async fn error_page(State(state): State<AppState>, Query(query): Params) -> Response {
    let reason = query.get("reason").map_or("provider", String::as_str);
    failure_page(&state, StatusCode::UNAUTHORIZED, reason)
}

/// The session of the request, or a new anonymous one with its cookie.
pub(super) async fn session_for(state: &AppState, headers: &HeaderMap) -> Result<(Session, Option<axum::http::HeaderValue>)> {
    if let Some(session) = session::load(state, headers).await? {
        return Ok((session, None));
    }
    let session = session::create(state, None, None, None).await?;
    let (_, cookie) = session::set_cookie(&state.config, session.id);
    Ok((session, Some(cookie)))
}

pub(super) fn with_cookie(mut response: Response, cookie: Option<axum::http::HeaderValue>) -> Response {
    if let Some(value) = cookie {
        response.headers_mut().insert(axum::http::header::SET_COOKIE, value);
    }
    response
}

/// Straight to the provider: `/auth/sso`, and `/auth/login` when there are no password accounts.
pub async fn login(State(state): State<AppState>, Query(query): Params, headers: HeaderMap) -> Result<Response> {
    let Some(oidc) = &state.config.oidc else {
        return Ok(failure_page(&state, StatusCode::SERVICE_UNAVAILABLE, "not_configured"));
    };
    if let Err(e) = state.identity.provider.metadata(oidc).await {
        tracing::warn!("{e}");
        return Ok(failure_page(&state, StatusCode::SERVICE_UNAVAILABLE, "provider"));
    }
    let (session, cookie) = session_for(&state, &headers).await?;
    sqlx::query("update sessions set return_to = $2 where id = $1")
        .bind(session.id)
        .bind(safe_return(query.get("return")))
        .execute(&state.pool)
        .await?;
    let to = format!("{}/oauth2/authorization/oidc", state.config.base_url());
    Ok(with_cookie(web::found(&to), cookie))
}

pub async fn authorize(State(state): State<AppState>, headers: HeaderMap) -> Result<Response> {
    let Some(oidc) = &state.config.oidc else {
        return Ok(failure_page(&state, StatusCode::SERVICE_UNAVAILABLE, "not_configured"));
    };
    let authorization = match state.identity.provider.authorization(&state.config, oidc).await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("{e}");
            return Ok(failure_page(&state, StatusCode::SERVICE_UNAVAILABLE, "provider"));
        }
    };
    let (session, cookie) = session_for(&state, &headers).await?;
    sqlx::query("update sessions set oidc_state = $2, oidc_nonce = $3, oidc_verifier = $4 where id = $1")
        .bind(session.id)
        .bind(&authorization.state)
        .bind(&authorization.nonce)
        .bind(&authorization.verifier)
        .execute(&state.pool)
        .await?;
    Ok(with_cookie(web::found(&authorization.url), cookie))
}

pub async fn callback(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Query(query): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let url = state.config.base_url();
    let session = session::load(&state, &headers).await?;
    match complete(&state, session.as_ref(), &query, ip).await? {
        Ok(signed_in) => {
            let return_to = safe_return(session.as_ref().and_then(|s| s.return_to.as_ref()));
            let (_, cookie) = session::set_cookie(&state.config, signed_in);
            Ok(with_cookie(web::found(&format!("{url}{return_to}")), Some(cookie)))
        }
        Err(reason) => {
            audit::Entry::new(None, "user.signin_failed")
                .data(json!({"reason": reason}))
                .ip(ip)
                .record(&state.pool)
                .await?;
            Ok(web::found(&format!("{url}/auth/error?reason={reason}")))
        }
    }
}

/// The new session of a good sign-in, or the reason it was refused.
async fn complete(
    state: &AppState,
    session: Option<&Session>,
    query: &HashMap<String, String>,
    ip: IpAddr,
) -> Result<std::result::Result<Uuid, &'static str>> {
    let (Some(oidc), Some(session)) = (&state.config.oidc, session) else {
        return Ok(Err("provider"));
    };
    let (Some(expected), Some(nonce), Some(verifier)) = (&session.oidc_state, &session.oidc_nonce, &session.oidc_verifier) else {
        return Ok(Err("provider"));
    };
    let Some(code) = query.get("code").filter(|_| query.get("state") == Some(expected)) else {
        return Ok(Err("provider"));
    };
    let identified = state
        .identity
        .provider
        .identify(&state.config, oidc, code.clone(), nonce.clone(), verifier.clone())
        .await;
    let identified = match identified {
        Ok(i) => i,
        Err(e) => {
            tracing::warn!("{e}");
            return Ok(Err("provider"));
        }
    };
    let person = match person(oidc, &identified.claims) {
        Ok(p) => p,
        Err(reason) => return Ok(Err(reason)),
    };
    let Some(actor) = provision(state, oidc, &person).await? else {
        return Ok(Err("account_disabled"));
    };
    if let Some(email) = &person.email {
        members::accept_invites(state, &actor, email).await?;
    }
    // a new session id, so one planted before sign-in is worth nothing
    session::delete(state, session.id).await?;
    let new = session::create(state, actor.user_id, None, Some(&identified.id_token)).await?;
    audit::Entry::new(Some(&actor), "user.signin")
        .ip(ip)
        .record(&state.pool)
        .await?;
    Ok(Ok(new.id))
}

#[derive(Debug, PartialEq)]
struct Person {
    subject: String,
    email: Option<String>,
    name: Option<String>,
    avatar: Option<String>,
}

fn person(oidc: &Oidc, claims: &Map<String, Value>) -> std::result::Result<Person, &'static str> {
    let text = |name: &str| {
        claims
            .get(name)
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
    };
    let subject = text(&oidc.claim_subject).ok_or("provider")?;
    let email = text(&oidc.claim_email);
    let domain = email
        .as_deref()
        .and_then(|e| e.rsplit_once('@'))
        .map(|(_, d)| d.to_lowercase());
    if !oidc.allowed_domains.is_empty() && !domain.is_some_and(|d| oidc.allowed_domains.contains(&d)) {
        return Err("domain_not_allowed");
    }
    Ok(Person {
        subject,
        email,
        name: text(&oidc.claim_name),
        avatar: text(&oidc.claim_avatar),
    })
}

/// Finds or creates the user of this issuer and subject; `None` when the account is disabled.
async fn provision(state: &AppState, oidc: &Oidc, person: &Person) -> Result<Option<Actor>> {
    let found: Option<(Uuid, bool)> =
        sqlx::query_as("select id, disabled_at is not null from users where oidc_issuer = $1 and oidc_subject = $2")
            .bind(&oidc.issuer)
            .bind(&person.subject)
            .fetch_optional(&state.pool)
            .await?;
    let id = match found {
        Some((_, true)) => return Ok(None),
        Some((id, false)) => id,
        None => insert(state, oidc, person).await?,
    };
    let (handle, site_admin): (String, bool) = sqlx::query_as(
        "update users set display_name = coalesce($2, display_name), email = $3, avatar_url = $4, last_login_at = $5
         where id = $1 returning handle::text, is_site_admin",
    )
    .bind(id)
    .bind(&person.name)
    .bind(&person.email)
    .bind(&person.avatar)
    .bind(state.clock.now())
    .fetch_one(&state.pool)
    .await?;
    Ok(Some(Actor {
        user_id: Some(id),
        handle,
        site_admin,
        bootstrap: false,
        token: None,
    }))
}

async fn insert(state: &AppState, oidc: &Oidc, person: &Person) -> Result<Uuid> {
    let base = handles::base(person.email.as_deref(), person.name.as_deref());
    for n in 1..1000 {
        let handle = handles::with_suffix(&base, n);
        let id: Option<Uuid> = sqlx::query_scalar(
            "insert into users (oidc_issuer, oidc_subject, display_name, handle, created_at)
             values ($1, $2, $3, $3::citext, $4) on conflict (handle) do nothing returning id",
        )
        .bind(&oidc.issuer)
        .bind(&person.subject)
        .bind(&handle)
        .bind(state.clock.now())
        .fetch_optional(&state.pool)
        .await?;
        if let Some(id) = id {
            return Ok(id);
        }
    }
    Err(ApiError::server(format!("no free handle for {base}")))
}

pub async fn logout(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawForm(form): RawForm,
) -> Result<Response> {
    let fields: HashMap<String, String> = serde_urlencoded::from_bytes(&form).unwrap_or_default();
    let given = headers
        .get(session::CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .or_else(|| fields.get("_csrf").map(String::as_str))
        .unwrap_or("");
    let session = session::load(&state, &headers)
        .await?
        .filter(|s| session::csrf_matches(s.id, given))
        .ok_or_else(auth::csrf_invalid)?;
    if let Ok(Some(actor)) = auth::session_actor(&state, &session).await {
        audit::Entry::new(Some(&actor), "user.signout")
            .ip(ip)
            .record(&state.pool)
            .await?;
    }
    session::delete(&state, session.id).await?;
    let mut to = format!("{}/", state.config.base_url());
    if let (Some(oidc), Some(id_token)) = (&state.config.oidc, &session.id_token)
        && let Some(url) = state.identity.provider.end_session_url(&state.config, oidc, id_token).await
    {
        to = url;
    }
    let (_, cookie) = session::clear_cookie(&state.config);
    Ok(with_cookie(web::found(&to), Some(cookie)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::config::Config;

    #[test]
    fn returns_only_into_the_app() {
        let of = |v: &str| safe_return(Some(&v.to_string())).to_string();
        assert_eq!(of("/alpha/wiki?x=1"), "/alpha/wiki?x=1");
        for bad in ["//evil.test", "https://evil.test", "/a\\b", "/a\r\nb", ""] {
            assert_eq!(of(bad), "/");
        }
    }

    #[test]
    fn claims_are_mapped_and_domains_checked() {
        let config = Config::from_env(|n| match n {
            "ROX_OIDC_ISSUER" => Some("http://idp".into()),
            "ROX_OIDC_ALLOWED_DOMAINS" => Some("Example.test".into()),
            "ROX_OIDC_CLAIM_NAME" => Some("full".into()),
            _ => None,
        })
        .unwrap();
        let oidc = config.oidc.as_ref().unwrap();
        let of = |v: Value| person(oidc, v.as_object().unwrap());
        let ok = of(json!({"sub": "1", "email": "a@EXAMPLE.test", "full": "A", "picture": " "})).unwrap();
        assert_eq!(ok.name.as_deref(), Some("A"));
        assert_eq!(ok.avatar, None);
        assert_eq!(of(json!({"sub": "1", "email": "a@other.test"})), Err("domain_not_allowed"));
        assert_eq!(of(json!({"sub": "1"})), Err("domain_not_allowed"));
        assert_eq!(of(json!({"sub": " ", "email": "a@example.test"})), Err("provider"));
    }
}
