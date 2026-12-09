//! Postgres. roxpust owns the schema and applies its own migrations on start.
use super::config::Db;
use sqlx::Executor;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use std::time::Duration;

pub static MIGRATOR: Migrator = sqlx::migrate!();

pub async fn connect(db: &Db) -> Result<PgPool, String> {
    let options: PgConnectOptions = db.url.parse().map_err(|_| "ROX_DB_URL is not a Postgres URL".to_string())?;
    pool_options()
        .max_connections(db.pool_size)
        .connect_with(options.username(&db.user).password(&db.password))
        .await
        .map_err(|e| format!("cannot connect to the database: {e}"))
}

/// Every session runs in UTC, whatever the server's default is. TLS follows the URL's `sslmode` (and `sslrootcert`
/// for a private CA); the system's CA store is trusted.
pub fn pool_options() -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("set time zone 'UTC'").await?;
                Ok(())
            })
        })
}

/// Applies what is missing, under an advisory lock so two instances do not race. Fails when an applied
/// migration was changed or is unknown to this build.
pub async fn migrate(pool: &PgPool) -> Result<(), String> {
    MIGRATOR
        .run(pool)
        .await
        .map_err(|e| format!("cannot migrate the database: {e}"))
}
