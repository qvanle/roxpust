//! The backlog as CSV (FR-3.8.8), with the columns the CSV import reads, so an export imports back as it was.
use crate::blocks::{self, Owner};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::project::access::Action;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// The story fields, in the order an export writes them (FR-3.8.8).
pub const FIELDS: [&str; 9] = [
    "title",
    "description",
    "status",
    "assignee",
    "priority",
    "labels",
    "due_date",
    "tactic",
    "vikunja_id",
];

/// A cell a spreadsheet would run as a formula (=, +, -, @, tab, return first) gets a leading apostrophe, so an export
/// opened in Excel never runs code; the CSV import takes it off again, so an export re-imports as it was.
pub fn safe(v: &str) -> String {
    match v.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{v}"),
        _ => v.to_string(),
    }
}

/// The active tactics of a project, as (id, title).
pub async fn tactics(db: &mut PgConnection, project: Uuid) -> Result<Vec<(Uuid, String)>> {
    Ok(sqlx::query_as(
        "select id, title from docs where project_id = $1 and type = 'tactic' and state = 'active' and deleted_at is null
         order by sort_key collate \"C\", id",
    )
    .bind(project)
    .fetch_all(db)
    .await?)
}

type Backlog = (
    Uuid,
    String,
    String,
    Option<Uuid>,
    String,
    Option<NaiveDate>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
);

pub async fn backlog(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Response> {
    let (project, mut db) = crate::task::reading(&state, &actor, &key, Action::Read).await?;
    let rows: Vec<Backlog> = sqlx::query_as(
        "select s.id, s.title, s.status, s.assignee_id, s.priority, s.due_date, s.tactic_doc_id, s.vikunja_id,
                (select string_agg(l.name::text, ', ' order by lower(l.name::text))
                   from story_labels sl join labels l on l.id = sl.label_id where sl.story_id = s.id)
         from stories s
         where s.project_id = $1 and s.sprint_id is null and s.deleted_at is null and s.erased_at is null
         order by s.sort_key collate \"C\", s.id",
    )
    .bind(project.id)
    .fetch_all(&mut *db)
    .await?;
    let who: Vec<Uuid> = rows.iter().filter_map(|r| r.3).collect();
    let people = users::briefs(&mut *db, &who).await?;
    let titles: HashMap<Uuid, String> = tactics(&mut db, project.id).await?.into_iter().collect();
    let mut out = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(Vec::new());
    out.write_record(FIELDS).map_err(|e| ApiError::server(e.to_string()))?;
    for (id, title, status, assignee, priority, due, tactic, vikunja, labels) in rows {
        let body = blocks::markdown_of(&mut db, &Owner::story(project.id, project.key.clone(), id)).await?;
        let handle = assignee
            .and_then(|u| people.get(&u))
            .map(|u| u.handle.clone())
            .unwrap_or_default();
        let record = [
            title,
            body.trim().to_string(),
            status,
            handle,
            priority,
            labels.unwrap_or_default(),
            due.map(|d| d.to_string()).unwrap_or_default(),
            tactic.and_then(|t| titles.get(&t).cloned()).unwrap_or_default(),
            vikunja.unwrap_or_default(),
        ];
        out.write_record(record.iter().map(|v| safe(v)))
            .map_err(|e| ApiError::server(e.to_string()))?;
    }
    let bytes = out.into_inner().map_err(|e| ApiError::server(e.to_string()))?;
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8"));
    let disposition = format!("attachment; filename=\"{}-backlog.csv\"", project.key);
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(|e| ApiError::server(e.to_string()))?,
    );
    Ok(response)
}
