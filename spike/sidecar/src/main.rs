//! Serves GET and PATCH /pma/api/v1/me from roxpro's Postgres, beside the Java app (pma #179).
//! Sign-in stays on Java. Rust never runs migrations.
use axum::{Json, Router, extract::State, http::{HeaderMap, StatusCode}, response::IntoResponse, routing::get};
use base64::{Engine, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row, postgres::PgPoolOptions};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The newest roxpro migration this build understands.
const SCHEMA: i32 = 10;
const IDLE_MS: i64 = 12 * 3600 * 1000;
const ABSOLUTE_MS: i64 = 7 * 24 * 3600 * 1000;
/// A serialized java.lang.Long is this fixed header followed by the eight value bytes. The two session limits
/// (rox.started, rox.lastSeen) are stored so, and nothing else in the serialized attributes is read.
const JAVA_LONG: &[u8] = b"\xac\xed\x00\x05sr\x00\x0ejava.lang.Long\x3b\x8b\xe4\x90\xcc\x8f\x23\xdf\x02\x00\x01J\x00\x05valuexr\x00\x10java.lang.Number\x86\xac\x95\x1d\x0b\x94\xe0\x8b\x02\x00\x00xp";

fn java_long(b: &[u8]) -> Option<i64> {
    let v = b.strip_prefix(JAVA_LONG)?;
    Some(i64::from_be_bytes(v.try_into().ok()?))
}
fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64 }
fn csrf(session_id: &str) -> String { URL_SAFE_NO_PAD.encode(Sha256::digest(format!("roxpro-csrf-v1:{session_id}"))) }

struct Session { id: String, user: String }
type Fail = (StatusCode, Json<Value>);
fn fail(status: StatusCode, code: &str) -> Fail { (status, Json(json!({ "code": code }))) }
fn unauthorized() -> Fail { fail(StatusCode::UNAUTHORIZED, "auth.required") }
fn db(e: sqlx::Error) -> Fail { eprintln!("db: {e}"); fail(StatusCode::INTERNAL_SERVER_ERROR, "internal") }

fn session_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get_all("cookie").iter().filter_map(|h| h.to_str().ok()).flat_map(|h| h.split(';'))
        .find_map(|c| c.trim().strip_prefix("ROXSESSION="))?;
    String::from_utf8(STANDARD.decode(raw).ok()?).ok()
}

