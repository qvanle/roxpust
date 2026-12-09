//! Stories (FR-3.1): create, read, change fields, Trash. Every change raises the version, adds a history row and tells
//! open boards (FR-3.4.13, FR-3.6.2).
use super::store::{self, Scope, Set, StoryRow};
use super::{Work, context, labels, parts, sprints};
use crate::api::{
    DocLinkRef, DocLinkRefState, StatusList, StatusListItemsItem, Story, StoryBrief, StoryBriefState, StoryCreate, StoryPage,
    StoryPriority, StoryState, StoryStatus, StorySummary,
};
use crate::blocks::{self, Owner};
use crate::identity::users;
use crate::notify;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::{self, StrictJson};
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action, ProjectRef};
use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use sqlx::pool::PoolConnection;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const TITLE_MAX: usize = 200;
pub const DESCRIPTION_MAX: usize = 1_048_576;
const PATCHABLE: [&str; 6] = ["title", "assigneeId", "priority", "labels", "dueDate", "tacticId"];

/// A read: the project as the caller sees it, checked for `action`, and a connection.
pub async fn reading(
    state: &AppState,
    actor: &Actor,
    key: &str,
    action: Action,
) -> Result<(ProjectRef, PoolConnection<sqlx::Postgres>)> {
    let project = access::resolve(&state.pool, actor, key).await?;
    project.require(actor, action)?;
    Ok((project, state.pool.acquire().await?))
}

// ---- a story as cards, rows and the drawer show it

/// A story and what its card or row shows beside the row (FR-3.1.4, FR-3.1.7).
pub struct View {
    pub row: StoryRow,
    labels: Vec<Uuid>,
    subtasks_done: i64,
    subtasks_total: i64,
    blocked: bool,
    can_edit: bool,
    can_delete: bool,
}

pub async fn views(db: &mut PgConnection, actor: &Actor, project: &ProjectRef, rows: Vec<StoryRow>) -> Result<Vec<View>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let mut labels = store::labels(db, &ids).await?;
    let counts = store::subtask_counts(db, &ids).await?;
    let blocked = store::blocked(db, &ids).await?;
    let edit = project.require(actor, Action::EditContent).is_ok();
    let manage = project.require(actor, Action::ManageContent).is_ok();
    Ok(rows
        .into_iter()
        .map(|row| {
            let (done, total) = counts.get(&row.id).copied().unwrap_or_default();
            View {
                labels: labels.remove(&row.id).unwrap_or_default(),
                subtasks_done: done,
                subtasks_total: total,
                blocked: blocked.contains(&row.id),
                can_edit: edit && !row.deleted(),
                can_delete: manage && !row.deleted(),
                row,
            }
        })
        .collect())
}

pub async fn view(db: &mut PgConnection, actor: &Actor, project: &ProjectRef, row: StoryRow) -> Result<View> {
    Ok(views(db, actor, project, vec![row]).await?.remove(0))
}

fn status(text: &str) -> StoryStatus {
    text.parse().unwrap_or(StoryStatus::Idea)
}

fn priority_of(text: &str) -> StoryPriority {
    text.parse().unwrap_or(StoryPriority::Medium)
}

pub fn brief(key: &str, row: &StoryRow) -> StoryBrief {
    StoryBrief {
        id: row.id,
        number: row.number.into(),
        ref_: context::reference(key, row.number),
        state: if row.deleted() {
            StoryBriefState::Deleted
        } else {
            StoryBriefState::Active
        },
        status: (!row.erased()).then(|| status(&row.status)),
        title: row.title.clone(),
    }
}

#[derive(sqlx::FromRow)]
struct DocRow {
    id: Uuid,
    title: String,
    slug: Option<String>,
    state: String,
}

const DOC_REF: &str = "select d.id, d.title, s.slug::text as slug,
        case when d.deleted_at is not null then 'deleted' else d.state end as state
    from docs d left join doc_slugs s on s.doc_id = d.id and s.is_current";

fn doc_ref(d: DocRow) -> DocLinkRef {
    DocLinkRef {
        id: d.id,
        slug: d.slug,
        state: d.state.parse().unwrap_or(DocLinkRefState::Active),
        title: d.title,
    }
}

async fn doc_refs(db: &mut PgConnection, project: Uuid, ids: &[Uuid]) -> Result<HashMap<Uuid, DocLinkRef>> {
    let rows: Vec<DocRow> = sqlx::query_as(&format!("{DOC_REF} where d.project_id = $1 and d.id = any($2)"))
        .bind(project)
        .bind(ids)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(|d| (d.id, doc_ref(d))).collect())
}

