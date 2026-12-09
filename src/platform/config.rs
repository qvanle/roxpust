//! Settings from the environment, all named `ROX_*`.
use std::net::IpAddr;

#[derive(Debug)]
pub struct Config {
    pub db: Db,
    /// Without a trailing slash; empty when served at the root.
    pub base_path: String,
    pub port: u16,
    pub management_port: u16,
    /// Scheme and host that users reach.
    pub public_origin: String,
    /// `all`, `web` or `worker`.
    pub role: String,
    pub json_logs: bool,
    /// Serves the endpoints that move the clock and run jobs; for the e2e suite only.
    pub e2e: bool,
    /// The built frontend; empty serves the API alone.
    pub static_dir: String,
    /// Refuse to start without a frontend build.
    pub require_build_info: bool,
    pub cookie_secure: bool,
    /// Peers whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpAddr>,
    /// `None` when no provider is set.
    pub oidc: Option<Oidc>,
    /// Email and password accounts, alongside or instead of the provider.
    pub local: Option<LocalAuth>,
    /// The break-glass admin; `None` when not set.
    pub bootstrap: Option<Bootstrap>,
    /// Object storage for files; `None` when `ROX_STORAGE_ENDPOINT` is not set, and file calls answer 503.
    pub storage: Option<StorageConfig>,
    /// Meilisearch; `None` when `ROX_SEARCH_URL` is not set, and search answers 503.
    pub search: Option<SearchConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signup {
    /// Only people a site admin invites get an account.
    Invite,
    /// Anyone who reaches the sign-in page can make an account.
    Open,
}

#[derive(Debug)]
pub struct LocalAuth {
    pub signup: Signup,
}

pub struct SearchConfig {
    pub url: String,
    pub key: String,
    /// The live index's name.
    pub index: String,
    /// Whether this instance reads events into the index.
    pub indexer: bool,
}

impl std::fmt::Debug for SearchConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SearchConfig({}, {})", self.url, self.index)
    }
}

pub struct StorageConfig {
    /// Where the app reaches storage, such as `http://minio:9000`.
    pub endpoint: String,
    /// Where browsers reach it; signed into the URLs they are given.
    pub public: String,
    pub bucket: String,
    pub key: String,
    pub secret: String,
    pub region: String,
}

impl std::fmt::Debug for StorageConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StorageConfig({}, {})", self.endpoint, self.bucket)
    }
}

pub struct Oidc {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub scopes: Vec<String>,
    /// Lower case; empty allows every domain.
    pub allowed_domains: Vec<String>,
    pub claim_subject: String,
    pub claim_email: String,
    pub claim_name: String,
    pub claim_avatar: String,
}

impl std::fmt::Debug for Oidc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Oidc(..)")
    }
}

pub struct Bootstrap {
    pub user: String,
    /// bcrypt or argon2.
    pub hash: String,
}

impl std::fmt::Debug for Bootstrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bootstrap(..)")
    }
}

pub struct Db {
    pub url: String,
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Db(..)") // the URL and password stay out of logs
    }
}

