//! Request bodies and versions, refused the way the contract says.
use super::error::{ApiError, Result};
use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::de::DeserializeOwned;

/// A JSON body: unknown fields are 422, a missing required field is 400 naming it.
pub struct StrictJson<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for StrictJson<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let json = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::trim)
            .is_some_and(|m| m == "application/json" || (m.starts_with("application/") && m.ends_with("+json")));
        if !json {
            return Err(ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "media.unsupported").detail("Send application/json"));
        }
        let bytes = Bytes::from_request(request, state).await.map_err(|e| match e.status() {
            StatusCode::PAYLOAD_TOO_LARGE => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "file.too_large"),
            _ => ApiError::contract(),
        })?;
        parse(&bytes).map(StrictJson)
    }
}

pub fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| {
        let message = e.to_string();
        let named = |prefix: &str| message.strip_prefix(prefix).and_then(|rest| rest.split('`').next());
        if let Some(field) = named("unknown field `") {
            ApiError::rule("validation.unknown_field")
                .detail(format!("Unknown field {field}"))
                .field(field, "validation.unknown_field")
        } else if let Some(field) = named("missing field `") {
            ApiError::invalid_field(field, "notnull")
        } else {
            ApiError::contract()
        }
    })
}

/// `If-Match` is optional on entity writes. A value that is not a version cannot be current, so it is 409.
pub fn if_match(headers: &HeaderMap) -> Result<Option<i64>> {
    let Some(value) = headers.get(header::IF_MATCH) else {
        return Ok(None);
    };
    let text = value.to_str().unwrap_or("?").replace("W/", "").replace('"', "");
    match text.trim() {
        "" => Ok(None),
        version => version.parse().map(Some).map_err(|_| stale()),
    }
}

pub fn stale() -> ApiError {
    ApiError::conflict("version.conflict").detail("It was changed by someone else; read it again")
}

/// The `ETag` of an entity: its quoted version.
pub fn etag(version: i64) -> (header::HeaderName, HeaderValue) {
    (
        header::ETAG,
        HeaderValue::from_str(&format!("\"{version}\"")).expect("digits"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ProjectCreate;

    #[test]
    fn body_refusals_name_the_field() {
        let unknown = parse::<ProjectCreate>(br#"{"name":"a","key":"b","x":1}"#).unwrap_err();
        assert_eq!((unknown.status.as_u16(), unknown.code), (422, "validation.unknown_field"));
        assert_eq!(unknown.errors, [("x".to_string(), "validation.unknown_field".to_string())]);
        let missing = parse::<ProjectCreate>(br#"{"name":"a"}"#).unwrap_err();
        assert_eq!(missing.errors, [("key".to_string(), "validation.notnull".to_string())]);
        let broken = parse::<ProjectCreate>(b"{").unwrap_err();
        assert_eq!((broken.status.as_u16(), broken.code), (400, "validation.invalid"));
    }

    #[test]
    fn if_match_reads_quoted_and_weak_versions() {
        let of = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::IF_MATCH, v.parse().unwrap());
            if_match(&h)
        };
        assert_eq!(if_match(&HeaderMap::new()).unwrap(), None);
        assert_eq!(of("\"7\"").unwrap(), Some(7));
        assert_eq!(of("W/\"7\"").unwrap(), Some(7));
        assert_eq!(of("7").unwrap(), Some(7));
        assert_eq!(of("\"abc\"").unwrap_err().code, "version.conflict");
    }
}