/// Live docs whose body mentions the story (FR-2.6.7, FR-3.6.1).
async fn mentioned_in(db: &mut PgConnection, project: Uuid, story: Uuid) -> Result<Vec<DocLinkRef>> {
    let rows: Vec<DocRow> = sqlx::query_as(&format!(
        "{DOC_REF} where d.project_id = $1 and d.deleted_at is null and d.id in (select m.source_id from mentions m
         where m.project_id = $1 and m.source_type = 'doc' and m.target_type = 'story' and m.target_id = $2) order by d.title"
    ))
    .bind(project)
    .bind(story)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(doc_ref).collect())
}

/// Stories for a list: users, labels and tactics fetched once for the page.
pub async fn to_api(db: &mut PgConnection, project: &ProjectRef, views: Vec<View>, now: DateTime<Utc>) -> Result<Vec<Story>> {
    if views.is_empty() {
        return Ok(Vec::new());
    }
    let mut people: Vec<Uuid> = views
        .iter()
        .flat_map(|v| [v.row.assignee_id, v.row.reporter_id, v.row.updated_by])
        .flatten()
        .collect();
    people.sort();
    people.dedup();
    let people = users::briefs(&mut *db, &people).await?;
    let tactic_ids: Vec<Uuid> = views.iter().filter_map(|v| v.row.tactic_doc_id).collect();
    let tactics = doc_refs(db, project.id, &tactic_ids).await?;
    let all_labels: HashMap<Uuid, crate::api::Label> =
        labels::all(db, project.id).await?.into_iter().map(|l| (l.id, l)).collect();
    let today = context::today(&mut *db, project.id, now).await?;
    let user = |id: Option<Uuid>| id.and_then(|u| people.get(&u).cloned());
    Ok(views
        .into_iter()
        .map(|v| {
            let r = &v.row;
            let mut labels: Vec<crate::api::Label> = v.labels.iter().filter_map(|l| all_labels.get(l).cloned()).collect();
            labels.sort_by_key(|l| l.name.to_lowercase());
            let tactic = r.tactic_doc_id.map(|t| {
                tactics.get(&t).cloned().unwrap_or(DocLinkRef {
                    id: t,
                    slug: None,
                    state: DocLinkRefState::Deleted,
                    title: "Deleted doc".into(),
                })
            });
            Story {
                assignee: user(r.assignee_id),
                blocked: v.blocked,
                can_delete: v.can_delete,
                can_edit: v.can_edit,
                created_at: r.created_at,
                deleted_at: r.deleted_at,
                description: None,
                due_date: r.due_date,
                id: r.id,
                labels,
                last_edit_via: r.updated_via.clone(),
                last_editor: user(r.updated_by),
                links: Vec::new(),
                mentioned_in: Vec::new(),
                number: r.number.into(),
                overdue: Some(r.due_date.is_some_and(|d| !r.done() && d < today)),
                priority: priority_of(&r.priority),
                rank: Some(r.sort_key.clone()),
                ref_: context::reference(&project.key, r.number),
                reporter: user(r.reporter_id),
                sprint_id: r.sprint_id,
                state: if r.deleted() {
                    StoryState::Deleted
                } else {
                    StoryState::Active
                },
                status: status(&r.status),
                subtasks: Vec::new(),
                subtasks_done: v.subtasks_done,
                subtasks_total: v.subtasks_total,
                tactic,
                title: r.title().to_string(),
                updated_at: r.updated_at,
                version: r.version,
                waiting: None,
            }
        })
        .collect())
}

/// One story with its sub-tasks, links, description and the docs that mention it (FR-3.6.1).
pub async fn full(db: &mut PgConnection, project: &ProjectRef, v: View, now: DateTime<Utc>) -> Result<Story> {
    let row = v.row.clone();
    let mut story = to_api(db, project, vec![v], now).await?.remove(0);
    if row.erased() {
        return Ok(story);
    }
    story.subtasks = parts::subtasks_api(db, row.id).await?;
    story.links = parts::links_api(db, project, &row).await?;
    story.description = Some(blocks::markdown_of(db, &owner(project, &row)).await?);
    story.mentioned_in = mentioned_in(db, project.id, row.id).await?;
    Ok(story)
}

pub fn owner(project: &ProjectRef, row: &StoryRow) -> Owner {
    Owner::story(project.id, project.key.clone(), row.id)
}

fn respond(status: StatusCode, story: Story) -> Response {
    (status, [json::etag(story.version)], Json(story)).into_response()
}

