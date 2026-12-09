//! The project's labels (FR-3.1.5): Owners and Admins manage them; everyone reads them.
use super::Work;
use super::stories::reading;
use crate::api::{Label, LabelList, LabelWrite};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

const DEFAULT_COLOR: &str = "#64748b";

pub async fn all(db: &mut PgConnection, project: Uuid) -> Result<Vec<Label>> {
    let rows: Vec<(Uuid, String, String)> =
        sqlx::query_as("select id, name::text, color from labels where project_id = $1 order by lower(name)")
            .bind(project)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(|(id, name, color)| Label { id, name, color }).collect())
}

async fn one(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Label> {
    let row: Option<(Uuid, String, String)> =
        sqlx::query_as("select id, name::text, color from labels where project_id = $1 and id = $2")
            .bind(project)
            .bind(id)
            .fetch_optional(db)
            .await?;
    let (id, name, color) = row.ok_or_else(ApiError::not_found)?;
    Ok(Label { id, name, color })
}

fn name(text: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() {
        return Err(ApiError::rule("validation.name").detail("A label needs a name"));
    }
    if t.chars().count() > 50 {
        return Err(ApiError::rule("validation.too_long").detail("A label name has at most 50 characters"));
    }
    Ok(t.to_string())
}

fn color(text: &str) -> Result<String> {
    let ok = text.len() == 7 && text.starts_with('#') && text[1..].bytes().all(|b| b.is_ascii_hexdigit());
    if !ok {
        return Err(ApiError::rule("validation.color").detail("A colour is #rrggbb"));
    }
    Ok(text.to_ascii_lowercase())
}

/// The contract's rules on a label write: 400 before anything else.
fn contract(input: &LabelWrite) -> Result<()> {
    if let Some(name) = &input.name {
        super::sized("name", name, 1, 50)?;
    }
    if let Some(c) = &input.color
        && color(c).is_err()
    {
        return Err(ApiError::invalid_field("color", "pattern"));
    }
    Ok(())
}

fn taken(name: &str) -> ApiError {
    ApiError::conflict("label.exists").detail(format!("A label named {name} exists"))
}

async fn changed(work: &mut Work, id: Uuid) -> Result<()> {
    events::publish(
        &mut work.tx,
        Some(work.project.id),
        "story",
        "label.changed",
        json!({"id": id}),
    )
    .await?;
    Ok(())
}

pub async fn list(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<LabelList>> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    Ok(Json(LabelList {
        items: all(&mut db, project.id).await?,
    }))
}

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(input): StrictJson<LabelWrite>,
) -> Result<(StatusCode, Json<Label>)> {
    contract(&input)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let n = name(input.name.as_deref().unwrap_or(""))?;
    let c = match input.color.as_deref() {
        None => DEFAULT_COLOR.to_string(),
        Some(c) => color(c)?,
    };
    let id = Uuid::new_v4();
    let inserted = sqlx::query("insert into labels (id, project_id, name, color) values ($1, $2, $3, $4)")
        .bind(id)
        .bind(work.project.id)
        .bind(&n)
        .bind(&c)
        .execute(&mut *work.tx)
        .await;
    match inserted {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(taken(&n)),
        other => other?,
    };
    work.audit("label.created", "label", id, json!({"name": n})).await?;
    changed(&mut work, id).await?;
    work.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Label { id, name: n, color: c })))
}

pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    StrictJson(input): StrictJson<LabelWrite>,
) -> Result<Json<Label>> {
    contract(&input)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let old = one(&mut work.tx, work.project.id, id).await?;
    let n = match input.name.as_deref() {
        None => old.name,
        Some(n) => name(n)?,
    };
    let c = match input.color.as_deref() {
        None => old.color,
        Some(c) => color(c)?,
    };
    let updated = sqlx::query("update labels set name = $2, color = $3 where id = $1")
        .bind(id)
        .bind(&n)
        .bind(&c)
        .execute(&mut *work.tx)
        .await;
    match updated {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(taken(&n)),
        other => other?,
    };
    changed(&mut work, id).await?;
    work.tx.commit().await?;
    Ok(Json(Label { id, name: n, color: c }))
}

pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let old = one(&mut work.tx, work.project.id, id).await?;
    sqlx::query("delete from labels where id = $1")
        .bind(id)
        .execute(&mut *work.tx)
        .await?;
    work.audit("label.deleted", "label", id, json!({"name": old.name})).await?;
    changed(&mut work, id).await?;
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_six_hex_digits_kept_in_lower_case() {
        assert_eq!(color("#ABCDEF").unwrap(), "#abcdef");
        assert!(color("#abc").is_err());
        assert!(color("abcdef1").is_err());
        assert!(name("  ").is_err());
        assert_eq!(name(" infra ").unwrap(), "infra");
    }
}