impl Config {
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let get = |name: &str, default: &str| var(name).unwrap_or_else(|| default.to_string());
        let port = |name: &str, default: &str| get(name, default).parse::<u16>().map_err(|_| format!("{name} is not a port"));
        let list = |name: &str, default: &str| -> Vec<String> {
            get(name, default)
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .collect()
        };
        let issuer = get("ROX_OIDC_ISSUER", "");
        let oidc = (!issuer.is_empty()).then(|| Oidc {
            issuer,
            client_id: get("ROX_OIDC_CLIENT_ID", ""),
            client_secret: get("ROX_OIDC_CLIENT_SECRET", ""),
            scopes: list("ROX_OIDC_SCOPES", "openid,profile,email"),
            allowed_domains: list("ROX_OIDC_ALLOWED_DOMAINS", "")
                .iter()
                .map(|d| d.to_lowercase())
                .collect(),
            claim_subject: get("ROX_OIDC_CLAIM_SUBJECT", "sub"),
            claim_email: get("ROX_OIDC_CLAIM_EMAIL", "email"),
            claim_name: get("ROX_OIDC_CLAIM_NAME", "name"),
            claim_avatar: get("ROX_OIDC_CLAIM_AVATAR", "picture"),
        });
        let trusted_proxies = list("ROX_TRUSTED_PROXIES", "127.0.0.1,::1")
            .iter()
            .map(|a| {
                a.parse()
                    .map_err(|_| "ROX_TRUSTED_PROXIES is not a list of addresses".to_string())
            })
            .collect::<Result<Vec<IpAddr>, String>>()?;
        let endpoint = get("ROX_STORAGE_ENDPOINT", "").trim_end_matches('/').to_string();
        let storage = if endpoint.is_empty() {
            None
        } else {
            let public = get("ROX_STORAGE_PUBLIC", &endpoint).trim_end_matches('/').to_string();
            for (name, value) in [("ROX_STORAGE_ENDPOINT", &endpoint), ("ROX_STORAGE_PUBLIC", &public)] {
                if !(value.starts_with("http://") || value.starts_with("https://")) {
                    return Err(format!("{name} is not an http(s) URL"));
                }
            }
            let storage = StorageConfig {
                endpoint,
                public,
                bucket: get("ROX_STORAGE_BUCKET", "roxpust"),
                key: get("ROX_STORAGE_KEY", ""),
                secret: get("ROX_STORAGE_SECRET", ""),
                region: get("ROX_STORAGE_REGION", "auto"),
            };
            if storage.key.is_empty() || storage.secret.is_empty() {
                return Err("ROX_STORAGE_KEY and ROX_STORAGE_SECRET are needed with ROX_STORAGE_ENDPOINT".into());
            }
            Some(storage)
        };
        let search_url = get("ROX_SEARCH_URL", "");
        let search = if search_url.is_empty() {
            None
        } else {
            if !(search_url.starts_with("http://") || search_url.starts_with("https://")) {
                return Err("ROX_SEARCH_URL is not an http(s) URL".into());
            }
            let index = get("ROX_SEARCH_INDEX", "roxpust");
            if index.is_empty() || !index.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Err("ROX_SEARCH_INDEX holds only letters, digits, - and _".into());
            }
            Some(SearchConfig {
                url: search_url,
                key: get("ROX_SEARCH_KEY", ""),
                index,
                indexer: get("ROX_SEARCH_INDEXER", "true") != "false",
            })
        };
        let local = match get("ROX_AUTH_LOCAL", "true").as_str() {
            "true" => Some(LocalAuth {
                signup: match get("ROX_AUTH_SIGNUP", "invite").as_str() {
                    "invite" => Signup::Invite,
                    "open" => Signup::Open,
                    _ => return Err("ROX_AUTH_SIGNUP is not invite or open".into()),
                },
            }),
            "false" => None,
            _ => return Err("ROX_AUTH_LOCAL is not true or false".into()),
        };
        Ok(Config {
            local,
            storage,
            search,
            cookie_secure: get("ROX_COOKIE_SECURE", "true") != "false",
            trusted_proxies,
            oidc,
            bootstrap: bootstrap(&get)?,
            db: Db {
                url: get("ROX_DB_URL", "postgresql://localhost:5432/roxpust"),
                user: get("ROX_DB_USER", "roxpust"),
                password: get("ROX_DB_PASSWORD", "roxpust"),
            },
            base_path: base_path(&get("ROX_BASE_PATH", "/"))?,
            port: port("ROX_PORT", "8080")?,
            management_port: port("ROX_MANAGEMENT_PORT", "9090")?,
            public_origin: get("ROX_PUBLIC_ORIGIN", "http://localhost:8080")
                .trim_end_matches('/')
                .to_string(),
            role: match get("ROX_ROLE", "all") {
                role if ["all", "web", "worker"].contains(&role.as_str()) => role,
                _ => return Err("ROX_ROLE is not all, web or worker".into()),
            },
            json_logs: get("ROX_LOG_FORMAT", "ecs") == "ecs",
            e2e: get("ROX_E2E", "") == "1",
            static_dir: get("ROX_STATIC_DIR", ""),
            require_build_info: get("ROX_REQUIRE_BUILD_INFO", "") == "true",
        })
    }

    /// The public origin and base path, with no trailing slash.
    pub fn base_url(&self) -> String {
        format!("{}{}", self.public_origin, self.base_path)
    }
}