/// The story as the caller now sees it, as a response.
pub async fn answer(work: &mut Work, row: StoryRow, status: StatusCode) -> Result<Response> {
    let v = view(&mut work.tx, &work.actor, &work.project, row).await?;
    let story = full(&mut work.tx, &work.project, v, work.now).await?;
    let story = super::approvals_waiting(&mut work.tx, &work.project, vec![story])
        .await?
        .remove(0);
    Ok(respond(status, story))
}

// ---- telling others

pub async fn publish(db: &mut PgConnection, project: Uuid, kind: &str, row: &StoryRow) -> Result<()> {
    let payload =
        json!({"id": row.id, "number": row.number, "version": row.version, "status": row.status, "sprintId": row.sprint_id});
    events::publish(db, Some(project), "story", kind, payload).await?;
    Ok(())
}

/// "Assigned" in the bell, never by email (FR-3.6.6). Not for assigning oneself.
pub async fn assigned(work: &mut Work, row: &StoryRow, to: Uuid) -> Result<()> {
    if Some(to) == work.actor.user_id {
        return Ok(());
    }
    let who: Option<String> = match work.actor.user_id {
        Some(me) => {
            sqlx::query_scalar("select display_name from users where id = $1")
                .bind(me)
                .fetch_optional(&mut *work.tx)
                .await?
        }
        None => None,
    };
    let reference = context::reference(&work.project.key, row.number);
    let text = format!(
        "{} assigned you {reference}: {}",
        who.as_deref().unwrap_or("Someone"),
        row.title()
    );
    let data = json!({"path": format!("/task/{reference}"), "targetType": "story", "targetId": row.id});
    notify::create(&mut work.tx, &[to], Some(work.project.id), "assigned", &text, data, work.now).await?;
    Ok(())
}

// ---- rules shared with the other story changes

pub fn check_version(row: &StoryRow, wanted: Option<i64>) -> Result<()> {
    match wanted {
        Some(v) if v != row.version => Err(ApiError::conflict("version.conflict").detail("The story changed since you read it")),
        _ => Ok(()),
    }
}

/// A story in a closed sprint is read-only (FR-3.4.12).
pub async fn require_editable(db: &mut PgConnection, row: &StoryRow) -> Result<()> {
    if let Some(sprint) = row.sprint_id
        && sprints::require(db, row.project_id, sprint, false).await?.closed()
    {
        return Err(ApiError::conflict("sprint.closed").detail("The story's sprint is closed"));
    }
    Ok(())
}

pub fn title(value: Option<&Value>) -> Result<String> {
    let text = value.and_then(Value::as_str).map(str::trim).unwrap_or("");
    if text.is_empty() {
        return Err(ApiError::rule("validation.title").detail("A story needs a title"));
    }
    if text.chars().count() > TITLE_MAX {
        return Err(ApiError::rule("validation.too_long").detail("A title has at most 200 characters"));
    }
    Ok(text.to_string())
}

fn priority(value: Option<&Value>) -> Result<String> {
    match value.and_then(Value::as_str) {
        Some(p) if context::PRIORITIES.contains(&p) => Ok(p.to_string()),
        _ => Err(ApiError::rule("validation.priority").detail("Priority is urgent, high, medium or low")),
    }
}

pub async fn require_member(db: &mut PgConnection, project: Uuid, user: Uuid) -> Result<()> {
    let member: bool = sqlx::query_scalar("select exists (select 1 from memberships where project_id = $1 and user_id = $2)")
        .bind(project)
        .bind(user)
        .fetch_one(db)
        .await?;
    if !member {
        return Err(ApiError::rule("story.assignee").detail("The assignee must be a member of this project"));
    }
    Ok(())
}

async fn require_tactic(db: &mut PgConnection, project: Uuid, tactic: Uuid) -> Result<()> {
    let ok: bool = sqlx::query_scalar(
        "select exists (select 1 from docs where project_id = $1 and id = $2 and type = 'tactic' and deleted_at is null)",
    )
    .bind(project)
    .bind(tactic)
    .fetch_one(db)
    .await?;
    if !ok {
        return Err(ApiError::rule("story.tactic").detail("The tactic must be a tactic doc in this project"));
    }
    Ok(())
}

async fn require_label(db: &mut PgConnection, project: Uuid, label: Uuid) -> Result<()> {
    let ok: bool = sqlx::query_scalar("select exists (select 1 from labels where project_id = $1 and id = $2)")
        .bind(project)
        .bind(label)
        .fetch_one(db)
        .await?;
    if !ok {
        return Err(ApiError::rule("story.label").detail(format!("Unknown label {label}")));
    }
    Ok(())
}

