//! The built frontend, served under the base path. A path with no file extension that is not one of the server's own
//! is a page of the app, so deep links and reloads work. Nothing outside the base is answered.
//!
//! The build uses relative URLs, so one image serves any base path: each page gets `<base href="{base}/">`, and the
//! browser resolves the build's files and the app's own links against it.
use super::error::ApiError;
use super::state::AppState;
use super::web;
use crate::{identity, project, wiki};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use std::path::Path;
use tower::ServiceExt;
use tower_http::services::ServeDir;

/// Paths the server owns, even when nothing answers them.
const SERVER: [&str; 8] = ["api", "assets", "auth", "oauth2", "login", "logout", "error", "admin/login"];

/// Refuses to start without a frontend build when one is required (the image requires it).
pub fn check(dir: &str, required: bool) -> Result<(), String> {
    let found =
        !dir.is_empty() && Path::new(dir).join("build-info.json").is_file() && Path::new(dir).join("index.html").is_file();
    match (found, required) {
        (true, _) => Ok(()),
        (false, true) => Err(format!(
            "there is no frontend build in '{dir}' (build-info.json and index.html)"
        )),
        (false, false) => {
            tracing::warn!("no frontend build found; only the API is served");
            Ok(())
        }
    }
}

/// The page with `<base href>` for this base path: right after `<head>`, or first when the page has none.
pub fn with_base(index: &str, base_path: &str) -> String {
    let tag = format!("<base href=\"{base_path}/\">");
    match index.find("<head>") {
        Some(at) => {
            let at = at + "<head>".len();
            format!("{}{tag}{}", &index[..at], &index[at..])
        }
        None => format!("{tag}{index}"),
    }
}

/// A page of the app, which the browser routes itself.
fn is_page(path: &str) -> bool {
    let path = path.trim_start_matches('/');
    let own = SERVER.iter().any(|p| {
        path.strip_prefix(p)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    !own && !path.rsplit('/').next().unwrap_or("").contains('.')
}

/// Whatever no route answers.
pub async fn serve(State(state): State<AppState>, request: Request) -> Response {
    let base = &state.config.base_path;
    let Some(path) = request.uri().path().strip_prefix(base.as_str()).map(str::to_string) else {
        return ApiError::not_found().into_response();
    };
    let dir = &state.config.static_dir;
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    // `/pmax` begins with `/pma` but is outside it
    if !(path.is_empty() || path.starts_with('/')) || !reads || dir.is_empty() {
        return ApiError::not_found().into_response();
    }
    if path.is_empty() {
        return web::found(&format!("{base}/"));
    }
    if path == "/" || path == "/index.html" || is_page(&path) {
        if let Some(location) = moved(
            &state,
            request.headers().clone(),
            request.uri().query().map(str::to_string),
            &path,
        )
        .await
        {
            return (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, location)]).into_response();
        }
        return match tokio::fs::read_to_string(Path::new(dir).join("index.html")).await {
            Ok(index) => Html(with_base(&index, base)).into_response(),
            Err(_) => ApiError::not_found().into_response(),
        };
    }
    // a file of the build: the path from here, so ServeDir cannot see the base
    let mut inner = Request::new(axum::body::Body::empty());
    *inner.method_mut() = request.method().clone();
    *inner.headers_mut() = request.headers().clone();
    match path.parse() {
        Ok(uri) => *inner.uri_mut() = uri,
        Err(_) => return ApiError::not_found().into_response(),
    }
    match ServeDir::new(dir)
        .append_index_html_on_directories(false)
        .oneshot(inner)
        .await
    {
        Ok(response) if response.status() != StatusCode::NOT_FOUND => response.into_response(),
        _ => ApiError::not_found().into_response(),
    }
}

/// A page under an old project key, or a doc page under an old slug, lives at the new address, for a signed-in reader
/// who may see it.
async fn moved(state: &AppState, headers: HeaderMap, query: Option<String>, path: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    let (key, rest) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if key.is_empty() || key == "index.html" {
        return None;
    }
    let session = identity::session::load(state, &headers).await.ok()??;
    let actor = identity::auth::session_actor(state, &session).await.ok()??;
    let query = query.map(|q| format!("?{q}")).unwrap_or_default();
    let base = state.config.base_url();
    if let Some(new) = project::keys::successor(state, &actor, key).await {
        return Some(format!("{base}/{new}{rest}{query}"));
    }
    let slug = rest.strip_prefix("/wiki/").filter(|s| !s.is_empty() && !s.contains('/'))?;
    let new = wiki::successor(state, &actor, key, slug).await?;
    Some(format!("{base}/{key}/wiki/{new}{query}"))
}

/// Security headers: no sniffing, no framing, and no caching unless a response says otherwise.
pub async fn protect(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache, no-store, max-age=0, must-revalidate"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_gets_its_base() {
        let page = "<!doctype html><html><head><title>x</title></head></html>";
        assert_eq!(
            with_base(page, "/pma"),
            "<!doctype html><html><head><base href=\"/pma/\"><title>x</title></head></html>"
        );
        assert_eq!(with_base("<title>x</title>", ""), "<base href=\"/\"><title>x</title>");
    }

    #[test]
    fn what_is_a_page_of_the_app() {
        for page in [
            "/alpha",
            "/alpha/wiki/some-doc",
            "/profile",
            "/apiary",
            "/admin/users",
            "/x.y/z",
        ] {
            assert!(is_page(page), "{page}");
        }
        for own in [
            "/api",
            "/api/v1/me",
            "/assets/x",
            "/auth/login",
            "/admin/login",
            "/logout",
            "/favicon.ico",
            "/a/b.js",
        ] {
            assert!(!is_page(own), "{own}");
        }
    }
}
