//! Users as the rest of the app shows them.
use crate::api::UserBrief;
use sqlx::PgExecutor;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    handle: String,
    display_name: String,
    avatar_url: Option<String>,
    deactivated: bool,
}

pub async fn briefs(db: impl PgExecutor<'_>, ids: &[Uuid]) -> Result<HashMap<Uuid, UserBrief>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "select id, handle::text, display_name, avatar_url, disabled_at is not null as deactivated
         from users where id = any($1)",
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let brief = UserBrief {
                id: r.id,
                handle: r.handle,
                display_name: r.display_name,
                avatar_url: r.avatar_url,
                deactivated: r.deactivated,
            };
            (r.id, brief)
        })
        .collect())
}