async fn set_labels(db: &mut PgConnection, row: &StoryRow, labels: &[Uuid]) -> Result<()> {
    sqlx::query("delete from story_labels where story_id = $1")
        .bind(row.id)
        .execute(&mut *db)
        .await?;
    sqlx::query("insert into story_labels (project_id, story_id, label_id) select $1, $2, unnest($3::uuid[])")
        .bind(row.project_id)
        .bind(row.id)
        .bind(labels)
        .execute(db)
        .await?;
    Ok(())
}

fn uuid_of(value: &Value, field: &'static str, code: &'static str) -> Result<Option<Uuid>> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => Uuid::parse_str(s)
            .map(Some)
            .map_err(|_| ApiError::rule(code).detail(format!("{field} must be a UUID"))),
        _ => Err(ApiError::rule(code).detail(format!("{field} must be a UUID"))),
    }
}

fn date_of(value: &Value) -> Result<Option<NaiveDate>> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => s
            .parse()
            .map(Some)
            .map_err(|_| ApiError::rule("validation.dueDate").detail("dueDate is a date such as 2026-12-31")),
        _ => Err(ApiError::rule("validation.dueDate").detail("dueDate is a date such as 2026-12-31")),
    }
}

/// Bottom of its list, right under `after`, or `top` (FR-3.3.7).
pub async fn rank_for(work: &mut Work, sprint: Option<Uuid>, after: Option<&str>, except: Option<Uuid>) -> Result<String> {
    let project = work.project.id;
    match after.map(str::trim).filter(|a| !a.is_empty()) {
        None => store::bottom_key(&mut work.tx, project, sprint).await,
        Some("top") => store::top_key(&mut work.tx, project, sprint).await,
        Some(reference) => {
            let above = store::require(&mut work.tx, project, reference, Scope::Live, false, work.now).await?;
            if above.sprint_id != sprint {
                return Err(ApiError::rule("story.rank").detail(format!("{} is not in the same list", above.number)));
            }
            store::key_after(&mut work.tx, project, sprint, &above.sort_key, except).await
        }
    }
}

// ---- the list (FR-3.3.1, FR-3.3.3, FR-3.7.5)

/// The list's filters as given: names, handles and IDs not yet looked up.
#[derive(Default)]
pub struct Filters {
    pub sprint: Option<String>,
    pub statuses: Vec<String>,
    pub priorities: Vec<String>,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub tactics: Vec<String>,
    pub text: Option<String>,
    pub saved: Option<Uuid>,
}

fn sprint_id(text: &str) -> Result<Uuid> {
    Uuid::parse_str(text).map_err(|_| ApiError::rule("validation.sprint").detail(format!("Not a sprint ID: {text}")))
}

/// Names and handles to IDs, a saved filter merged in (FR-3.3.3, FR-3.3.5).
pub async fn query(db: &mut PgConnection, project: Uuid, input: Filters, now: DateTime<Utc>) -> Result<store::Query> {
    let mut f = input;
    if let Some(saved) = f.saved {
        let s = super::filters::require(db, project, saved).await?;
        f.statuses.extend(s.statuses);
        f.priorities.extend(s.priorities);
        f.labels.extend(s.labels);
        f.assignees.extend(s.assignees);
        f.tactics.extend(s.tactics);
        if f.text.as_deref().is_none_or(|t| t.trim().is_empty()) {
            f.text = s.text;
        }
    }
    for s in &f.statuses {
        if !context::STATUSES.contains(&s.as_str()) {
            return Err(ApiError::rule("validation.status").detail(format!("Unknown status {s}")));
        }
    }
    for p in &f.priorities {
        if !context::PRIORITIES.contains(&p.as_str()) {
            return Err(ApiError::rule("validation.priority").detail(format!("Unknown priority {p}")));
        }
    }
    let mut query = store::Query::default();
    for l in &f.labels {
        let id = match Uuid::parse_str(l) {
            Ok(id) => id,
            Err(_) => sqlx::query_scalar("select id from labels where project_id = $1 and name = $2::citext")
                .bind(project)
                .bind(l)
                .fetch_optional(&mut *db)
                .await?
                .ok_or_else(|| ApiError::rule("validation.label").detail(format!("No label named {l}")))?,
        };
        query.labels.push(id);
    }
    for a in &f.assignees {
        if a == "none" {
            query.no_assignee = true;
            continue;
        }
        let id = match Uuid::parse_str(a) {
            Ok(id) => id,
            Err(_) => {
                let handle = a.strip_prefix('@').unwrap_or(a);
                sqlx::query_scalar("select id from users where handle = $1::citext")
                    .bind(handle)
                    .fetch_optional(&mut *db)
                    .await?
                    .ok_or_else(|| ApiError::rule("validation.assignee").detail(format!("No user @{handle}")))?
            }
        };
        query.assignees.push(id);
    }
    for t in &f.tactics {
        if t == "none" {
            query.no_tactic = true;
        } else {
            query.tactics.push(
                Uuid::parse_str(t).map_err(|_| ApiError::rule("validation.tactic").detail(format!("Not a tactic ID: {t}")))?,
            );
        }
    }
    if let Some(text) = f.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let looks_numbered = text.bytes().all(|b| b.is_ascii_digit())
            || text
                .rsplit_once('-')
                .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if looks_numbered && let Some(hit) = store::find(db, project, text, Scope::Live, false, now).await? {
            query.number = Some(hit.number);
        }
        query.text = Some(text.to_string());
    }
    query.sprint = match f.sprint.as_deref() {
        None => None,
        Some("none") => Some(None),
        Some(s) => Some(Some(sprint_id(s)?)),
    };
    query.statuses = f.statuses;
    query.priorities = f.priorities;
    dedup(&mut query.statuses);
    dedup(&mut query.priorities);
    dedup(&mut query.labels);
    dedup(&mut query.assignees);
    dedup(&mut query.tactics);
    Ok(query)
}

