//! Every API error is `application/problem+json` with a stable code. Handlers return [`ApiError`] from any depth;
//! [`render`] writes the body, because only it knows the public address that goes into `type`.
use crate::api::{Problem, ProblemErrorsItem};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

const CONTRACT: &str = "The request does not match the API contract";

#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub detail: Option<String>,
    /// (field, code)
    pub errors: Vec<(String, String)>,
    /// Seconds, sent as `Retry-After`.
    pub retry_after: Option<u64>,
}

pub type Result<T> = std::result::Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str) -> ApiError {
        ApiError {
            status,
            code,
            detail: None,
            errors: Vec::new(),
            retry_after: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> ApiError {
        self.detail = Some(detail.into());
        self
    }

    pub fn field(mut self, field: impl Into<String>, code: impl Into<String>) -> ApiError {
        self.errors.push((field.into(), code.into()));
        self
    }

    pub fn not_found() -> ApiError {
        ApiError::new(StatusCode::NOT_FOUND, "not_found")
    }

    pub fn auth_required() -> ApiError {
        ApiError::new(StatusCode::UNAUTHORIZED, "auth.required")
    }

    pub fn forbidden() -> ApiError {
        ApiError::new(StatusCode::FORBIDDEN, "role.forbidden")
    }

    pub fn conflict(code: &'static str) -> ApiError {
        ApiError::new(StatusCode::CONFLICT, code)
    }

    /// A well-formed request that a business rule refuses.
    pub fn rule(code: &'static str) -> ApiError {
        ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code)
    }

    /// One field that breaks its limit: `validation.<limit>`.
    pub fn invalid_field(field: &str, limit: &str) -> ApiError {
        ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid").field(field, format!("validation.{limit}"))
    }

    /// A body or parameter that does not parse as the contract says.
    pub fn contract() -> ApiError {
        ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid").detail(CONTRACT)
    }

    pub fn server(cause: impl std::fmt::Display) -> ApiError {
        tracing::error!("unhandled error: {cause}");
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "server.error")
    }

    /// The body, with `base_url` the public origin and base path.
    pub fn problem(&self, base_url: &str) -> Problem {
        let title = match self.code {
            "auth.required" => "Sign in first",
            "role.forbidden" => "Your role does not allow this",
            "not_found" => "Not found",
            "validation.invalid" => "Some fields are not valid",
            "csrf.invalid" => "The page is out of date; reload and try again",
            "rate.limited" => "Too many calls; wait and try again",
            "server.error" => "Something went wrong on our side",
            _ => self.status.canonical_reason().unwrap_or("Error"),
        };
        Problem {
            type_: format!("{base_url}/errors/{}", self.code),
            title: title.into(),
            status: i64::from(self.status.as_u16()),
            code: self.code.into(),
            detail: self.detail.clone().filter(|d| d != self.code),
            errors: self
                .errors
                .iter()
                .map(|(field, code)| ProblemErrorsItem {
                    field: field.clone(),
                    code: code.clone(),
                })
                .collect(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = self.status.into_response();
        response.extensions_mut().insert(self);
        response
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> ApiError {
        // the database's own guard, for a change that slipped past the check in the handler
        match e.as_database_error() {
            Some(db) if db.message().starts_with("owner.last") => {
                ApiError::rule("owner.last").detail("A project needs at least one Owner")
            }
            _ => ApiError::server(e),
        }
    }
}

/// Writes problem bodies, including for the framework's own refusals (no such route, bad parameter, panic).
pub async fn render(State(base_url): State<Arc<str>>, request: Request, next: Next) -> Response {
    let accept = request
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let response = next.run(request).await;
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let status = response.status();
    if let Some(error) = response.extensions().get::<ApiError>() {
        return write(error, &base_url, response.headers());
    }
    if (status.is_client_error() || status.is_server_error())
        && (content_type.is_empty() || content_type.starts_with("text/plain"))
    {
        let error = match status {
            StatusCode::BAD_REQUEST => ApiError::contract(),
            StatusCode::NOT_FOUND => ApiError::not_found(),
            StatusCode::METHOD_NOT_ALLOWED => ApiError::new(status, "method.not_allowed"),
            StatusCode::PAYLOAD_TOO_LARGE => ApiError::new(status, "file.too_large"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => ApiError::new(status, "media.unsupported").detail("Send application/json"),
            s if s.is_server_error() => ApiError::new(s, "server.error"),
            s => ApiError::new(s, "validation.invalid").detail(CONTRACT),
        };
        return write(&error, &base_url, response.headers());
    }
    if content_type.starts_with("application/json") && accept.is_some_and(|a| !takes_json(&a)) {
        let error = ApiError::new(StatusCode::NOT_ACCEPTABLE, "media.not_acceptable")
            .detail("Accept application/json or application/problem+json");
        return write(&error, &base_url, &HeaderMap::new());
    }
    response
}

fn takes_json(accept: &str) -> bool {
    accept.split(',').any(|part| {
        let media = part.split(';').next().unwrap_or("").trim();
        matches!(
            media,
            "" | "*/*" | "application/*" | "application/json" | "application/problem+json"
        )
    })
}

fn write(error: &ApiError, base_url: &str, headers: &HeaderMap) -> Response {
    let body = serde_json::to_vec(&error.problem(base_url)).expect("a problem is serializable");
    let mut response = (error.status, body).into_response();
    for (name, value) in headers {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            response.headers_mut().append(name, value.clone());
        }
    }
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
    if let Some(seconds) = error.retry_after {
        response.headers_mut().insert(header::RETRY_AFTER, seconds.into());
    }
    response
}
