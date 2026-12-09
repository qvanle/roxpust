//! Request logging and metrics, and the management routes that the ingress never serves.
use super::config::Cidr;
use super::logging::REQUEST_ID;
use super::state::AppState;
use axum::extract::{ConnectInfo, FromRequestParts, MatchedPath, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use serde_json::json;
use sqlx::PgPool;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

const REQUEST_ID_HEADER: &str = "x-request-id";

/// The caller's address. `X-Forwarded-For` counts only when a trusted proxy sent it.
pub struct ClientIp(pub IpAddr);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map_or(IpAddr::from(Ipv4Addr::LOCALHOST), |c| c.0.ip());
        let forwarded = parts
            .headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(",");
        Ok(ClientIp(client_ip(peer, &forwarded, &state.config.trusted_proxies)))
    }
}

/// The last address in the chain that no trusted proxy has.
fn client_ip(peer: IpAddr, forwarded: &str, trusted: &[Cidr]) -> IpAddr {
    let mut address = peer;
    for hop in forwarded.rsplit(',') {
        match hop.trim().parse() {
            Ok(next) if trusted.iter().any(|c| c.contains(address)) => address = next,
            _ => break,
        }
    }
    address
}

/// A 302.
pub fn found(location: &str) -> Response {
    (StatusCode::FOUND, [(header::LOCATION, location.to_string())]).into_response()
}

/// A page of the server's own, for what happens before the app can load.
pub fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} · Roxpust</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:22rem;margin:15vh auto;padding:0 1rem}}label{{display:block;margin-top:1rem}}input{{width:100%;box-sizing:border-box;padding:.5rem}}button,.button{{display:inline-block;margin-top:1rem;padding:.5rem 1rem}}.error{{color:#b00020}}</style></head><body>{body}</body></html>"#
    ))
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn install_metrics() -> Result<PrometheusHandle, String> {
    PrometheusBuilder::new()
        .install_recorder()
        .map_err(|e| format!("cannot set up metrics: {e}"))
}

#[derive(Clone)]
struct Management {
    pool: PgPool,
    metrics: PrometheusHandle,
}

pub fn management_router(pool: PgPool, metrics: PrometheusHandle) -> Router {
    Router::new()
        .route("/api/actuator/health/liveness", get(up))
        .route("/api/actuator/health/readiness", get(readiness))
        .route("/api/actuator/prometheus", get(prometheus))
        .with_state(Management { pool, metrics })
}

async fn up() -> Json<serde_json::Value> {
    Json(json!({"status": "up"}))
}

async fn readiness(State(m): State<Management>) -> Response {
    let ping = sqlx::query("select 1").execute(&m.pool);
    match tokio::time::timeout(Duration::from_secs(2), ping).await {
        Ok(Ok(_)) => up().await.into_response(),
        _ => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"status": "down"}))).into_response(),
    }
}

async fn prometheus(State(m): State<Management>) -> String {
    let idle = m.pool.num_idle() as f64;
    metrics::gauge!("db_pool_connections").set(f64::from(m.pool.size()));
    metrics::gauge!("db_pool_connections_idle").set(idle);
    if let Some(bytes) = resident_bytes() {
        metrics::gauge!("process_resident_memory_bytes").set(bytes);
    }
    m.metrics.run_upkeep();
    m.metrics.render()
}

/// Linux only; elsewhere the figure is left out.
fn resident_bytes() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    Some(line.split_whitespace().next()?.parse::<f64>().ok()? * 1024.0)
}

/// Request ID (keep a safe X-Request-Id, else make one, and echo it), count, duration and one log line.
pub async fn observe(request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| safe_id(v))
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string);
    let method = request.method().to_string();
    // the route pattern, never the raw path: paths would make a metric series each
    let uri = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("UNKNOWN", MatchedPath::as_str)
        .to_string();
    let path = request.uri().path().to_string();
    REQUEST_ID
        .scope(id.clone(), async move {
            let start = Instant::now();
            let mut response = next.run(request).await;
            let status = response.status().as_u16();
            let labels = [("method", method.clone()), ("uri", uri), ("status", status.to_string())];
            metrics::histogram!("http_server_requests_seconds", &labels).record(start.elapsed().as_secs_f64());
            tracing::info!(status, "{method} {path}");
            if let Ok(value) = HeaderValue::from_str(&id) {
                response.headers_mut().insert(REQUEST_ID_HEADER, value);
            }
            response
        })
        .await
}

fn safe_id(v: &str) -> bool {
    (8..=64).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_addresses_count_only_from_trusted_proxies() {
        let ip = |a: &str| a.parse::<IpAddr>().unwrap();
        let trusted = [Cidr::parse("10.0.0.1").unwrap()];
        assert_eq!(client_ip(ip("9.9.9.9"), "1.1.1.1", &trusted), ip("9.9.9.9"));
        assert_eq!(client_ip(ip("10.0.0.1"), "1.1.1.1", &trusted), ip("1.1.1.1"));
        // the client's own claim, left of what the proxy saw, is not believed
        assert_eq!(client_ip(ip("10.0.0.1"), "6.6.6.6, 1.1.1.1", &trusted), ip("1.1.1.1"));
        assert_eq!(client_ip(ip("10.0.0.1"), "junk", &trusted), ip("10.0.0.1"));
    }
}