fn dedup<T: PartialEq + Clone>(list: &mut Vec<T>) {
    let mut seen: Vec<T> = Vec::new();
    list.retain(|x| {
        if seen.contains(x) {
            false
        } else {
            seen.push(x.clone());
            true
        }
    });
}

/// `name=a&name=b` and `name=a,b` both give `[a, b]`.
pub fn params(raw: Option<&str>) -> Result<Vec<(String, String)>> {
    serde_urlencoded::from_str::<Vec<(String, String)>>(raw.unwrap_or(""))
        .map_err(|_| ApiError::rule("validation.query").detail("The query string is not readable"))
}

pub fn many(params: &[(String, String)], name: &str) -> Vec<String> {
    params
        .iter()
        .filter(|(k, _)| k == name || k == &format!("{name}[]"))
        .flat_map(|(_, v)| v.split(','))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect()
}

pub fn one<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<StoryPage>> {
    let params = params(raw.as_deref())?;
    let limit = match one(&params, "limit") {
        None => 50,
        Some(text) => text
            .parse::<i64>()
            .ok()
            .filter(|n| (1..=200).contains(n))
            .ok_or_else(|| ApiError::invalid_field("limit", "range"))?,
    };
    let saved = one(&params, "filter")
        .filter(|f| !f.is_empty())
        .map(|f| Uuid::parse_str(f).map_err(|_| ApiError::invalid_field("filter", "format")))
        .transpose()?;
    let filters = Filters {
        sprint: one(&params, "sprint").filter(|s| !s.is_empty()).map(String::from),
        statuses: many(&params, "status"),
        priorities: many(&params, "priority"),
        labels: many(&params, "label"),
        assignees: many(&params, "assignee"),
        tactics: many(&params, "tactic"),
        text: one(&params, "q").map(String::from),
        saved,
    };
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let now = state.clock.now();
    let query = query(&mut db, project.id, filters, now).await?;
    let page = store::list(&mut db, project.id, &query, one(&params, "cursor"), limit).await?;
    let views = views(&mut db, &actor, &project, page.rows).await?;
    let items = to_api(&mut db, &project, views, now).await?;
    let items = super::approvals_waiting(&mut db, &project, items).await?;
    Ok(Json(StoryPage {
        items,
        next_cursor: page.next,
    }))
}

// ---- read

pub async fn get(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, reference)): Path<(String, String)>,
) -> Result<Response> {
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let now = state.clock.now();
    let row = store::require(&mut db, project.id, &reference, Scope::WithDeleted, false, now).await?;
    let v = view(&mut db, &actor, &project, row).await?;
    let story = full(&mut db, &project, v, now).await?;
    let story = super::approvals_waiting(&mut db, &project, vec![story]).await?.remove(0);
    Ok(respond(StatusCode::OK, story))
}

