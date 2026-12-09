//! Doc templates: one per type and per cycle sub-doc kind. A project's edited copy wins; without one, the built-in is
//! used. Edits apply to new docs only.
use crate::api::{self, DocTemplate, DocTemplateList, DocTemplateUpdate, DocType};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action};
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

/// (id, type, sub-doc kind, label, built-in Markdown), in the order the settings page lists them.
type Template = (&'static str, DocType, Option<&'static str>, &'static str, &'static str);

macro_rules! built_in {
    ($id:literal, $type:ident, $kind:expr, $label:literal) => {
        (
            $id,
            DocType::$type,
            $kind,
            $label,
            include_str!(concat!("templates/", $id, ".md")),
        )
    };
}

const ALL: [Template; 13] = [
    built_in!("pillar", Pillar, None, "Pillar"),
    built_in!("strategy", Strategy, None, "Strategy"),
    built_in!("tactic", Tactic, None, "Tactic"),
    built_in!("plan", Plan, None, "Plan"),
    built_in!("cycle", Cycle, None, "Cycle"),
    built_in!("free", Free, None, "Free doc"),
    built_in!("subdoc-brief", Subdoc, Some("brief"), "Brief"),
    built_in!("subdoc-scope", Subdoc, Some("scope"), "Scope"),
    built_in!("subdoc-team", Subdoc, Some("team"), "Team"),
    built_in!("subdoc-risks", Subdoc, Some("risks"), "Risks"),
    built_in!("subdoc-kickoff", Subdoc, Some("kickoff"), "Kickoff"),
    built_in!("subdoc-daily", Subdoc, Some("daily"), "Daily (Daily NN)"),
    built_in!("subdoc-review", Subdoc, Some("review"), "Review"),
];

fn by_id(id: &str) -> Result<&'static Template> {
    ALL.iter()
        .find(|t| t.0 == id)
        .ok_or_else(|| ApiError::invalid_field("template", "pattern"))
}

struct Edited {
    markdown: String,
    by: Option<Uuid>,
    at: DateTime<Utc>,
}

async fn edited(db: &mut PgConnection, project: Uuid, template: &Template) -> Result<Option<Edited>> {
    let row: Option<(String, Option<Uuid>, DateTime<Utc>)> = sqlx::query_as(
        "select markdown, updated_by, updated_at from templates
         where project_id = $1 and doc_type = $2 and subdoc_kind is not distinct from $3",
    )
    .bind(project)
    .bind(template.1.to_string())
    .bind(template.2)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(markdown, by, at)| Edited { markdown, by, at }))
}

/// The Markdown a new doc of this kind starts from.
pub async fn markdown_for(db: &mut PgConnection, project: Uuid, of: DocType, kind: Option<&str>) -> Result<String> {
    let template = ALL
        .iter()
        .find(|t| t.1 == of && t.2 == kind)
        .ok_or_else(|| ApiError::server(format!("no template for {of}")))?;
    Ok(match edited(db, project, template).await? {
        Some(copy) => copy.markdown,
        None => template.4.to_string(),
    })
}

async fn shown(db: &mut PgConnection, template: &Template, copy: Option<Edited>) -> Result<DocTemplate> {
    let (id, doc_type, kind, label, built_in) = *template;
    let by = copy.as_ref().and_then(|c| c.by);
    let people = users::briefs(db, &by.into_iter().collect::<Vec<_>>()).await?;
    Ok(DocTemplate {
        id: id.into(),
        doc_type,
        subdoc_kind: kind
            .map(|k| {
                k.parse::<api::DocTemplateSubdocKind>()
                    .map_err(|_| ApiError::server("unknown sub-doc kind"))
            })
            .transpose()?,
        label: label.into(),
        edited: copy.is_some(),
        updated_at: copy.as_ref().map(|c| c.at),
        markdown: copy.map_or_else(|| built_in.to_string(), |c| c.markdown),
        updated_by: by.and_then(|id| people.get(&id).cloned()),
    })
}

pub async fn list(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<DocTemplateList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    let mut db = state.pool.acquire().await?;
    let mut items = Vec::with_capacity(ALL.len());
    for template in &ALL {
        let copy = edited(&mut db, found.id, template).await?;
        items.push(shown(&mut db, template, copy).await?);
    }
    Ok(Json(DocTemplateList { items }))
}

pub async fn save(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, String)>,
    StrictJson(update): StrictJson<DocTemplateUpdate>,
) -> Result<Json<DocTemplate>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageContent)?;
    let template = by_id(&id)?;
    if update.markdown.encode_utf16().count() > 200_000 {
        return Err(ApiError::invalid_field("markdown", "size"));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "insert into templates (id, project_id, doc_type, subdoc_kind, markdown, updated_by, updated_at)
         values ($1, $2, $3, $4, $5, $6, $7)
         on conflict (project_id, doc_type, subdoc_kind) do update
         set markdown = excluded.markdown, updated_by = excluded.updated_by, updated_at = excluded.updated_at",
    )
    .bind(Uuid::new_v4())
    .bind(found.id)
    .bind(template.1.to_string())
    .bind(template.2)
    .bind(&update.markdown)
    .bind(actor.user_id)
    .bind(state.clock.now())
    .execute(&mut *tx)
    .await?;
    audit::Entry::new(Some(&actor), "template.updated")
        .project(found.id)
        .target("template", template.0)
        .data(json!({"template": template.3}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    let copy = edited(&mut tx, found.id, template).await?;
    let body = shown(&mut tx, template, copy).await?;
    tx.commit().await?;
    Ok(Json(body))
}

/// Back to the built-in: the project's copy is deleted.
pub async fn reset(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, String)>,
) -> Result<Json<DocTemplate>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageContent)?;
    let template = by_id(&id)?;
    let mut tx = state.pool.begin().await?;
    let removed =
        sqlx::query("delete from templates where project_id = $1 and doc_type = $2 and subdoc_kind is not distinct from $3")
            .bind(found.id)
            .bind(template.1.to_string())
            .bind(template.2)
            .execute(&mut *tx)
            .await?;
    if removed.rows_affected() > 0 {
        audit::Entry::new(Some(&actor), "template.reset")
            .project(found.id)
            .target("template", template.0)
            .data(json!({"template": template.3}))
            .ip(ip)
            .record(&mut *tx)
            .await?;
    }
    let body = shown(&mut tx, template, None).await?;
    tx.commit().await?;
    Ok(Json(body))
}