/// A plain-text password, or a hash that is none, stops the start.
fn bootstrap(get: &impl Fn(&str, &str) -> String) -> Result<Option<Bootstrap>, String> {
    if !get("ROX_BOOTSTRAP_ADMIN_PASSWORD", "").is_empty() {
        return Err("ROX_BOOTSTRAP_ADMIN_PASSWORD is set: a plain-text password is refused. Set \
                    ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH to a bcrypt or argon2 hash and remove the plain variable."
            .into());
    }
    let user = get("ROX_BOOTSTRAP_ADMIN_USER", "");
    let hash = get("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", "");
    if user.is_empty() || hash.is_empty() {
        return Ok(None);
    }
    let hash = hash.trim_start_matches("{bcrypt}").trim_start_matches("{argon2}").to_string();
    let bcrypt = hash.len() >= 59 && ["$2a$", "$2b$", "$2y$", "$2$"].iter().any(|p| hash.starts_with(p));
    if !bcrypt && !hash.starts_with("$argon2") {
        return Err("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH is not a bcrypt or argon2 hash".into());
    }
    Ok(Some(Bootstrap { user, hash }))
}

/// "/" or "/a/b": URL-safe segments only, because the value is written into every page's `<base href>`. Stored without
/// the trailing slash, so "/" becomes "".
fn base_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_end_matches('/');
    let ok = trimmed.is_empty()
        || (trimmed.starts_with('/')
            && trimmed[1..].split('/').all(|s| {
                !s.is_empty() && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
            }));
    if ok {
        Ok(trimmed.to_string())
    } else {
        Err(format!("ROX_BASE_PATH '{raw}' is not a path such as / or /roxpust"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Config::from_env(|_| None).unwrap();
        assert_eq!(
            (c.port, c.management_port, c.base_path.as_str(), c.json_logs),
            (8080, 9090, "", true)
        );
        assert_eq!(c.db.url, "postgresql://localhost:5432/roxpust");
    }

    #[test]
    fn reads_the_compose_values() {
        let c = Config::from_env(|n| match n {
            "ROX_DB_URL" => Some("postgresql://postgres:5432/roxpust".into()),
            "ROX_BASE_PATH" => Some("/".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(c.db.url, "postgresql://postgres:5432/roxpust");
        assert_eq!(c.base_path, "");
    }

    #[test]
    fn a_base_path_is_url_safe_segments() {
        for (raw, kept) in [
            ("/", ""),
            ("", ""),
            ("/pma", "/pma"),
            ("/pma/", "/pma"),
            ("/a/b-c_d.e~", "/a/b-c_d.e~"),
        ] {
            assert_eq!(base_path(raw).unwrap(), kept, "{raw}");
        }
        for bad in ["pma", "/a//b", "/a/../b", "/a b", "/a\"><script>", "/é"] {
            assert!(base_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_a_bad_port() {
        assert!(Config::from_env(|n| (n == "ROX_PORT").then(|| "x".into())).is_err());
    }

    #[test]
    fn the_bootstrap_admin_takes_only_a_hash() {
        let with =
            |vars: &'static [(&str, &str)]| Config::from_env(|n| vars.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string()));
        assert!(with(&[("ROX_BOOTSTRAP_ADMIN_PASSWORD", "secret")]).is_err());
        assert!(
            with(&[
                ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
                ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", "secret")
            ])
            .is_err()
        );
        assert!(with(&[]).unwrap().bootstrap.is_none());
        let ok = with(&[
            ("ROX_BOOTSTRAP_ADMIN_USER", "root"),
            ("ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH", "{argon2}$argon2id$v=19$x"),
        ])
        .unwrap();
        assert_eq!(ok.bootstrap.unwrap().hash, "$argon2id$v=19$x");
    }
}
