//! Changes to the tree: create, rename, change type, move, new daily and ratify. Each is checked by the guard, audited
//! and announced in its own transaction.
use super::doc::{self, Doc};
use super::{guard, history, mentions, slugs, templates};
use crate::api::{CycleFields, DocCreate, DocMove, DocType, DocUpdate};
use crate::blocks::{self, Owner};
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::{self, StrictJson};
use crate::platform::sort_keys;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{self, Action, ProjectRef};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{PgConnection, Postgres, Transaction};
use std::net::IpAddr;
use uuid::Uuid;

/// A body given at create is capped like a write.
pub(crate) const MAX_MARKDOWN: usize = 1_000_000;

/// One change by one caller: the project they may edit, and the transaction the change happens in.
pub struct Change {
    pub tx: Transaction<'static, Postgres>,
    pub project: ProjectRef,
    pub actor: Actor,
    pub ip: IpAddr,
    pub now: DateTime<Utc>,
}

impl Change {
    pub async fn begin(state: &AppState, actor: Actor, ip: IpAddr, key: &str, action: Action) -> Result<Change> {
        let project = access::resolve(&state.pool, &actor, key).await?;
        project.require(&actor, action)?;
        Ok(Change {
            tx: state.pool.begin().await?,
            project,
            actor,
            ip,
            now: state.clock.now(),
        })
    }

