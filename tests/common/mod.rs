//! Shared by the integration tests.
#![allow(dead_code)]
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request};
use axum::response::Response;
use roxpust::app;
use roxpust::identity::session;
use roxpust::platform::config::Config;
use roxpust::platform::db;
use roxpust::platform::state::AppState;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;
use uuid::Uuid;

pub fn spec() -> &'static Value {
    static SPEC: OnceLock<Value> = OnceLock::new();
    SPEC.get_or_init(|| serde_yaml::from_str(include_str!("../../api/openapi.yaml")).unwrap())
}

/// Fails unless `body` matches `components.schemas.<name>` of the contract.
pub fn assert_schema(name: &str, body: &Value) {
    assert!(spec()["components"]["schemas"][name].is_object(), "no schema {name}");
    let schema = json!({"$ref": format!("#/components/schemas/{name}"), "components": spec()["components"]});
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(body)
        .map(|e| format!("{} at {}", e, e.instance_path))
        .collect();
    assert!(errors.is_empty(), "{name}: {errors:?} in {body}");
}

/// The tests serve the app under /pma unless they set ROX_BASE_PATH: it proves a sub-path works. Password accounts
/// are off unless a test sets ROX_AUTH_LOCAL, as on the e2e stack, which signs in through its provider.
pub fn config(vars: &[(&str, &str)]) -> Config {
    Config::from_env(|name| {
        vars.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_string())
            .or(match name {
                "ROX_BASE_PATH" => Some("/pma".to_string()),
                "ROX_AUTH_LOCAL" => Some("false".to_string()),
                _ => None,
            })
    })
    .unwrap()
}

/// A state whose database cannot be reached, for tests that need none.
pub fn offline(vars: &[(&str, &str)]) -> AppState {
    let pool = db::pool_options()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgresql://nobody:nothing@127.0.0.1:1/none")
        .unwrap();
    state(pool, vars)
}

pub fn state(pool: PgPool, vars: &[(&str, &str)]) -> AppState {
    AppState::new(pool, config(vars))
}

pub fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

pub async fn body(response: Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Checks status, media type, code and the problem schema; returns the body.
pub async fn problem(response: Response, status: u16, code: &str) -> Value {
    assert_eq!(response.status().as_u16(), status);
    assert_eq!(response.headers()["content-type"], "application/problem+json");
    let body = body(response).await;
    assert_eq!(body["code"], code, "{body}");
    assert_schema("Problem", &body);
    body
}

pub struct Reply {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
    pub text: String,
    /// The body's bytes, for files.
    pub raw: Vec<u8>,
}

pub struct World {
    pub state: AppState,
    pub app: Router,
}

/// A signed-in browser, or a script with a token.
#[derive(Clone, Default)]
pub struct Caller {
    pub cookie: Option<String>,
    pub csrf: Option<String>,
    pub bearer: Option<String>,
}

impl World {
    pub fn new(pool: PgPool, vars: &[(&str, &str)]) -> World {
        let state = state(pool, vars);
        World {
            app: app::router(state.clone()),
            state,
        }
    }

    pub async fn user(&self, handle: &str, site_admin: bool) -> Uuid {
        sqlx::query_scalar(
            "insert into users (handle, display_name, is_site_admin) values ($1::citext, initcap($1), $2) returning id",
        )
        .bind(handle)
        .bind(site_admin)
        .fetch_one(&self.state.pool)
        .await
        .unwrap()
    }

    pub async fn browser(&self, user: Uuid) -> Caller {
        let s = session::create(&self.state, Some(user), None, None).await.unwrap();
        self.caller(s.id)
    }

    pub async fn send(&self, who: &Caller, method: Method, path: &str, content_type: &str, body: String) -> Reply {
        let request = Request::builder().method(method).uri(format!("/pma{path}"));
        self.dispatch(who, request, content_type, body.into_bytes()).await
    }

    /// A call with a body of bytes, as an upload.
    pub async fn send_bytes(&self, who: &Caller, method: Method, path: &str, content_type: &str, body: Vec<u8>) -> Reply {
        let request = Request::builder().method(method).uri(format!("/pma{path}"));
        self.dispatch(who, request, content_type, body).await
    }

    /// A call with one more header.
    pub async fn send_with(&self, who: &Caller, method: Method, path: &str, header: (&str, &str), body: Value) -> Reply {
        let request = Request::builder()
            .method(method)
            .uri(format!("/pma{path}"))
            .header(header.0, header.1);
        self.dispatch(who, request, "application/json", body.to_string().into_bytes())
            .await
    }

    /// A call with any headers and any media type.
    pub async fn send_headers(
        &self,
        who: &Caller,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        content_type: &str,
        body: String,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(format!("/pma{path}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.dispatch(who, request, content_type, body.into_bytes()).await
    }

    /// The bootstrap admin's browser.
    pub async fn bootstrap(&self, name: &str) -> Caller {
        let s = session::create(&self.state, None, Some(name), None).await.unwrap();
        self.caller(s.id)
    }

    fn caller(&self, session_id: Uuid) -> Caller {
        let (_, cookie) = session::set_cookie(&self.state.config, session_id);
        Caller {
            cookie: Some(cookie.to_str().unwrap().split(';').next().unwrap().to_string()),
            csrf: Some(session::csrf_token(session_id)),
            bearer: None,
        }
    }

    async fn dispatch(
        &self,
        who: &Caller,
        mut request: axum::http::request::Builder,
        content_type: &str,
        body: Vec<u8>,
    ) -> Reply {
        if let Some(c) = &who.cookie {
            request = request.header("cookie", c);
        }
        if let Some(t) = &who.csrf {
            request = request.header("x-csrf-token", t);
        }
        if let Some(t) = &who.bearer {
            request = request.header("authorization", format!("Bearer {t}"));
        }
        if !body.is_empty() {
            request = request.header("content-type", content_type);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let raw = to_bytes(body, 64 << 20).await.unwrap().to_vec();
        let text = String::from_utf8_lossy(&raw).into_owned();
        Reply {
            raw,
            status: parts.status.as_u16(),
            headers: parts.headers,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
            text,
        }
    }

    pub async fn get(&self, who: &Caller, path: &str) -> Reply {
        self.send(who, Method::GET, path, "", String::new()).await
    }

    pub async fn call(&self, who: &Caller, method: Method, path: &str, body: Value) -> Reply {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        self.send(who, method, path, "application/json", body).await
    }

    /// A token made in the app, as a script would use it.
    pub async fn token(&self, who: &Caller, body: Value) -> (Caller, Value) {
        let made = self.call(who, Method::POST, "/api/v1/me/tokens", body).await;
        assert_eq!(made.status, 201, "{}", made.body);
        assert_schema("TokenCreated", &made.body);
        assert_eq!(
            made.headers["location"],
            format!("tokens/{}", made.body["token"]["id"].as_str().unwrap())
        );
        let caller = Caller {
            bearer: Some(made.body["secret"].as_str().unwrap().into()),
            ..Caller::default()
        };
        (caller, made.body)
    }

    pub async fn actions(&self) -> Vec<String> {
        sqlx::query_scalar("select action from audit_log order by id")
            .fetch_all(&self.state.pool)
            .await
            .unwrap()
    }
}

#[track_caller]
pub fn expect(reply: &Reply, status: u16, code: &str) {
    assert_eq!(
        (reply.status, reply.body["code"].as_str()),
        (status, Some(code)),
        "{}",
        reply.body
    );
    assert_schema("Problem", &reply.body);
}
