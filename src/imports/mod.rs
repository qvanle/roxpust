//! Imports (FR-2.9, FR-3.8; cards #223, #224): an upload is kept as a file of owner `import`, previewed, then committed
//! in one transaction or cancelled. The `imports` row says where it stands; its report holds what the preview found
//! and, for a CSV, the column mapping it was made with.
mod csv;
use crate::api::{
    self, CsvPreview, ImportCommit, ImportCreated, ImportDoc, ImportKind, ImportMapping, ImportProblem, ImportState,
};
use crate::files::attachments::{self, clean_name};
use crate::files::storage::{self, Storage};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::{self, StrictJson};
use crate::platform::routes::Api;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::Action;
use crate::task::reading;
use crate::wiki::Change;
use crate::wiki::import::{self as markdown, Target};
use axum::Json;
use axum::body::Bytes;
use axum::extract::multipart::{Multipart, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::handler::Handler;
use axum::http::{Method, StatusCode};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// The frontend refuses files over 100 MiB; the body may be a little over that with its other fields.
const MAX_BODY: usize = 110 * 1024 * 1024;

pub fn api(api: Api<AppState>) -> Api<AppState> {
    api.on(
        Method::POST,
        "/v1/projects/{key}/imports",
        start.layer(DefaultBodyLimit::max(MAX_BODY)),
    )
    .on(Method::GET, "/v1/projects/{key}/imports/{import}", get)
    .on(Method::DELETE, "/v1/projects/{key}/imports/{import}", cancel)
    .on(Method::PUT, "/v1/projects/{key}/imports/{import}/mapping", map)
    .on(Method::POST, "/v1/projects/{key}/imports/{import}/commit", commit)
}

/// What a preview or a result says.
#[derive(Default, Serialize, Deserialize)]
struct Report {
    #[serde(default)]
    docs: Vec<ImportDoc>,
    #[serde(default)]
    refusals: Vec<ImportProblem>,
    #[serde(default, rename = "brokenLinks")]
    broken_links: Vec<ImportProblem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    csv: Option<CsvPreview>,
    #[serde(default)]
    created: Vec<ImportCreated>,
}

impl From<markdown::Report> for Report {
    fn from(r: markdown::Report) -> Report {
        Report {
            docs: r.docs,
            refusals: r.refusals,
            broken_links: r.broken,
            ..Report::default()
        }
    }
}

/// The report column: the report, and the CSV mapping it was made with.
#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    report: Report,
    #[serde(default)]
    mapping: HashMap<String, String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    kind: String,
    state: String,
    file_name: String,
    attachment_id: Option<Uuid>,
    target: Value,
    report: Value,
    created_at: DateTime<Utc>,
}

const SELECT: &str = "select id, kind, state, file_name, attachment_id, target, report, created_at from imports";

impl Row {
    fn kind(&self) -> Result<ImportKind> {
        self.kind
            .parse()
            .map_err(|_| ApiError::server(format!("unknown import kind {}", self.kind)))
    }

    fn stored(&self) -> Stored {
        serde_json::from_value(self.report.clone()).unwrap_or_default()
    }

    fn target(&self) -> Target {
        serde_json::from_value(self.target.clone()).unwrap_or_default()
    }

    fn view(&self) -> Result<api::Import> {
        let report = self.stored().report;
        Ok(api::Import {
            id: self.id,
            kind: self.kind()?,
            state: self
                .state
                .parse::<ImportState>()
                .map_err(|_| ApiError::server(format!("unknown import state {}", self.state)))?,
            file_name: self.file_name.clone(),
            created_at: self.created_at,
            docs: report.docs,
            refusals: report.refusals,
            broken_links: report.broken_links,
            csv: report.csv,
            created: report.created,
        })
    }
}

/// Who may run an import of this kind.
fn action_of(kind: ImportKind) -> Action {
    match kind {
        ImportKind::Markdown => Action::EditContent,
        ImportKind::Csv => Action::ManageContent,
    }
}

fn the_storage(state: &AppState) -> Result<std::sync::Arc<Storage>> {
    state
        .storage
        .clone()
        .ok_or_else(|| storage::unavailable("ROX_STORAGE_ENDPOINT is not set"))
}