    pub async fn record(&mut self, action: &str, doc: Uuid, data: Value) -> Result<()> {
        audit::Entry::new(Some(&self.actor), action)
            .project(self.project.id)
            .target("doc", doc)
            .data(data)
            .ip(self.ip)
            .record(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// The doc as it is now.
    pub async fn reread(&mut self, id: Uuid) -> Result<Doc> {
        doc::by_id(&mut self.tx, self.project.id, id)
            .await?
            .ok_or_else(ApiError::not_found)
    }

    /// The new doc's first blocks.
    pub(crate) async fn body(&mut self, doc: Uuid, markdown: &str) -> Result<()> {
        let owner = Owner::doc(self.project.id, self.project.key.clone(), doc);
        blocks::append_markdown(&mut self.tx, &owner, markdown, self.now).await
    }

    /// Records who changed the doc last, and gives it a new version.
    pub async fn touch(&mut self, id: Uuid) -> Result<()> {
        sqlx::query("update docs set updated_by = $2, updated_via = $3, updated_at = $4, version = version + 1 where id = $1")
            .bind(id)
            .bind(self.actor.user_id)
            .bind(doc::via(&self.actor))
            .bind(self.now)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// As [`touch`], for a change to what the doc says: a ratified doc goes back to Draft, and remembers who did it.
    /// Returns whether it did.
    pub async fn edit(&mut self, doc: &Doc) -> Result<bool> {
        self.touch(doc.id).await?;
        if doc.status.as_deref() != Some("ratified") {
            return Ok(false);
        }
        sqlx::query(
            "update docs set status = 'draft', ratified_by = null, ratified_at = null, drafted_by = $2, drafted_at = $3
             where id = $1",
        )
        .bind(doc.id)
        .bind(self.actor.user_id)
        .bind(self.now)
        .execute(&mut *self.tx)
        .await?;
        Ok(true)
    }

    /// Commits, and answers with the doc as the caller now sees it.
    pub async fn finish(mut self, id: Uuid) -> Result<Response> {
        let doc = self.reread(id).await?;
        let view = doc::view(&mut self.tx, &self.actor, &self.project, &doc).await?;
        self.tx.commit().await?;
        Ok(doc::respond(view))
    }
}

/// A new doc's place: a parent doc, or the root of the chain or the free area.
pub(crate) struct Place {
    pub(crate) parent: Option<Doc>,
    pub(crate) area: String,
}

impl Place {
    pub(crate) fn parent_id(&self) -> Option<Uuid> {
        self.parent.as_ref().map(|p| p.id)
    }

    pub(crate) fn parent_type(&self) -> Result<Option<DocType>> {
        self.parent.as_ref().map(Doc::doc_type).transpose()
    }

    pub(crate) fn fits(&self, of: DocType) -> Result<()> {
        let root = self.parent.is_none().then_some(self.area.as_str());
        guard::require_fits(of, self.parent_type()?, root)
    }
}

pub(crate) async fn place(db: &mut PgConnection, project: Uuid, parent: Option<Uuid>, root: Option<String>) -> Result<Place> {
    if let Some(id) = parent {
        let parent = doc::by_id(db, project, id)
            .await?
            .filter(|d| !d.deleted())
            .ok_or_else(|| ApiError::rule("parent.gone").detail("The parent doc does not exist"))?;
        if parent.archived() {
            return Err(ApiError::conflict("doc.archived").detail("The parent doc is archived"));
        }
        return Ok(Place {
            area: parent.area.clone(),
            parent: Some(parent),
        });
    }
    let area =
        root.ok_or_else(|| ApiError::rule("validation.required").detail("Name a parent doc, or the chain or free root"))?;
    Ok(Place { parent: None, area })
}

fn subdocs_come_with_cycles() -> ApiError {
    guard::refuse("Cycle sub-docs are made with their cycle; add a daily with New daily")
}

/// The next Plan or Cycle number of the project. It returns with the transaction if the create fails.
async fn next_number(db: &mut PgConnection, project: Uuid, of: DocType) -> Result<i32> {
    let sql = if of == DocType::Plan {
        "update projects set plan_seq = plan_seq + 1 where id = $1 returning plan_seq - 1"
    } else {
        "update projects set cycle_seq = cycle_seq + 1 where id = $1 returning cycle_seq - 1"
    };
    Ok(sqlx::query_scalar(sql).bind(project).fetch_one(db).await?)
}

/// `title` without a leading "<word> N" and what separates it from the name.
fn unprefixed<'a>(title: &'a str, word: &str, colon_needed: bool) -> &'a str {
    let Some(rest) = title.strip_prefix(word) else {
        return title;
    };
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if after.len() == rest.len() {
        return title;
    }
    match after.strip_prefix(':') {
        Some(name) => name.trim_start(),
        None if !colon_needed => after.trim_start(),
        None => title,
    }
}

/// What a new doc will be: its place, type, number and full title, checked by the guard.
async fn draft(change: &mut Change, request: &DocCreate) -> Result<(Place, DocType, Option<i32>, String)> {
    let root = request.root.map(|r| r.to_string());
    let place = place(&mut change.tx, change.project.id, request.parent_id, root).await?;
    let of = match request.type_ {
        Some(named) => named,
        None => match place.parent_type()? {
            None if place.area == "chain" => DocType::Pillar,
            None => DocType::Free,
            Some(parent) => guard::child_type(parent).ok_or_else(subdocs_come_with_cycles)?,
        },
    };
    if of == DocType::Subdoc {
        return Err(subdocs_come_with_cycles());
    }
    place.fits(of)?;
    let mut title = request.title.as_deref().unwrap_or("").trim().to_string();
    let mut number = None;
    if matches!(of, DocType::Plan | DocType::Cycle) {
        let n = next_number(&mut change.tx, change.project.id, of).await?;
        number = Some(n);
        title = if of == DocType::Plan {
            let name = unprefixed(&title, "Plan ", false);
            if name.is_empty() {
                format!("Plan {n}")
            } else {
                format!("Plan {n}: {name}")
            }
        } else {
            let name = unprefixed(&title, "Cycle ", true);
            if !guard::is_cycle_name(name) {
                return Err(ApiError::rule("guard.title").detail(
                    "A cycle is titled \"Cycle N: YYMMDD-slug\"; give the YYMMDD-slug part, for example 261214-runbooks",
                ));
            }
            format!("Cycle {n}: {name}")
        };
    }
    guard::require_title(of, number, &title)?;
    Ok((place, of, number, title))
}

pub(crate) struct New<'a> {
    pub(crate) parent: Option<Uuid>,
    pub(crate) of: DocType,
    pub(crate) subdoc_kind: Option<&'a str>,
    pub(crate) number: Option<i32>,
    pub(crate) title: &'a str,
    pub(crate) sort_key: String,
}

