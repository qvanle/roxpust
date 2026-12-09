//! Private object storage: R2 in production, MinIO on a local stack, both spoken to as S3 in path style. Browsers get
//! URLs signed for the public endpoint; the app's own requests are signed for the internal one. The bucket is made on
//! first use, so the app starts while storage is still coming up; until it answers, a call is 503 storage.unavailable.
use super::sign::{self, Credentials, Request};
use crate::platform::config::StorageConfig;
use crate::platform::error::{ApiError, Result};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// How long a browser has to send the file (card #221 R1).
pub const UPLOAD_FOR: Duration = Duration::minutes(15);
/// How long a download link works (card #221 R2).
pub const DOWNLOAD_FOR: Duration = Duration::minutes(5);
/// The app's own requests.
const OWN_FOR: u64 = 300;

struct Endpoint {
    scheme: String,
    /// With the port when it is not the scheme's default.
    host: String,
    /// Without a trailing slash.
    path: String,
}

impl Endpoint {
    fn parse(url: &str) -> std::result::Result<Endpoint, String> {
        let u = url::Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
        let host = u.host_str().ok_or_else(|| format!("{url}: no host"))?;
        Ok(Endpoint {
            scheme: u.scheme().to_string(),
            host: match u.port() {
                Some(p) => format!("{host}:{p}"),
                None => host.to_string(),
            },
            path: u.path().trim_end_matches('/').to_string(),
        })
    }
}

pub struct Storage {
    internal: Endpoint,
    public: Endpoint,
    bucket: String,
    key: String,
    secret: String,
    region: String,
    http: reqwest::Client,
    ready: AtomicBool,
}

pub fn unavailable(why: impl std::fmt::Display) -> ApiError {
    tracing::warn!("storage: {why}");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "storage.unavailable").detail("File storage is not available; try again")
}