/// Live stories counted by status and priority: the backlog (`none`), one sprint, or all (Task overview).
pub async fn summary(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<StorySummary>> {
    let params = params(raw.as_deref())?;
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let sprint: Option<Option<Uuid>> = match one(&params, "sprint").filter(|s| !s.trim().is_empty()) {
        None => None,
        Some("none") => Some(None),
        Some(s) => Some(Some(sprint_id(s)?)),
    };
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "select status, priority, count(*) from stories where project_id = $1 and deleted_at is null
         and ($2 = false or sprint_id is not distinct from $3) group by status, priority",
    )
    .bind(project.id)
    .bind(sprint.is_some())
    .bind(sprint.flatten())
    .fetch_all(&mut *db)
    .await?;
    let mut by_status: HashMap<String, i64> = context::STATUSES.iter().map(|s| (s.to_string(), 0)).collect();
    let mut by_priority: HashMap<String, i64> = context::PRIORITIES.iter().map(|s| (s.to_string(), 0)).collect();
    let mut total = 0;
    for (s, p, n) in rows {
        *by_status.entry(s).or_default() += n;
        *by_priority.entry(p).or_default() += n;
        total += n;
    }
    Ok(Json(StorySummary {
        by_priority,
        by_status,
        total,
    }))
}

/// The seven statuses with the gate each is entered through (FR-3.2.1).
pub async fn statuses(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<StatusList>> {
    reading(&state, &actor, &key, Action::Read).await?;
    let items = context::STATUSES
        .iter()
        .map(|s| {
            let gate = context::gate_into(s);
            let mut label = s.to_string();
            label[..1].make_ascii_uppercase();
            StatusListItemsItem {
                gate: (gate > 0).then_some(gate),
                label,
                status: status(s),
            }
        })
        .collect();
    Ok(Json(StatusList { items }))
}

// ---- create (FR-3.1.1, FR-3.3.7)

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(input): StrictJson<StoryCreate>,
) -> Result<Response> {
    super::sized("title", &input.title, 1, TITLE_MAX)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = work.project.id;
    let title = title(Some(&Value::String(input.title.clone())))?;
    if input.description.as_deref().is_some_and(|d| d.len() > DESCRIPTION_MAX) {
        return Err(ApiError::rule("validation.too_long").detail("A description has at most 1 MB of Markdown"));
    }
    if let Some(sprint) = input.sprint_id {
        sprints::require_open(&mut work.tx, project, sprint).await?;
    }
    let priority = input.priority.map(|p| p.to_string()).unwrap_or_else(|| "medium".into());
    if let Some(user) = input.assignee_id {
        require_member(&mut work.tx, project, user).await?;
    }
    if let Some(tactic) = input.tactic_id {
        require_tactic(&mut work.tx, project, tactic).await?;
    }
    let mut labels = input.labels.clone();
    dedup(&mut labels);
    for label in &labels {
        require_label(&mut work.tx, project, *label).await?;
    }
    let rank = rank_for(&mut work, input.sprint_id, input.after.as_deref(), None).await?;
    let number: i32 = sqlx::query_scalar("update projects set story_seq = story_seq + 1 where id = $1 returning story_seq")
        .bind(project)
        .fetch_one(&mut *work.tx)
        .await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "insert into stories (id, project_id, number, title, status, sprint_id, sort_key, assignee_id, priority, due_date,
                              tactic_doc_id, reporter_id, created_at, updated_by, updated_at, updated_via)
         values ($1, $2, $3, $4, 'idea', $5, $6, $7, $8, $9, $10, $11, $12, $11, $12, $13)",
    )
    .bind(id)
    .bind(project)
    .bind(number)
    .bind(&title)
    .bind(input.sprint_id)
    .bind(&rank)
    .bind(input.assignee_id)
    .bind(&priority)
    .bind(input.due_date)
    .bind(input.tactic_id)
    .bind(work.actor.user_id)
    .bind(work.now)
    .bind(work.via())
    .execute(&mut *work.tx)
    .await?;
    let row = store::by_id(&mut work.tx, project, id).await?;
    set_labels(&mut work.tx, &row, &labels).await?;
    if let Some(text) = input.description.as_deref() {
        blocks::append_markdown(&mut work.tx, &owner(&work.project, &row), text, work.now).await?;
    }
    let mut data = json!({"status": "idea"});
    if let Some(sprint) = input.sprint_id {
        data["sprint"] = json!(sprint);
    }
    work.history(id, "created", data).await?;
    publish(&mut work.tx, project, "story.created", &row).await?;
    if let Some(to) = input.assignee_id {
        assigned(&mut work, &row, to).await?;
    }
    let reply = answer(&mut work, row, StatusCode::CREATED).await?;
    work.tx.commit().await?;
    let mut reply = reply;
    let location = format!("stories/{number}");
    reply.headers_mut().insert(header::LOCATION, location.parse().expect("ascii"));
    Ok(reply)
}

// ---- change fields (FR-3.6.2): a JSON Merge Patch