/// The row, its slug, the audit entry and the event. The caller has checked the guard and the title.
pub(crate) async fn insert(change: &mut Change, new: New<'_>) -> Result<Doc> {
    let id = Uuid::new_v4();
    let area = if new.of == DocType::Free { "free" } else { "chain" };
    sqlx::query(
        "insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, status,
                           created_by, created_at, updated_by, updated_at, updated_via)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $11, $12, $13)",
    )
    .bind(id)
    .bind(change.project.id)
    .bind(area)
    .bind(new.parent)
    .bind(new.of.to_string())
    .bind(new.subdoc_kind)
    .bind(new.number)
    .bind(new.title)
    .bind(new.sort_key)
    .bind(guard::has_status(new.of).then_some("draft"))
    .bind(change.actor.user_id)
    .bind(change.now)
    .bind(doc::via(&change.actor))
    .execute(&mut *change.tx)
    .await?;
    slugs::assign(&mut change.tx, change.project.id, id, new.title).await?;
    change
        .record("doc.created", id, json!({"title": new.title, "type": new.of.to_string()}))
        .await?;
    let created = change.reread(id).await?;
    doc::publish(&mut change.tx, &created, "doc.created").await?;
    Ok(created)
}

/// The key after the last sibling, so a new doc goes at the end.
pub(crate) async fn last_key(db: &mut PgConnection, project: Uuid, parent: Option<Uuid>, area: &str) -> Result<String> {
    let last: Option<String> = sqlx::query_scalar(
        "select max(sort_key) from docs where project_id = $1 and parent_id is not distinct from $2
         and ($2::uuid is not null or area = $3)",
    )
    .bind(project)
    .bind(parent)
    .bind(area)
    .fetch_one(db)
    .await?;
    Ok(sort_keys::between(last.as_deref(), None))
}

fn subdoc_title(kind: &str) -> String {
    let mut title = kind.to_string();
    title[..1].make_ascii_uppercase();
    title
}

fn only_cycles() -> ApiError {
    ApiError::rule("cycle.only").detail("Only a cycle has dates and a goal")
}

/// A cycle's dates and goal as given: a blank goal is none, at most 2,000 characters, the end not before the start.
fn cycle_input(fields: &CycleFields) -> Result<CycleFields> {
    let goal = fields.goal.as_deref().map(str::trim).filter(|g| !g.is_empty());
    if goal.is_some_and(|g| g.encode_utf16().count() > 2000) {
        return Err(ApiError::rule("validation.too_long").detail("A goal has at most 2,000 characters"));
    }
    if let (Some(start), Some(end)) = (fields.start, fields.end)
        && end < start
    {
        return Err(ApiError::rule("cycle.dates").detail("The end date is before the start date"));
    }
    Ok(CycleFields {
        start: fields.start,
        end: fields.end,
        goal: goal.map(String::from),
    })
}