/// Finds the session Java made, applies Java's limits and records the visit the way Java would.
async fn session(pool: &PgPool, headers: &HeaderMap) -> Result<Session, Fail> {
    let id = session_cookie(headers).ok_or_else(unauthorized)?;
    let now = now_ms();
    let row = sqlx::query(
        "select s.primary_id, s.principal_name, s.creation_time,
                (select attribute_bytes from spring_session_attributes a where a.session_primary_id = s.primary_id and a.attribute_name = 'rox.started') as started,
                (select attribute_bytes from spring_session_attributes a where a.session_primary_id = s.primary_id and a.attribute_name = 'rox.lastSeen') as seen
         from spring_session s where s.session_id = $1 and s.expiry_time > $2")
        .bind(&id).bind(now).fetch_optional(pool).await.map_err(db)?.ok_or_else(unauthorized)?;
    let primary: String = row.get("primary_id");
    let long = |c: &str| row.get::<Option<Vec<u8>>, _>(c).and_then(|b| java_long(&b));
    let started = long("started").unwrap_or_else(|| row.get("creation_time"));
    let seen = long("seen");
    if seen.is_some_and(|s| now - s > IDLE_MS) || now - started > ABSOLUTE_MS {
        sqlx::query("delete from spring_session where primary_id = $1").bind(&primary).execute(pool).await.map_err(db)?;
        return Err(unauthorized());
    }
    // the bootstrap admin has no user row; its routes stay on Java
    let user: String = row.get::<Option<String>, _>("principal_name").ok_or_else(unauthorized)?;
    sqlx::query("update spring_session set last_access_time = $2, expiry_time = $2 + max_inactive_interval * 1000::bigint where primary_id = $1")
        .bind(&primary).bind(now).execute(pool).await.map_err(db)?;
    // without this, a user whose requests all land on Rust for 12 hours would be signed out by Java's idle filter
    if seen.is_none_or(|s| now - s > 60_000) {
        let mut bytes = JAVA_LONG.to_vec();
        bytes.extend_from_slice(&now.to_be_bytes());
        sqlx::query("insert into spring_session_attributes (session_primary_id, attribute_name, attribute_bytes) values ($1, 'rox.lastSeen', $2)
                     on conflict (session_primary_id, attribute_name) do update set attribute_bytes = excluded.attribute_bytes")
            .bind(&primary).bind(bytes).execute(pool).await.map_err(db)?;
    }
    Ok(Session { id, user })
}

async fn me(pool: &PgPool, s: &Session) -> Result<impl IntoResponse + use<>, Fail> {
    let u = sqlx::query(
        "select id::text, handle::text, display_name, email::text, avatar_url, time_zone, theme, is_site_admin
         from users where id::text = $1 and disabled_at is null")
        .bind(&s.user).fetch_optional(pool).await.map_err(db)?.ok_or_else(unauthorized)?;
    // Java sends the optional fields as null rather than leaving them out
    let optional = |column: &str| u.get::<Option<String>, _>(column);
    let body = json!({
        "id": u.get::<String, _>("id"), "handle": u.get::<String, _>("handle"), "displayName": u.get::<String, _>("display_name"),
        "siteAdmin": u.get::<bool, _>("is_site_admin"), "bootstrap": false, "csrfToken": csrf(&s.id), "theme": u.get::<String, _>("theme"),
        "email": optional("email"), "avatarUrl": optional("avatar_url"), "timeZone": optional("time_zone"),
    });
    Ok(([("x-served-by", "rust")], Json(body)))
}

async fn get_me(State(pool): State<PgPool>, headers: HeaderMap) -> Result<impl IntoResponse, Fail> {
    let s = session(&pool, &headers).await?;
    me(&pool, &s).await
}

/// Only the theme, which is enough to prove a CSRF-protected write.
async fn patch_me(State(pool): State<PgPool>, headers: HeaderMap, Json(body): Json<Value>) -> Result<impl IntoResponse, Fail> {
    let s = session(&pool, &headers).await?;
    if headers.get("x-csrf-token").and_then(|h| h.to_str().ok()) != Some(csrf(&s.id).as_str()) {
        return Err(fail(StatusCode::FORBIDDEN, "csrf.invalid"));
    }
    let theme = body["theme"].as_str().filter(|t| ["light", "dark", "system"].contains(t)).ok_or_else(|| fail(StatusCode::BAD_REQUEST, "validation.invalid"))?;
    sqlx::query("update users set theme = $2 where id::text = $1 and disabled_at is null").bind(&s.user).bind(theme).execute(&pool).await.map_err(db)?;
    me(&pool, &s).await
}

/// ShedLock's own statements, as roxpro sends them (usingDbTime). True when this holder now has the lock.
async fn lock(pool: &PgPool, name: &str, by: &str, at_most_secs: f64) -> Result<bool, sqlx::Error> {
    let done = sqlx::query(
        "insert into shedlock (name, lock_until, locked_at, locked_by)
         values ($1, timezone('utc', current_timestamp) + make_interval(secs => $2), timezone('utc', current_timestamp), $3)
         on conflict (name) do update set lock_until = timezone('utc', current_timestamp) + make_interval(secs => $2),
           locked_at = timezone('utc', current_timestamp), locked_by = $3
         where shedlock.lock_until <= timezone('utc', current_timestamp)")
        .bind(name).bind(at_most_secs).bind(by).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}
async fn unlock(pool: &PgPool, name: &str, by: &str) -> Result<(), sqlx::Error> {
    sqlx::query("update shedlock set lock_until = timezone('utc', current_timestamp) where name = $1 and locked_by = $2")
        .bind(name).bind(by).execute(pool).await?;
    Ok(())
}

/// Takes Java's job locks again and again, holding each for a second, and moves the Meilisearch consumer's own
/// offset. Only for jobs.sh: it does none of the jobs' work.
async fn contend(pool: PgPool, seconds: u64) -> Result<(), sqlx::Error> {
    let mut tasks = tokio::task::JoinSet::new();
    for name in ["block-compaction", "search-index"] {
        let pool = pool.clone();
        tasks.spawn(async move {
            // one long hold, past several of Java's turns (compaction every 10s, indexing every 2s)
            assert!(lock(&pool, name, "rust", 60.0).await?, "{name} is held at the start");
            assert!(!lock(&pool, name, "rust-second", 60.0).await?, "{name} was given out twice");
            tokio::time::sleep(Duration::from_secs(25)).await;
            unlock(&pool, name, "rust").await?;
            println!("rust: {name} held 25s, a second holder was refused");
            let end = tokio::time::Instant::now() + Duration::from_secs(seconds);
            let (mut taken, mut busy) = (0, 0);
            while tokio::time::Instant::now() < end {
                if lock(&pool, name, "rust", 60.0).await? {
                    taken += 1;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    unlock(&pool, name, "rust").await?;
                    tokio::time::sleep(Duration::from_millis(1300)).await;
                } else {
                    busy += 1;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            println!("rust: {name} taken {taken} times, found busy {busy} times");
            Ok::<_, sqlx::Error>(())
        });
    }
    while let Some(r) = tasks.join_next().await { r.expect("task")?; }
    sqlx::query("insert into indexer_offsets (consumer, last_event_id) select 'meilisearch', coalesce(max(id), 0) from events
                 on conflict (consumer) do update set last_event_id = excluded.last_event_id, updated_at = now()")
        .execute(&pool).await?;
    Ok(())
}

/// Java's Flyway is the only migrator: start only on the exact schema this build was written for.
async fn check_schema(pool: &PgPool) -> Result<(), String> {
    let row = sqlx::query("select coalesce(max(version::int) filter (where success), 0) as newest, count(*) filter (where not success) as failed from flyway_schema_history where version is not null")
        .fetch_one(pool).await.map_err(|e| format!("cannot read flyway_schema_history: {e}"))?;
    let (newest, failed): (i32, i64) = (row.get("newest"), row.get("failed"));
    if newest != SCHEMA || failed != 0 { return Err(format!("schema version {newest} ({failed} failed), this build needs {SCHEMA}")); }
    Ok(())
}

#[tokio::main]
async fn main() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let pool = PgPoolOptions::new().max_connections(5).acquire_timeout(Duration::from_secs(10)).connect(&url).await.expect("database");
    if let Err(e) = check_schema(&pool).await {
        eprintln!("refusing to start: {e}");
        std::process::exit(1);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "contend") {
        contend(pool, args[2].parse().expect("seconds")).await.expect("contend");
        return;
    }
    let app = Router::new().route("/pma/api/v1/me", get(get_me).patch(patch_me)).with_state(pool);
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8090").await.expect("bind");
    eprintln!("listening on 8090, schema {SCHEMA}");
    axum::serve(listener, app).await.expect("serve");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_a_java_long() {
        let mut b = JAVA_LONG.to_vec();
        b.extend_from_slice(&1_700_000_000_000i64.to_be_bytes());
        assert_eq!(java_long(&b), Some(1_700_000_000_000));
        assert_eq!(java_long(b"junk"), None);
    }
}