fn change(from: impl Into<Value>, to: impl Into<Value>) -> Value {
    let text = |v: Value| match v {
        Value::Null => Value::Null,
        Value::String(s) => Value::String(s),
        other => Value::String(other.to_string()),
    };
    json!({"from": text(from.into()), "to": text(to.into())})
}

pub async fn patch(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
    headers: HeaderMap,
    StrictJson(body): StrictJson<Map<String, Value>>,
) -> Result<Response> {
    let wanted = json::if_match(&headers)?;
    let mut work = Work::begin(&state, actor, ip, &key, Action::EditContent).await?;
    for field in body.keys() {
        if !PATCHABLE.contains(&field.as_str()) {
            return Err(ApiError::rule("validation.unknown_field")
                .detail(format!("Unknown field {field}"))
                .field(field.clone(), "validation.unknown_field"));
        }
    }
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    check_version(&row, wanted)?;
    require_editable(&mut work.tx, &row).await?;
    let mut sets = Vec::new();
    let mut changes = Map::new();
    if body.contains_key("title") {
        let t = title(body.get("title"))?;
        if t != row.title() {
            changes.insert("title".into(), change(row.title(), t.clone()));
            sets.push(Set::Text("title", Some(t)));
        }
    }
    if body.contains_key("priority") {
        let p = priority(body.get("priority"))?;
        if p != row.priority {
            changes.insert("priority".into(), change(row.priority.clone(), p.clone()));
            sets.push(Set::Text("priority", Some(p)));
        }
    }
    let mut new_assignee = None;
    if let Some(value) = body.get("assigneeId") {
        let a = uuid_of(value, "assigneeId", "validation.assigneeId")?;
        if let Some(user) = a {
            require_member(&mut work.tx, project, user).await?;
        }
        if a != row.assignee_id {
            changes.insert("assignee".into(), change(json!(row.assignee_id), json!(a)));
            sets.push(Set::Id("assignee_id", a));
            new_assignee = a;
        }
    }
    if let Some(value) = body.get("dueDate") {
        let d = date_of(value)?;
        if d != row.due_date {
            changes.insert("dueDate".into(), change(json!(row.due_date), json!(d)));
            sets.push(Set::Date("due_date", d));
        }
    }
    if let Some(value) = body.get("tacticId") {
        let t = uuid_of(value, "tacticId", "validation.tacticId")?;
        if let Some(tactic) = t
            && Some(tactic) != row.tactic_doc_id
        {
            require_tactic(&mut work.tx, project, tactic).await?;
        }
        if t != row.tactic_doc_id {
            changes.insert("tactic".into(), change(json!(row.tactic_doc_id), json!(t)));
            sets.push(Set::Id("tactic_doc_id", t));
        }
    }
    let mut labels = None;
    if let Some(value) = body.get("labels") {
        let Value::Array(raw) = value else {
            return Err(ApiError::rule("validation.labels").detail("labels is a list of label IDs"));
        };
        let mut wanted: Vec<Uuid> = Vec::new();
        for item in raw {
            if let Some(id) = uuid_of(item, "labels", "validation.labels")? {
                wanted.push(id);
            }
        }
        dedup(&mut wanted);
        for label in &wanted {
            require_label(&mut work.tx, project, *label).await?;
        }
        let before: HashSet<Uuid> = store::labels(&mut work.tx, &[row.id])
            .await?
            .remove(&row.id)
            .unwrap_or_default()
            .into_iter()
            .collect();
        if before != wanted.iter().copied().collect::<HashSet<_>>() {
            let sorted = |ids: Vec<String>| {
                let mut ids = ids;
                ids.sort();
                ids
            };
            changes.insert(
                "labels".into(),
                json!({
                    "from": sorted(before.iter().map(Uuid::to_string).collect()),
                    "to": sorted(wanted.iter().map(Uuid::to_string).collect()),
                }),
            );
            labels = Some(wanted);
        }
    }
    if changes.is_empty() {
        return answer(&mut work, row, StatusCode::OK).await;
    }
    if let Some(labels) = &labels {
        set_labels(&mut work.tx, &row, labels).await?;
    }
    let after = store::update(&mut work.tx, &row, sets, &work.actor, work.now).await?;
    work.history(row.id, "updated", json!({"changes": changes})).await?;
    publish(&mut work.tx, project, "story.updated", &after).await?;
    if let Some(to) = new_assignee {
        assigned(&mut work, &after, to).await?;
    }
    let reply = answer(&mut work, after, StatusCode::OK).await?;
    work.tx.commit().await?;
    Ok(reply)
}

// ---- Trash (FR-3.1.10, FR-3.1.11)