/// A cycle's dates and goal (FR-2.6.3): its sprint reads them, so they change there too. Like any edit, it returns a
/// ratified cycle to Draft (FR-2.2.11); a running sprint goes on (FR-2.6.10).
async fn set_cycle(change: &mut Change, id: Uuid, fields: &CycleFields) -> Result<()> {
    let found = change.reread(id).await?;
    if found.doc_type()? != DocType::Cycle {
        return Err(only_cycles());
    }
    let c = cycle_input(fields)?;
    if c.start == found.cycle_start && c.end == found.cycle_end && c.goal == found.goal {
        return Ok(());
    }
    sqlx::query("update docs set cycle_start = $2, cycle_end = $3, goal = $4 where id = $1")
        .bind(id)
        .bind(c.start)
        .bind(c.end)
        .bind(&c.goal)
        .execute(&mut *change.tx)
        .await?;
    let drafted = change.edit(&found).await?;
    let data = json!({
        "from": {"start": found.cycle_start, "end": found.cycle_end, "goal": found.goal},
        "to": {"start": c.start, "end": c.end, "goal": c.goal},
    });
    change.record("doc.cycle_changed", id, data).await?;
    let changed = change.reread(id).await?;
    doc::publish(&mut change.tx, &changed, "doc.updated").await?;
    if drafted {
        doc::publish_status(&mut change.tx, &changed, change.actor.user_id).await?;
    }
    Ok(())
}

/// The body is the given Markdown, or else the type's template. A cycle comes with its six fixed sub-docs.
pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(request): StrictJson<DocCreate>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let created = make(&mut change, request).await?;
    let location = format!("docs/{created}");
    let response = change.finish(created).await?;
    Ok((StatusCode::CREATED, [(header::LOCATION, location)], response).into_response())
}

/// A new sprint's cycle doc, under its plan (FR-2.6.1): the sprint comes with it.
pub async fn create_cycle(change: &mut Change, plan: Option<Uuid>, name: &str, fields: CycleFields) -> Result<Uuid> {
    let Some(plan) = plan else {
        return Err(ApiError::rule("sprint.no_plan").detail("A sprint is made with its cycle doc, under a plan; choose the plan"));
    };
    let request = DocCreate {
        cycle: Some(fields),
        markdown: None,
        parent_id: Some(plan),
        root: None,
        title: Some(name.to_string()),
        type_: Some(DocType::Cycle),
    };
    make(change, request).await
}

async fn make(change: &mut Change, request: DocCreate) -> Result<Uuid> {
    if request
        .markdown
        .as_deref()
        .is_some_and(|m| m.encode_utf16().count() > MAX_MARKDOWN)
    {
        return Err(ApiError::rule("validation.too_long").detail("A doc has at most 1 MB of Markdown"));
    }
    let (place, of, number, title) = draft(change, &request).await?;
    let cycle = match &request.cycle {
        Some(_) if of != DocType::Cycle => return Err(only_cycles()),
        Some(fields) => Some(cycle_input(fields)?),
        None => None,
    };
    let parent = place.parent_id();
    let sort_key = last_key(&mut change.tx, change.project.id, parent, &place.area).await?;
    let new = New {
        parent,
        of,
        subdoc_kind: None,
        number,
        title: &title,
        sort_key,
    };
    let created = insert(change, new).await?;
    let given = request.markdown.is_some();
    let markdown = match request.markdown {
        Some(markdown) => markdown,
        None => templates::markdown_for(&mut change.tx, change.project.id, of, None).await?,
    };
    change.body(created.id, &markdown).await?;
    // a body given at create names people at once; a template names nobody
    if given {
        let owner = super::owner(&created, &change.project.key);
        mentions::rebuild_doc(&mut change.tx, &owner, change.now).await?;
    }
    if of == DocType::Cycle {
        for kind in guard::FIXED_SUBDOCS {
            add_subdoc(change, created.id, kind, None, &subdoc_title(kind), None).await?;
        }
        if let Some(c) = &cycle {
            sqlx::query("update docs set cycle_start = $2, cycle_end = $3, goal = $4 where id = $1")
                .bind(created.id)
                .bind(c.start)
                .bind(c.end)
                .bind(&c.goal)
                .execute(&mut *change.tx)
                .await?;
        }
        // every cycle has its sprint, made in the same transaction (FR-2.6.2)
        crate::task::sprints::made_with_cycle(&mut change.tx, change.project.id, created.id).await?;
    }
    Ok(created.id)
}