async fn find(db: &mut PgConnection, project: Uuid, id: Uuid, lock: bool) -> Result<Row> {
    let sql = format!(
        "{SELECT} where project_id = $1 and id = $2{}",
        if lock { " for update" } else { "" }
    );
    sqlx::query_as(&sql)
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// A row the caller may run: its kind's role is checked after the row is found.
async fn open(change: &mut Change, id: Uuid) -> Result<Row> {
    let row = find(&mut change.tx, change.project.id, id, true).await?;
    change.project.require(&change.actor, action_of(row.kind()?))?;
    if row.state != "preview" {
        return Err(ApiError::conflict("import.closed").detail(format!("This import was already {}", row.state)));
    }
    Ok(row)
}

fn upload_error(e: axum::extract::multipart::MultipartError) -> ApiError {
    match e.status() {
        StatusCode::PAYLOAD_TOO_LARGE => {
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "import.too_large").detail("The file is too large")
        }
        _ => ApiError::contract(),
    }
}

#[derive(Default)]
struct Form {
    kind: Option<String>,
    file: Option<(String, String, Bytes)>,
    text: Option<String>,
    parent_id: Option<String>,
    root: Option<String>,
}

async fn read_form(form: std::result::Result<Multipart, MultipartRejection>) -> Result<Form> {
    let mut multipart = form.map_err(|_| ApiError::contract())?;
    let mut out = Form::default();
    while let Some(field) = multipart.next_field().await.map_err(upload_error)? {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" => {
                let file_name = clean_name(field.file_name().unwrap_or(""));
                let mime = field.content_type().unwrap_or("application/octet-stream").to_string();
                out.file = Some((file_name, mime, field.bytes().await.map_err(upload_error)?));
            }
            "kind" => out.kind = Some(field.text().await.map_err(upload_error)?),
            "text" => out.text = Some(field.text().await.map_err(upload_error)?),
            "parentId" => out.parent_id = Some(field.text().await.map_err(upload_error)?),
            "root" => out.root = Some(field.text().await.map_err(upload_error)?),
            _ => {}
        }
    }
    Ok(out)
}

async fn start(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    form: std::result::Result<Multipart, MultipartRejection>,
) -> Result<(StatusCode, Json<api::Import>)> {
    let form = read_form(form).await?;
    let kind: ImportKind = form
        .kind
        .as_deref()
        .ok_or_else(|| ApiError::invalid_field("kind", "required"))?
        .parse()
        .map_err(|_| ApiError::invalid_field("kind", "enum"))?;
    let parent = form
        .parent_id
        .as_deref()
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<Uuid>().map_err(|_| ApiError::invalid_field("parentId", "format")))
        .transpose()?;
    let (name, mime, bytes) = match (form.file, form.text) {
        (Some((name, mime, bytes)), _) if !bytes.is_empty() => (name, mime, bytes),
        (_, Some(text)) if !text.trim().is_empty() && kind == ImportKind::Markdown => {
            ("pasted.md".to_string(), "text/markdown".to_string(), Bytes::from(text))
        }
        _ => {
            let more = if kind == ImportKind::Markdown {
                ", or paste Markdown"
            } else {
                ""
            };
            return Err(ApiError::rule("validation.required").detail(format!("Choose a file to import{more}")));
        }
    };
    let mut change = Change::begin(&state, actor, ip, &key, action_of(kind)).await?;
    let project = change.project.id;
    let (target, report) = match kind {
        ImportKind::Markdown => {
            let target = markdown::target(&mut change.tx, project, parent, form.root.as_deref()).await?;
            let report = markdown::preview(&mut change.tx, project, &name, &bytes, &target).await?;
            (target, Report::from(report))
        }
        ImportKind::Csv => {
            let preview = csv::preview(&mut change.tx, project, &bytes, &HashMap::new()).await?;
            (
                Target::default(),
                Report {
                    csv: Some(preview),
                    ..Report::default()
                },
            )
        }
    };
    let store = the_storage(&state)?;
    let id = Uuid::new_v4();
    let file = attachments::store(
        &store,
        &mut change.tx,
        project,
        "import",
        id,
        &name,
        &mime,
        bytes.to_vec(),
        change.actor.user_id,
        change.now,
    )
    .await?;
    let stored = Stored {
        report,
        mapping: HashMap::new(),
    };
    sqlx::query(
        "insert into imports (id, project_id, kind, state, file_name, attachment_id, target, report, created_by, created_at)
         values ($1, $2, $3, 'preview', $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(project)
    .bind(kind.to_string())
    .bind(&file.name)
    .bind(file.id)
    .bind(serde_json::to_value(&target).map_err(|e| ApiError::server(e.to_string()))?)
    .bind(serde_json::to_value(&stored).map_err(|e| ApiError::server(e.to_string()))?)
    .bind(change.actor.user_id)
    .bind(change.now)
    .execute(&mut *change.tx)
    .await?;
    let row = find(&mut change.tx, project, id, false).await?;
    change.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row.view()?)))
}

