//! Events: written in the transaction of the change, and announced when it commits. A rollback sends nothing.
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

pub const CHANNEL: &str = "rox_events";

pub async fn publish(
    db: &mut PgConnection,
    project: Option<Uuid>,
    topic: &str,
    kind: &str,
    payload: Value,
) -> Result<i64, sqlx::Error> {
    let id: i64 =
        sqlx::query_scalar("insert into events (project_id, topic, kind, payload) values ($1, $2, $3, $4) returning id")
            .bind(project)
            .bind(topic)
            .bind(kind)
            .bind(payload)
            .fetch_one(&mut *db)
            .await?;
    sqlx::query("select pg_notify($1, $2)")
        .bind(CHANNEL)
        .bind(id.to_string())
        .execute(db)
        .await?;
    Ok(id)
}