async fn add_subdoc(
    change: &mut Change,
    cycle: Uuid,
    kind: &str,
    number: Option<i32>,
    title: &str,
    sort_key: Option<String>,
) -> Result<Doc> {
    let sort_key = match sort_key {
        Some(key) => key,
        None => last_key(&mut change.tx, change.project.id, Some(cycle), "chain").await?,
    };
    let markdown = templates::markdown_for(&mut change.tx, change.project.id, DocType::Subdoc, Some(kind)).await?;
    let new = New {
        parent: Some(cycle),
        of: DocType::Subdoc,
        subdoc_kind: Some(kind),
        number,
        title,
        sort_key,
    };
    let created = insert(change, new).await?;
    change.body(created.id, &markdown).await?;
    Ok(created)
}

/// The cycle's next "Daily NN", after the last daily and before Review.
pub async fn daily(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let cycle = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    if cycle.kind != "cycle" {
        return Err(guard::refuse("Dailies are added to a cycle"));
    }
    let (number, mut review, before): (i32, Option<String>, Option<String>) = sqlx::query_as(
        "select coalesce(max(number) filter (where subdoc_kind = 'daily'), 0) + 1,
                min(sort_key) filter (where subdoc_kind = 'review'),
                max(sort_key) filter (where subdoc_kind is distinct from 'review')
         from docs where project_id = $1 and parent_id = $2",
    )
    .bind(change.project.id)
    .bind(cycle.id)
    .fetch_one(&mut *change.tx)
    .await?;
    if number > 99 {
        return Err(ApiError::rule("guard.title").detail("A cycle has at most 99 dailies"));
    }
    // Review was moved up: go last
    if review
        .as_ref()
        .zip(before.as_ref())
        .is_some_and(|(review, before)| before > review)
    {
        review = None;
    }
    let sort_key = sort_keys::between(before.as_deref(), review.as_deref());
    let title = format!("Daily {number:02}");
    let created = add_subdoc(&mut change, cycle.id, "daily", Some(number), &title, Some(sort_key)).await?;
    let location = format!("../{}", created.id);
    let response = change.finish(created.id).await?;
    Ok((StatusCode::CREATED, [(header::LOCATION, location)], response).into_response())
}

/// A new title gives a new slug and keeps the old one as a redirect; a type change must still fit.
pub async fn update(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    headers: HeaderMap,
    StrictJson(update): StrictJson<DocUpdate>,
) -> Result<Response> {
    let wanted = json::if_match(&headers)?;
    if update
        .title
        .as_deref()
        .is_some_and(|t| t.is_empty() || t.encode_utf16().count() > 200)
    {
        return Err(ApiError::invalid_field("title", "size"));
    }
    if update.title.is_none() && update.type_.is_none() && update.cycle.is_none() {
        return super::tree::get(State(state), actor, Path((key, name)), HeaderMap::new()).await;
    }
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let found = doc::lock_editable(&mut change.tx, change.project.id, &name).await?;
    doc::check_version(&found, wanted)?;
    if let Some(to) = update.type_ {
        retype(&mut change, found.id, to).await?;
    }
    if let Some(title) = &update.title {
        rename(&mut change, found.id, title.trim()).await?;
    }
    if let Some(fields) = &update.cycle {
        set_cycle(&mut change, found.id, fields).await?;
    }
    change.finish(found.id).await
}

async fn rename(change: &mut Change, id: Uuid, title: &str) -> Result<()> {
    let found = change.reread(id).await?;
    if found.kind == "subdoc" {
        return Err(guard::fixed_subdoc("Cycle sub-docs keep their names"));
    }
    guard::require_title(found.doc_type()?, found.number, title)?;
    if title == found.title {
        return Ok(());
    }
    sqlx::query("update docs set title = $2 where id = $1")
        .bind(id)
        .bind(title)
        .execute(&mut *change.tx)
        .await?;
    let drafted = change.edit(&found).await?;
    slugs::assign(&mut change.tx, change.project.id, id, title).await?;
    change.record("doc.renamed", id, doc::change(found.title, title)).await?;
    let renamed = change.reread(id).await?;
    doc::publish(&mut change.tx, &renamed, "doc.updated").await?;
    if drafted {
        doc::publish_status(&mut change.tx, &renamed, change.actor.user_id).await?;
    }
    Ok(())
}