impl Storage {
    pub fn new(c: &StorageConfig) -> std::result::Result<Storage, String> {
        Ok(Storage {
            internal: Endpoint::parse(&c.endpoint)?,
            public: Endpoint::parse(&c.public)?,
            bucket: c.bucket.clone(),
            key: c.key.clone(),
            secret: c.secret.clone(),
            region: c.region.clone(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(60))
                .build()
                .map_err(|e| e.to_string())?,
            ready: AtomicBool::new(false),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn url(
        &self,
        public: bool,
        method: &str,
        key: Option<&str>,
        query: Vec<(String, String)>,
        content_type: Option<&str>,
        at: DateTime<Utc>,
        expires_secs: u64,
    ) -> String {
        let e = if public { &self.public } else { &self.internal };
        let path = match key {
            Some(k) => format!("{}/{}/{k}", e.path, self.bucket),
            None => format!("{}/{}", e.path, self.bucket),
        };
        let c = Credentials {
            key: &self.key,
            secret: &self.secret,
            region: &self.region,
        };
        sign::presign(
            &c,
            Request {
                method,
                scheme: &e.scheme,
                host: &e.host,
                path: &path,
                query,
                content_type,
                at,
                expires_secs,
            },
        )
    }

    /// Where the browser PUTs the file, with this exact `Content-Type`. Signed at `at`, which is the wall clock: storage
    /// checks the signature against its own.
    pub fn upload_url(&self, key: &str, content_type: &str, at: DateTime<Utc>) -> String {
        self.url(
            true,
            "PUT",
            Some(key),
            vec![],
            Some(content_type),
            at,
            UPLOAD_FOR.num_seconds() as u64,
        )
    }

    /// A short-lived link to read the file, saying how a browser should show it.
    pub fn download_url(&self, key: &str, name: &str, mime: &str, inline: bool, at: DateTime<Utc>) -> String {
        let ascii: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let disposition = format!(
            "{}; filename=\"{ascii}\"; filename*=UTF-8''{}",
            if inline { "inline" } else { "attachment" },
            sign::encode(name, false)
        );
        let kind = if inline { mime } else { "application/octet-stream" };
        let query = vec![
            ("response-content-disposition".to_string(), disposition),
            ("response-content-type".to_string(), kind.to_string()),
        ];
        self.url(true, "GET", Some(key), query, None, at, DOWNLOAD_FOR.num_seconds() as u64)
    }

    fn own(&self, method: &str, key: Option<&str>, query: Vec<(String, String)>, content_type: Option<&str>) -> String {
        self.url(false, method, key, query, content_type, Utc::now(), OWN_FOR)
    }

    /// Makes the bucket the first time it is needed, and only when storage says there is none: a production key may
    /// read and write objects without being allowed to make buckets (R2's object-scoped tokens).
    pub async fn ensure_bucket(&self) -> Result<()> {
        if self.ready.load(Ordering::Relaxed) {
            return Ok(());
        }
        let found = self
            .http
            .head(self.own("HEAD", None, vec![], None))
            .send()
            .await
            .map_err(unavailable)?;
        if found.status().as_u16() == 404 {
            let r = self
                .http
                .put(self.own("PUT", None, vec![], None))
                .send()
                .await
                .map_err(unavailable)?;
            let code = r.status().as_u16();
            let body = r.text().await.unwrap_or_default();
            // 409 is BucketAlreadyOwnedByYou: another instance made it meanwhile
            if !(code == 200 || code == 409 && body.contains("BucketAlreadyOwnedByYou")) {
                return Err(unavailable(format!("making bucket {}: {code} {body}", self.bucket)));
            }
        } else if found.status().is_server_error() {
            return Err(unavailable(format!("bucket {}: {}", self.bucket, found.status())));
        }
        // any other answer (403 for a key that may not look at buckets) leaves each object call to report its own
        self.ready.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// The file's size and type, or `None` when there is no such object.
    pub async fn head(&self, key: &str) -> Result<Option<(i64, Option<String>)>> {
        self.ensure_bucket().await?;
        let r = self
            .http
            .head(self.own("HEAD", Some(key), vec![], None))
            .send()
            .await
            .map_err(unavailable)?;
        match r.status().as_u16() {
            404 => Ok(None),
            200 => {
                let size = r
                    .headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let kind = r
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .map(String::from);
                Ok(Some((size, kind)))
            }
            other => Err(unavailable(format!("HEAD {key}: {other}"))),
        }
    }

    /// The bytes of a file the app reads itself (an export's images), or `None` when it is gone.
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.ensure_bucket().await?;
        let r = self
            .http
            .get(self.own("GET", Some(key), vec![], None))
            .send()
            .await
            .map_err(unavailable)?;
        match r.status().as_u16() {
            404 => Ok(None),
            200 => Ok(Some(r.bytes().await.map_err(unavailable)?.to_vec())),
            other => Err(unavailable(format!("GET {key}: {other}"))),
        }
    }

    /// Stores bytes the app holds (an import's images).
    pub async fn put(&self, key: &str, bytes: Vec<u8>, content_type: &str) -> Result<()> {
        self.ensure_bucket().await?;
        let r = self
            .http
            .put(self.own("PUT", Some(key), vec![], Some(content_type)))
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes)
            .send()
            .await
            .map_err(unavailable)?;
        if !r.status().is_success() {
            return Err(unavailable(format!("PUT {key}: {}", r.status())));
        }
        Ok(())
    }

    /// Removes an object; one already gone is fine.
    pub async fn delete(&self, key: &str) -> Result<()> {
        self.ensure_bucket().await?;
        let r = self
            .http
            .delete(self.own("DELETE", Some(key), vec![], None))
            .send()
            .await
            .map_err(unavailable)?;
        if !(r.status().is_success() || r.status().as_u16() == 404) {
            return Err(unavailable(format!("DELETE {key}: {}", r.status())));
        }
        Ok(())
    }

    /// Every object under `prefix`, with when it was written.
    pub async fn list(&self, prefix: &str) -> Result<Vec<(String, DateTime<Utc>)>> {
        static KEY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?s)<Contents>.*?<Key>(.*?)</Key>.*?<LastModified>(.*?)</LastModified>.*?</Contents>")
                .expect("a pattern")
        });
        static NEXT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"<NextContinuationToken>(.*?)</NextContinuationToken>").expect("a pattern"));
        self.ensure_bucket().await?;
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![
                ("list-type".to_string(), "2".to_string()),
                ("prefix".to_string(), prefix.to_string()),
            ];
            if let Some(t) = &token {
                query.push(("continuation-token".to_string(), t.clone()));
            }
            let r = self
                .http
                .get(self.own("GET", None, query, None))
                .send()
                .await
                .map_err(unavailable)?;
            if !r.status().is_success() {
                return Err(unavailable(format!("LIST {prefix}: {}", r.status())));
            }
            let xml = r.text().await.map_err(unavailable)?;
            for c in KEY.captures_iter(&xml) {
                let at = DateTime::parse_from_rfc3339(&c[2])
                    .map(|t| t.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                out.push((unescape(&c[1]), at));
            }
            match NEXT.captures(&xml) {
                Some(n) => token = Some(unescape(&n[1])),
                None => return Ok(out),
            }
        }
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