async fn get(State(state): State<AppState>, actor: Actor, Path((key, id)): Path<(String, Uuid)>) -> Result<Json<api::Import>> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let row = find(&mut db, project.id, id, false).await?;
    project.require(&actor, action_of(row.kind()?))?;
    Ok(Json(row.view()?))
}

async fn cancel(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::Read).await?;
    open(&mut change, id).await?;
    sqlx::query("update imports set state = 'cancelled' where id = $1")
        .bind(id)
        .execute(&mut *change.tx)
        .await?;
    attachments::orphan_all(&mut change.tx, change.project.id, "import", &[id], change.now).await?;
    change.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The uploaded file, read back from storage.
async fn upload(state: &AppState, change: &mut Change, row: &Row) -> Result<(String, Vec<u8>)> {
    let store = the_storage(state)?;
    let found = match row.attachment_id {
        Some(file) => attachments::read(&store, &mut change.tx, change.project.id, file).await?,
        None => None,
    };
    found.ok_or_else(|| ApiError::conflict("import.gone").detail("The uploaded file is gone"))
}

async fn map(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    StrictJson(body): StrictJson<ImportMapping>,
) -> Result<Json<api::Import>> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::Read).await?;
    let row = open(&mut change, id).await?;
    let (name, bytes) = upload(&state, &mut change, &row).await?;
    let report = match row.kind()? {
        ImportKind::Markdown => {
            Report::from(markdown::preview(&mut change.tx, change.project.id, &name, &bytes, &row.target()).await?)
        }
        ImportKind::Csv => Report {
            csv: Some(csv::preview(&mut change.tx, change.project.id, &bytes, &body.mapping).await?),
            ..Report::default()
        },
    };
    let stored = Stored {
        report,
        mapping: body.mapping,
    };
    save(&mut change, id, &stored, None).await?;
    let row = find(&mut change.tx, change.project.id, id, false).await?;
    change.tx.commit().await?;
    Ok(Json(row.view()?))
}

async fn save(change: &mut Change, id: Uuid, stored: &Stored, committed: Option<DateTime<Utc>>) -> Result<()> {
    let value = serde_json::to_value(stored).map_err(|e| ApiError::server(e.to_string()))?;
    match committed {
        Some(at) => {
            sqlx::query("update imports set state = 'committed', committed_at = $2, report = $3 where id = $1")
                .bind(id)
                .bind(at)
                .bind(value)
                .execute(&mut *change.tx)
                .await?
        }
        None => {
            sqlx::query("update imports set report = $2 where id = $1")
                .bind(id)
                .bind(value)
                .execute(&mut *change.tx)
                .await?
        }
    };
    Ok(())
}

async fn commit(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    body: Bytes,
) -> Result<Json<api::Import>> {
    let given: ImportCommit = if body.is_empty() {
        ImportCommit::default()
    } else {
        json::parse(&body)?
    };
    let mut change = Change::begin(&state, actor, ip, &key, Action::Read).await?;
    let row = open(&mut change, id).await?;
    let (name, bytes) = upload(&state, &mut change, &row).await?;
    let kind = row.kind()?;
    let store = the_storage(&state)?;
    let mapping = if given.mapping.is_empty() {
        row.stored().mapping
    } else {
        given.mapping.clone()
    };
    let (mut done, created) = match kind {
        ImportKind::Markdown => {
            let (report, created) = markdown::commit(&mut change, &store, &name, &bytes, &row.target()).await?;
            (Report::from(report), created)
        }
        ImportKind::Csv => {
            let (preview, created) = csv::commit(&mut change, &name, &bytes, &mapping, &given.skip).await?;
            (
                Report {
                    csv: Some(preview),
                    ..Report::default()
                },
                created,
            )
        }
    };
    done.refusals = Vec::new();
    let count = created.len();
    done.created = created;
    let now = change.now;
    save(&mut change, id, &Stored { report: done, mapping }, Some(now)).await?;
    // the upload has done its work
    attachments::orphan_all(&mut change.tx, change.project.id, "import", &[id], change.now).await?;
    audit::Entry::new(Some(&change.actor), "import.committed")
        .project(change.project.id)
        .target("import", id)
        .data(json!({"kind": row.kind, "file": row.file_name, "created": count}))
        .ip(change.ip)
        .record(&mut *change.tx)
        .await?;
    let row = find(&mut change.tx, change.project.id, id, false).await?;
    change.tx.commit().await?;
    Ok(Json(row.view()?))
}