async fn retype(change: &mut Change, id: Uuid, to: DocType) -> Result<()> {
    let found = change.reread(id).await?;
    let from = found.doc_type()?;
    if to == from {
        return Ok(());
    }
    let parent = match found.parent_id {
        Some(parent) => doc::by_id(&mut change.tx, change.project.id, parent).await?,
        None => None,
    };
    let children: Vec<String> = sqlx::query_scalar(
        "select type from docs where project_id = $1 and parent_id = $2 and deleted_at is null order by sort_key",
    )
    .bind(change.project.id)
    .bind(id)
    .fetch_all(&mut *change.tx)
    .await?;
    let children = children.iter().map(|c| doc::parse(c)).collect::<Result<Vec<DocType>>>()?;
    let parent = parent.as_ref().map(Doc::doc_type).transpose()?;
    guard::require_retype(from, to, parent, &found.area, &children)?;
    sqlx::query(
        "update docs set type = $2, area = $3,
             status = case when $4 then coalesce(status, 'draft') end,
             ratified_by = case when $4 then ratified_by end, ratified_at = case when $4 then ratified_at end,
             drafted_by = case when $4 then drafted_by end, drafted_at = case when $4 then drafted_at end
         where id = $1",
    )
    .bind(id)
    .bind(to.to_string())
    .bind(if to == DocType::Free { "free" } else { "chain" })
    .bind(guard::has_status(to))
    .execute(&mut *change.tx)
    .await?;
    change.touch(id).await?;
    change
        .record("doc.retyped", id, doc::change(from.to_string(), to.to_string()))
        .await?;
    let retyped = change.reread(id).await?;
    doc::publish(&mut change.tx, &retyped, "doc.updated").await?;
    Ok(())
}

/// The siblings at a place, in order, without the doc itself. Equal keys are spread apart, so that there is always a
/// key between two of them.
async fn siblings(
    db: &mut PgConnection,
    project: Uuid,
    parent: Option<Uuid>,
    area: &str,
    except: Uuid,
) -> Result<Vec<(Uuid, String)>> {
    let mut rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, sort_key from docs where project_id = $1 and parent_id is not distinct from $2
         and ($2::uuid is not null or area = $3) and deleted_at is null and id <> $4 order by sort_key, id",
    )
    .bind(project)
    .bind(parent)
    .bind(area)
    .bind(except)
    .fetch_all(&mut *db)
    .await?;
    for i in 1..rows.len() {
        if rows[i].1 <= rows[i - 1].1 {
            rows[i].1 = sort_keys::between(Some(&rows[i - 1].1), None);
            sqlx::query("update docs set sort_key = $2 where id = $1")
                .bind(rows[i].0)
                .bind(&rows[i].1)
                .execute(&mut *db)
                .await?;
        }
    }
    Ok(rows)
}