pub async fn delete(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
) -> Result<StatusCode> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::Live, true, work.now).await?;
    sqlx::query("update stories set deleted_at = $2, deleted_by = $3, version = version + 1 where id = $1")
        .bind(row.id)
        .bind(work.now)
        .bind(work.actor.user_id)
        .execute(&mut *work.tx)
        .await?;
    // a pending approval goes with it (FR-3.2.13)
    sqlx::query(
        "update approvals set state = 'cancelled', decided_by = $2, decided_at = $3, note = 'Story deleted'
         where story_id = $1 and state = 'pending'",
    )
    .bind(row.id)
    .bind(work.actor.user_id)
    .bind(work.now)
    .execute(&mut *work.tx)
    .await?;
    work.history(row.id, "deleted", json!({})).await?;
    let data = json!({"ref": context::reference(&work.project.key, row.number), "title": row.title()});
    work.audit("story.deleted", "story", row.id, data).await?;
    let after = store::by_id(&mut work.tx, project, row.id).await?;
    publish(&mut work.tx, project, "story.deleted", &after).await?;
    work.tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn restore(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, reference)): Path<(String, String)>,
) -> Result<Response> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let project = work.project.id;
    let row = store::require(&mut work.tx, project, &reference, Scope::WithDeleted, true, work.now).await?;
    if !row.deleted() {
        return answer(&mut work, row, StatusCode::OK).await;
    }
    sqlx::query("update stories set deleted_at = null, deleted_by = null, version = version + 1 where id = $1")
        .bind(row.id)
        .execute(&mut *work.tx)
        .await?;
    work.history(row.id, "restored", json!({})).await?;
    let data = json!({"ref": context::reference(&work.project.key, row.number)});
    work.audit("story.restored", "story", row.id, data).await?;
    let after = store::by_id(&mut work.tx, project, row.id).await?;
    publish(&mut work.tx, project, "story.restored", &after).await?;
    let reply = answer(&mut work, after, StatusCode::OK).await?;
    work.tx.commit().await?;
    Ok(reply)
}

/// One story of a CSV import (FR-3.8): the fields as checked, kept as the file gives them.
pub struct Imported {
    pub title: String,
    pub description: Option<String>,
    pub status: String,
    pub assignee: Option<Uuid>,
    pub priority: String,
    pub due_date: Option<NaiveDate>,
    pub tactic: Option<Uuid>,
    pub labels: Vec<Uuid>,
    pub vikunja_id: Option<String>,
}

/// Makes one story at the bottom of the backlog, with its history saying "Imported" and no approval asked for.
pub async fn import_one(
    db: &mut PgConnection,
    project: &ProjectRef,
    actor: &Actor,
    story: &Imported,
    file: &str,
    now: DateTime<Utc>,
) -> Result<(Uuid, i32)> {
    let rank = store::bottom_key(db, project.id, None).await?;
    let number: i32 = sqlx::query_scalar("update projects set story_seq = story_seq + 1 where id = $1 returning story_seq")
        .bind(project.id)
        .fetch_one(&mut *db)
        .await?;
    let id = Uuid::new_v4();
    let done = (story.status == "done").then_some(now);
    sqlx::query(
        "insert into stories (id, project_id, number, title, status, sprint_id, sort_key, assignee_id, priority, due_date,
                              tactic_doc_id, reporter_id, created_at, updated_by, updated_at, updated_via, done_at, vikunja_id)
         values ($1, $2, $3, $4, $5, null, $6, $7, $8, $9, $10, $11, $12, $11, $12, $13, $14, $15)",
    )
    .bind(id)
    .bind(project.id)
    .bind(number)
    .bind(&story.title)
    .bind(&story.status)
    .bind(&rank)
    .bind(story.assignee)
    .bind(&story.priority)
    .bind(story.due_date)
    .bind(story.tactic)
    .bind(actor.user_id)
    .bind(now)
    .bind(actor.token.as_ref().map(|t| t.name.clone()))
    .bind(done)
    .bind(&story.vikunja_id)
    .execute(&mut *db)
    .await?;
    let row = store::by_id(db, project.id, id).await?;
    set_labels(db, &row, &story.labels).await?;
    if let Some(text) = story.description.as_deref() {
        blocks::append_markdown(db, &owner(project, &row), text, now).await?;
    }
    let mut data = json!({"status": story.status, "file": file});
    if let Some(v) = &story.vikunja_id {
        data["vikunjaId"] = json!(v);
    }
    super::activity::add(db, project.id, id, actor, "imported", data, now).await?;
    publish(db, project.id, "story.created", &row).await?;
    Ok((id, number))
}
