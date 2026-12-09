//! A small Meilisearch client over HTTP: indexes, settings, documents, swaps and searches. Writes are tasks; each is
//! waited for, so the indexer moves its cursor only past what Meilisearch has applied.
use crate::platform::config::SearchConfig;
use crate::platform::error::{ApiError, Result};
use axum::http::StatusCode;
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

pub fn unavailable(why: impl std::fmt::Display) -> ApiError {
    tracing::warn!("search: {why}");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search.unavailable").detail("Search is not available; try again")
}

pub struct Meili {
    url: String,
    key: String,
    http: reqwest::Client,
}

/// The settings measured in P0 (#178): references and titles before bodies, typo tolerance kept off numbers.
pub fn settings() -> Value {
    json!({
        "searchableAttributes": ["ref", "title", "body", "extra"],
        "filterableAttributes": ["projectId", "type", "status", "author", "archived", "kind", "number"],
        "rankingRules": ["words", "typo", "proximity", "attributeRank", "sort", "wordPosition", "exactness"],
        "typoTolerance": {"enabled": true, "disableOnNumbers": true},
    })
}

impl Meili {
    pub fn new(c: &SearchConfig) -> std::result::Result<Meili, String> {
        Ok(Meili {
            url: c.url.trim_end_matches('/').to_string(),
            key: c.key.clone(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?,
        })
    }

    /// The status and body of one call.
    pub async fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let mut r = self.http.request(method, format!("{}{path}", self.url));
        if !self.key.is_empty() {
            r = r.bearer_auth(&self.key);
        }
        if let Some(b) = body {
            r = r
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(b.to_string());
        }
        let r = r.send().await.map_err(unavailable)?;
        let status = r.status().as_u16();
        let text = r.text().await.map_err(unavailable)?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// Sends a write and waits until Meilisearch has applied it.
    async fn task(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value> {
        let (status, r) = self.call(method, path, body).await?;
        let Some(uid) = r["taskUid"].as_u64() else {
            return Err(unavailable(format!("{path}: {status} {r}")));
        };
        let mut pause = Duration::from_millis(10);
        for _ in 0..600 {
            let (_, t) = self.call(Method::GET, &format!("/tasks/{uid}"), None).await?;
            match t["status"].as_str() {
                Some("succeeded") => return Ok(t),
                Some("failed") | Some("canceled") => return Err(unavailable(format!("{path}: {}", t["error"]))),
                _ => {}
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(250));
        }
        Err(unavailable(format!("{path}: task {uid} did not finish")))
    }

    pub async fn exists(&self, index: &str) -> Result<bool> {
        let (status, r) = self.call(Method::GET, &format!("/indexes/{index}"), None).await?;
        match status {
            200 => Ok(true),
            404 => Ok(false),
            _ => Err(unavailable(format!("index {index}: {status} {r}"))),
        }
    }

    /// An empty index with the settings; one already there is dropped first.
    pub async fn create(&self, index: &str) -> Result<()> {
        if self.exists(index).await? {
            self.drop(index).await?;
        }
        self.task(Method::POST, "/indexes", Some(&json!({"uid": index, "primaryKey": "id"})))
            .await?;
        self.task(Method::PATCH, &format!("/indexes/{index}/settings"), Some(&settings()))
            .await?;
        Ok(())
    }

    pub async fn drop(&self, index: &str) -> Result<()> {
        self.task(Method::DELETE, &format!("/indexes/{index}"), None).await?;
        Ok(())
    }

    /// Puts `next` where `live` was, and drops what was there; `live` is made first if it is missing.
    pub async fn swap(&self, live: &str, next: &str) -> Result<()> {
        if !self.exists(live).await? {
            self.task(Method::POST, "/indexes", Some(&json!({"uid": live, "primaryKey": "id"})))
                .await?;
        }
        self.task(Method::POST, "/swap-indexes", Some(&json!([{"indexes": [live, next]}])))
            .await?;
        self.drop(next).await
    }

    pub async fn put(&self, index: &str, docs: &[Value]) -> Result<()> {
        if docs.is_empty() {
            return Ok(());
        }
        self.task(
            Method::POST,
            &format!("/indexes/{index}/documents"),
            Some(&Value::from(docs.to_vec())),
        )
        .await?;
        Ok(())
    }

    pub async fn remove(&self, index: &str, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.task(
            Method::POST,
            &format!("/indexes/{index}/documents/delete-batch"),
            Some(&json!(ids)),
        )
        .await?;
        Ok(())
    }

    /// The hits, or none when the index is not there yet.
    pub async fn search(&self, index: &str, query: &Value) -> Result<Vec<Value>> {
        let (status, r) = self
            .call(Method::POST, &format!("/indexes/{index}/search"), Some(query))
            .await?;
        match status {
            200 => Ok(r["hits"].as_array().cloned().unwrap_or_default()),
            404 => Ok(vec![]),
            _ => Err(unavailable(format!("search: {status} {r}"))),
        }
    }
}