/// Under a new parent or root, after a sibling (none is first). A doc never moves under itself.
pub async fn move_doc(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    StrictJson(request): StrictJson<DocMove>,
) -> Result<Response> {
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.id;
    let found = doc::lock_editable(&mut change.tx, project, &name).await?;
    if found.kind == "subdoc" {
        return Err(guard::fixed_subdoc(
            "Cycle sub-docs go with their cycle and cannot be moved on their own",
        ));
    }
    let root = request.root.map(|r| r.to_string());
    let place = place(&mut change.tx, project, request.parent_id, root).await?;
    place.fits(found.doc_type()?)?;
    let parent = place.parent_id();
    if let Some(target) = parent
        && super::subtree(&mut change.tx, project, found.id).await?.contains(&target)
    {
        return Err(ApiError::rule("guard.into_self").detail("A doc cannot move under itself or one of its children"));
    }
    let others = siblings(&mut change.tx, project, parent, &place.area, found.id).await?;
    let (before, after) = match request.after_id {
        None => (None, others.first()),
        Some(after_id) => {
            let at = others
                .iter()
                .position(|(id, _)| *id == after_id)
                .ok_or_else(|| ApiError::rule("validation.after").detail("The doc to place it after is not a sibling there"))?;
            (others.get(at), others.get(at + 1))
        }
    };
    let sort_key = sort_keys::between(before.map(|b| b.1.as_str()), after.map(|a| a.1.as_str()));
    sqlx::query("update docs set parent_id = $2, sort_key = $3 where id = $1")
        .bind(found.id)
        .bind(parent)
        .bind(sort_key)
        .execute(&mut *change.tx)
        .await?;
    change.touch(found.id).await?;
    let data = json!({"fromParent": found.parent_id, "toParent": parent, "area": place.area});
    change.record("doc.moved", found.id, data).await?;
    let moved = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &moved, "doc.moved").await?;
    change.finish(found.id).await
}

/// The gate's owner marks a Draft chain doc Ratified.
pub async fn ratify(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let wanted = json::if_match(&headers)?;
    let mut change = Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.id;
    let found = doc::lock_editable(&mut change.tx, project, &name).await?;
    doc::check_version(&found, wanted)?;
    let of = found.doc_type()?;
    if !guard::has_status(of) {
        return Err(ApiError::rule("ratify.not_chain").detail("Only pillars, strategies, tactics, plans and cycles are ratified"));
    }
    let gate = doc::gate_for(of);
    let owner = doc::gate_owner(&mut change.tx, project, gate).await?;
    if change.actor.user_id.is_none() || change.actor.user_id != owner {
        let detail = match owner {
            None => format!("Gate {gate} has no owner yet; set one in Settings → Gates"),
            Some(_) => format!("Only the Gate {gate} owner ratifies a {of}"),
        };
        return Err(ApiError::new(StatusCode::FORBIDDEN, "ratify.not_gate_owner").detail(detail));
    }
    if found.status.as_deref() == Some("ratified") {
        return change.finish(found.id).await;
    }
    sqlx::query(
        "update docs set status = 'ratified', ratified_by = $2, ratified_at = $3, drafted_by = null, drafted_at = null
         where id = $1",
    )
    .bind(found.id)
    .bind(change.actor.user_id)
    .bind(change.now)
    .execute(&mut *change.tx)
    .await?;
    change.touch(found.id).await?;
    let (key, now) = (change.project.key.clone(), change.now);
    history::keep(
        &mut change.tx,
        &found,
        &key,
        history::Label::automatic("ratified", "Ratified"),
        &change.actor,
        now,
    )
    .await?;
    change
        .record("doc.ratified", found.id, json!({"title": found.title, "gate": gate}))
        .await?;
    let ratified = change.reread(found.id).await?;
    doc::publish(&mut change.tx, &ratified, "doc.updated").await?;
    doc::publish_status(&mut change.tx, &ratified, change.actor.user_id).await?;
    change.finish(found.id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_from_the_server() {
        assert_eq!(unprefixed("Plan 9: Q1", "Plan ", false), "Q1");
        assert_eq!(unprefixed("Plan 9 Q1", "Plan ", false), "Q1");
        assert_eq!(unprefixed("Plan B", "Plan ", false), "Plan B");
        assert_eq!(unprefixed("Cycle 3: 261214-x", "Cycle ", true), "261214-x");
        assert_eq!(unprefixed("Cycle 3 261214-x", "Cycle ", true), "Cycle 3 261214-x");
        assert_eq!(unprefixed("261214-x", "Cycle ", true), "261214-x");
        assert_eq!(subdoc_title("kickoff"), "Kickoff");
    }
}
