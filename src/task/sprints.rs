//! Sprints (FR-3.4): one row per cycle doc, whose name, dates, goal and plan are the doc's (FR-2.6.3). Owners and
//! Admins start a sprint once its cycle doc is ratified, and close it, placing each open story (FR-3.4.2, FR-3.4.11).
use super::store::{self, Scope, Set};
use super::{Work, context, reports, stories};
use crate::api::{self, BoardPrefs, SprintClose, SprintCreate, SprintList, SprintState};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::events;
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::project::access::{Action, ProjectRef};
use crate::wiki;
use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::cmp::Ordering;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct SprintRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub cycle_doc_id: Uuid,
    pub state: String,
    pub started_at: Option<DateTime<Utc>>,
    pub started_by: Option<Uuid>,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_by: Option<Uuid>,
    pub burndown_final: Option<Value>,
    pub version: i64,
}

impl SprintRow {
    pub fn closed(&self) -> bool {
        self.state == "closed"
    }
}

/// A cycle doc as its sprint reads it: name, dates, goal and plan are never copied (FR-2.6.3, FR-2.6.4).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Cycle {
    pub id: Uuid,
    pub plan_id: Option<Uuid>,
    pub number: i32,
    pub title: String,
    pub slug: Option<String>,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    pub goal: Option<String>,
    pub ratified: bool,
    pub drafted_by: Option<Uuid>,
    /// active, archived or deleted
    pub state: String,
}

const COLUMNS: &str =
    "id, project_id, cycle_doc_id, state, started_at, started_by, closed_at, closed_by, burndown_final, version";

const CYCLE: &str = "select d.id, d.parent_id as plan_id, d.number, d.title, s.slug::text as slug, d.cycle_start as start,
        d.cycle_end as end, d.goal, coalesce(d.status = 'ratified', false) as ratified, d.drafted_by,
        case when d.deleted_at is not null then 'deleted' else d.state end as state
    from docs d left join doc_slugs s on s.doc_id = d.id and s.is_current
    where d.project_id = $1 and d.type = 'cycle'";

pub async fn find(db: &mut PgConnection, project: Uuid, id: Uuid, lock: bool) -> Result<Option<SprintRow>> {
    let sql = format!(
        "select {COLUMNS} from sprints where project_id = $1 and id = $2{}",
        if lock { " for update" } else { "" }
    );
    Ok(sqlx::query_as(&sql).bind(project).bind(id).fetch_optional(db).await?)
}

pub async fn require(db: &mut PgConnection, project: Uuid, id: Uuid, lock: bool) -> Result<SprintRow> {
    find(db, project, id, lock).await?.ok_or_else(ApiError::not_found)
}

pub async fn all(db: &mut PgConnection, project: Uuid) -> Result<Vec<SprintRow>> {
    Ok(
        sqlx::query_as(&format!("select {COLUMNS} from sprints where project_id = $1"))
            .bind(project)
            .fetch_all(db)
            .await?,
    )
}

async fn by_cycle(db: &mut PgConnection, project: Uuid, cycle: Uuid) -> Result<SprintRow> {
    Ok(sqlx::query_as(&format!(
        "select {COLUMNS} from sprints where project_id = $1 and cycle_doc_id = $2"
    ))
    .bind(project)
    .bind(cycle)
    .fetch_one(db)
    .await?)
}

pub async fn cycle(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Option<Cycle>> {
    Ok(sqlx::query_as(&format!("{CYCLE} and d.id = $2"))
        .bind(project)
        .bind(id)
        .fetch_optional(db)
        .await?)
}

/// Every cycle in the project, deleted ones included, for the calendar and velocity.
pub async fn cycles(db: &mut PgConnection, project: Uuid) -> Result<Vec<Cycle>> {
    Ok(sqlx::query_as(&format!("{CYCLE} order by d.number"))
        .bind(project)
        .fetch_all(db)
        .await?)
}

/// Stories Done, and in all, in a sprint (FR-3.4.6).
pub async fn counts(db: &mut PgConnection, sprint: Uuid) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "select count(*) filter (where status = 'done'), count(*) from stories where sprint_id = $1 and deleted_at is null",
    )
    .bind(sprint)
    .fetch_one(db)
    .await?)
}

/// A story can be put in a sprint that is not closed (FR-3.4.12).
pub async fn require_open(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<SprintRow> {
    let sprint = require(db, project, id, false).await?;
    if sprint.closed() {
        return Err(closed());
    }
    Ok(sprint)
}

pub fn closed() -> ApiError {
    ApiError::conflict("sprint.closed").detail("The sprint is closed")
}

/// The sprint row of a new cycle doc, in the doc's transaction (FR-2.6.2).
pub async fn made_with_cycle(db: &mut PgConnection, project: Uuid, cycle: Uuid) -> Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("insert into sprints (id, project_id, cycle_doc_id) values ($1, $2, $3)")
        .bind(id)
        .bind(project)
        .bind(cycle)
        .execute(db)
        .await?;
    Ok(id)
}

/// A cycle doc whose sprint is Active is not archived or deleted, nor anything above it (FR-2.6.9).
pub async fn guard(db: &mut PgConnection, project: Uuid, docs: &[Uuid], action: &str) -> Result<()> {
    if docs.is_empty() {
        return Ok(());
    }
    let title: Option<String> = sqlx::query_scalar(
        "select d.title from sprints s join docs d on d.id = s.cycle_doc_id
         where s.project_id = $1 and s.state = 'active' and s.cycle_doc_id = any($2) limit 1",
    )
    .bind(project)
    .bind(docs)
    .fetch_optional(db)
    .await?;
    match title {
        None => Ok(()),
        Some(title) => Err(ApiError::conflict("cycle.sprint_active").detail(format!(
            "{title}'s sprint is Active; close the sprint before you {} its cycle doc",
            if action == "delete" { "delete" } else { "archive" }
        ))),
    }
}

/// Start date, then cycle number; no start date last.
pub fn when(start: Option<NaiveDate>, number: i32) -> (bool, Option<NaiveDate>, i32) {
    (start.is_none(), start, number)
}

fn later(a: &Cycle, b: &Cycle) -> Ordering {
    when(a.start, a.number).cmp(&when(b.start, b.number))
}

/// The plan's next Planned sprint after this one, where Close sends open stories by default (FR-3.4.11).
fn next_planned(r: &SprintRow, c: &Cycle, cycles: &HashMap<Uuid, Cycle>, all: &[SprintRow]) -> Option<Uuid> {
    all.iter()
        .filter(|o| o.id != r.id && o.state == "planned")
        .filter_map(|o| cycles.get(&o.cycle_doc_id).map(|oc| (o, oc)))
        .filter(|(_, oc)| oc.state != "deleted" && oc.plan_id == c.plan_id && later(oc, c) == Ordering::Greater)
        .min_by(|a, b| later(a.1, b.1))
        .map(|(o, _)| o.id)
}

/// What the project's sprints read: the cycles and every sprint row.
struct Known {
    cycles: HashMap<Uuid, Cycle>,
    all: Vec<SprintRow>,
    today: NaiveDate,
}

async fn known(db: &mut PgConnection, project: Uuid, now: DateTime<Utc>) -> Result<Known> {
    let cycles = cycles(&mut *db, project).await?.into_iter().map(|c| (c.id, c)).collect();
    Ok(Known {
        cycles,
        all: all(&mut *db, project).await?,
        today: context::today(&mut *db, project, now).await?,
    })
}

/// A sprint and what its header shows (FR-3.4.6).
async fn view(db: &mut PgConnection, actor: &Actor, project: &ProjectRef, r: &SprintRow, k: &Known) -> Result<api::Sprint> {
    let c = k.cycles.get(&r.cycle_doc_id).ok_or_else(ApiError::not_found)?;
    let (done, total) = match (r.closed(), &r.burndown_final) {
        (true, Some(f)) => {
            let done = f.get("done").and_then(Value::as_i64).unwrap_or(0);
            (done, f.get("total").and_then(Value::as_i64).unwrap_or(done))
        }
        _ => counts(db, r.id).await?,
    };
    let days_left = match (r.closed(), c.end) {
        (false, Some(end)) => Some((end - k.today).num_days().max(0)),
        _ => None,
    };
    Ok(api::Sprint {
        can_manage: Some(project.require(actor, Action::ManageContent).is_ok()),
        changed_since_ratified: Some(!c.ratified && c.drafted_by.is_some()),
        close_default: if r.closed() {
            None
        } else {
            next_planned(r, c, &k.cycles, &k.all)
        },
        cycle_id: c.id,
        days_left,
        done: Some(done),
        end: c.end,
        goal: c.goal.clone(),
        id: r.id,
        number: c.number.into(),
        plan_id: c.plan_id.unwrap_or_default(),
        ratified: Some(c.ratified),
        slug: c.slug.clone().unwrap_or_default(),
        start: c.start,
        state: r
            .state
            .parse()
            .map_err(|_| ApiError::server("a sprint has an unknown state"))?,
        title: c.title.clone(),
        total: Some(total),
        version: r.version,
    })
}

async fn view_of(work: &mut Work, id: Uuid) -> Result<api::Sprint> {
    let r = require(&mut work.tx, work.project.id, id, false).await?;
    let k = known(&mut work.tx, work.project.id, work.now).await?;
    view(&mut work.tx, &work.actor, &work.project, &r, &k).await
}

async fn publish(db: &mut PgConnection, project: Uuid, kind: &str, sprint: Uuid) -> Result<()> {
    events::publish(db, Some(project), "sprint", kind, json!({"id": sprint})).await?;
    Ok(())
}

// ---- read

pub async fn list(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<SprintList>> {
    let params = stories::params(raw.as_deref())?;
    let mut states = Vec::new();
    for s in stories::many(&params, "state") {
        s.parse::<SprintState>()
            .map_err(|_| ApiError::invalid_field("state", "type"))?;
        states.push(s);
    }
    let plan = stories::one(&params, "plan")
        .filter(|p| !p.is_empty())
        .map(|p| Uuid::parse_str(p).map_err(|_| ApiError::invalid_field("plan", "type")))
        .transpose()?;
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let k = known(&mut db, project.id, state.clock.now()).await?;
    let mut items = Vec::new();
    for r in &k.all {
        let Some(c) = k.cycles.get(&r.cycle_doc_id) else {
            continue;
        };
        if c.state == "deleted" || (!states.is_empty() && !states.contains(&r.state)) {
            continue;
        }
        if plan.is_some_and(|p| c.plan_id != Some(p)) {
            continue;
        }
        items.push((when(c.start, c.number), view(&mut db, &actor, &project, r, &k).await?));
    }
    items.sort_by_key(|a| a.0);
    Ok(Json(SprintList {
        items: items.into_iter().map(|(_, v)| v).collect(),
    }))
}

pub async fn get(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<Json<api::Sprint>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let r = require(&mut db, project.id, id, false).await?;
    let k = known(&mut db, project.id, state.clock.now()).await?;
    Ok(Json(view(&mut db, &actor, &project, &r, &k).await?))
}

// ---- new (FR-2.6.1, FR-2.6.2): never without its cycle doc

pub async fn create(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(body): StrictJson<SprintCreate>,
) -> Result<Response> {
    let mut change = wiki::Change::begin(&state, actor, ip, &key, Action::EditContent).await?;
    let project = change.project.clone();
    let mut name = body.name.as_deref().unwrap_or("").trim().to_string();
    if name.is_empty() {
        let day = match body.start {
            Some(d) => d,
            None => context::today(&mut *change.tx, project.id, change.now).await?,
        };
        name = format!("{}-sprint", day.format("%y%m%d"));
    }
    let fields = api::CycleFields {
        start: body.start,
        end: body.end,
        goal: body.goal.clone(),
    };
    let cycle = wiki::create_cycle(&mut change, body.plan_id, &name, fields).await?;
    let r = by_cycle(&mut change.tx, project.id, cycle).await?;
    audit::Entry::new(Some(&change.actor), "sprint.created")
        .project(project.id)
        .target("sprint", r.id)
        .data(json!({"cycle": cycle}))
        .ip(ip)
        .record(&mut *change.tx)
        .await?;
    publish(&mut change.tx, project.id, "sprint.created", r.id).await?;
    let k = known(&mut change.tx, project.id, change.now).await?;
    let v = view(&mut change.tx, &change.actor, &project, &r, &k).await?;
    change.tx.commit().await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

// ---- start (FR-3.4.2, FR-2.6.9)

pub async fn start(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
) -> Result<Json<api::Sprint>> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let project = work.project.id;
    let r = require(&mut work.tx, project, id, true).await?;
    if r.state != "planned" {
        return Err(ApiError::conflict("sprint.state").detail("Only a Planned sprint can start"));
    }
    let c = cycle(&mut work.tx, project, r.cycle_doc_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !c.ratified {
        let owner: Option<Uuid> = sqlx::query_scalar("select owner_user_id from gates where project_id = $1 and gate_no = 1")
            .bind(project)
            .fetch_optional(&mut *work.tx)
            .await?
            .flatten();
        let brief = match owner {
            Some(u) => users::briefs(&mut *work.tx, &[u]).await?.remove(&u),
            None => None,
        };
        let who = match brief {
            None => "Gate 1 has no owner yet; set one in Settings → Gates".to_string(),
            Some(b) => format!("the Gate 1 owner, {} (@{}), ratifies it", b.display_name, b.handle),
        };
        return Err(ApiError::rule("sprint.not_ratified").detail(format!(
            "{} is Draft: ratify the cycle doc before starting its sprint; {who}",
            c.title
        )));
    }
    sqlx::query("update sprints set state = 'active', started_at = $2, started_by = $3, version = version + 1 where id = $1")
        .bind(r.id)
        .bind(work.now)
        .bind(work.actor.user_id)
        .execute(&mut *work.tx)
        .await?;
    work.audit("sprint.started", "sprint", r.id, json!({"cycle": c.title}))
        .await?;
    publish(&mut work.tx, project, "sprint.started", r.id).await?;
    let v = view_of(&mut work, id).await?;
    work.tx.commit().await?;
    Ok(Json(v))
}

// ---- close (FR-3.4.11, FR-3.4.12, FR-3.4.14)

pub async fn close(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, id)): Path<(String, Uuid)>,
    StrictJson(body): StrictJson<SprintClose>,
) -> Result<Json<api::Sprint>> {
    let mut work = Work::begin(&state, actor, ip, &key, Action::ManageContent).await?;
    let project = work.project.id;
    let r = require(&mut work.tx, project, id, true).await?;
    if r.state != "active" {
        return Err(ApiError::conflict("sprint.state").detail("Only an Active sprint can close"));
    }
    let k = known(&mut work.tx, project, work.now).await?;
    let before = view(&mut work.tx, &work.actor, &work.project, &r, &k).await?;
    let cycle = k.cycles.get(&r.cycle_doc_id).cloned().ok_or_else(ApiError::not_found)?;
    let all = store::in_sprint(&mut work.tx, project, r.id).await?;
    let (done, open): (Vec<_>, Vec<_>) = all.into_iter().partition(|s| s.status == "done");
    let mut done_refs: Vec<String> = done.iter().map(|s| context::reference(&work.project.key, s.number)).collect();
    done_refs.sort();
    let mut targets: HashMap<Uuid, Option<Uuid>> = open.iter().map(|s| (s.id, before.close_default)).collect();
    for p in &body.placements {
        let s = store::find(&mut work.tx, project, &p.story, Scope::Live, false, work.now)
            .await?
            .ok_or_else(|| ApiError::rule("sprint.placement").detail(format!("No story {}", p.story)))?;
        if !targets.contains_key(&s.id) {
            return Err(ApiError::rule("sprint.placement").detail(format!(
                "{} is not an open story in this sprint",
                context::reference(&work.project.key, s.number)
            )));
        }
        if p.sprint_id == Some(r.id) {
            return Err(ApiError::rule("sprint.placement").detail("A story cannot stay in the sprint being closed"));
        }
        if let Some(to) = p.sprint_id {
            require_open(&mut work.tx, project, to).await?;
        }
        targets.insert(s.id, p.sprint_id);
    }
    if let Some(d) = before.close_default
        && targets.values().any(|t| *t == Some(d))
    {
        require_open(&mut work.tx, project, d).await?;
    }
    // the burndown as it stands, before open stories leave (FR-3.5.5)
    let frozen = reports::freeze(&mut work.tx, project, &r, &cycle, work.now).await?;
    let (mut carried, mut returned) = (0i64, 0i64);
    let mut carried_to: Vec<(Uuid, i64)> = Vec::new();
    for s in &open {
        let to = targets.get(&s.id).copied().flatten();
        let key = store::bottom_key(&mut work.tx, project, to).await?;
        let row = store::by_id(&mut work.tx, project, s.id).await?;
        let sets = vec![Set::Id("sprint_id", to), Set::Text("sort_key", Some(key))];
        let moved = store::update(&mut work.tx, &row, sets, &work.actor, work.now).await?;
        work.history(s.id, "carried", json!({"from": r.id, "to": to})).await?;
        stories::publish(&mut work.tx, project, "story.planned", &moved).await?;
        match to {
            None => returned += 1,
            Some(t) => {
                carried += 1;
                match carried_to.iter_mut().find(|(id, _)| *id == t) {
                    Some(e) => e.1 += 1,
                    None => carried_to.push((t, 1)),
                }
            }
        }
    }
    let done_n = before.done.unwrap_or(0);
    let total = before.total.unwrap_or(0);
    let mut fin = serde_json::Map::new();
    fin.insert("done".into(), json!(done_n));
    fin.insert("total".into(), json!(total));
    fin.insert("carried".into(), json!(carried));
    fin.insert("returned".into(), json!(returned));
    fin.extend(frozen);
    sqlx::query(
        "update sprints set state = 'closed', closed_at = $2, closed_by = $3, burndown_final = $4, version = version + 1
         where id = $1",
    )
    .bind(r.id)
    .bind(work.now)
    .bind(work.actor.user_id)
    .bind(Value::Object(fin))
    .execute(&mut *work.tx)
    .await?;
    let data = json!({"cycle": cycle.title, "carried": carried, "returned": returned});
    work.audit("sprint.closed", "sprint", r.id, data).await?;
    publish(&mut work.tx, project, "sprint.closed", r.id).await?;
    let text = review(&mut work, &k, &cycle, done_n, total, &done_refs, &carried_to, returned).await?;
    wiki::append_review(&mut work.tx, &work.project, &work.actor, work.ip, cycle.id, &text, work.now).await?;
    let v = view_of(&mut work, id).await?;
    work.tx.commit().await?;
    Ok(Json(v))
}

/// The summary a close adds to the cycle's Review sub-doc (FR-2.6.12): done, carried over, velocity.
#[allow(clippy::too_many_arguments)]
async fn review(
    work: &mut Work,
    k: &Known,
    cycle: &Cycle,
    done: i64,
    total: i64,
    done_refs: &[String],
    carried_to: &[(Uuid, i64)],
    returned: i64,
) -> Result<String> {
    let titles: HashMap<Uuid, &str> = k
        .all
        .iter()
        .filter_map(|o| k.cycles.get(&o.cycle_doc_id).map(|c| (o.id, c.title.as_str())))
        .collect();
    let today = context::today(&mut *work.tx, work.project.id, work.now).await?;
    let mut out = format!("## Sprint summary\n\nClosed {today}.\n\n- **Done:** {done} of {total} stories");
    if !done_refs.is_empty() {
        out += &format!(" ({})", done_refs.join(", "));
    }
    let carried: i64 = carried_to.iter().map(|(_, n)| n).sum();
    out += &format!("\n- **Carried over:** {}", carried + returned);
    let mut parts: Vec<String> = carried_to
        .iter()
        .map(|(to, n)| format!("{n} to {}", titles.get(to).copied().unwrap_or("another sprint")))
        .collect();
    if returned > 0 {
        parts.push(format!("{returned} to the backlog"));
    }
    if !parts.is_empty() {
        out += &format!(" ({})", parts.join(", "));
    }
    out += &format!("\n- **Velocity:** {done} done");
    if let Some(plan) = cycle.plan_id {
        match reports::velocity_of(&mut work.tx, work.project.id, plan).await {
            Ok(v) => out += &format!("; the plan's average is {:.1}", v.average),
            Err(e) if e.status == StatusCode::NOT_FOUND => {}
            Err(e) => return Err(e),
        }
    }
    out.push('\n');
    Ok(out)
}

// ---- my board settings (FR-3.4.8)

pub async fn board_prefs(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<BoardPrefs>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    let on: Option<bool> = sqlx::query_scalar("select swimlanes from user_project_prefs where project_id = $1 and user_id = $2")
        .bind(project.id)
        .bind(actor.user_id)
        .fetch_optional(&mut *db)
        .await?;
    Ok(Json(BoardPrefs {
        swimlanes: on.unwrap_or(false),
    }))
}

pub async fn set_board_prefs(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    StrictJson(body): StrictJson<BoardPrefs>,
) -> Result<Json<BoardPrefs>> {
    let (project, mut db) = stories::reading(&state, &actor, &key, Action::Read).await?;
    if let Some(user) = actor.user_id {
        sqlx::query(
            "insert into user_project_prefs (user_id, project_id, swimlanes) values ($1, $2, $3)
             on conflict (user_id, project_id) do update set swimlanes = excluded.swimlanes",
        )
        .bind(user)
        .bind(project.id)
        .bind(body.swimlanes)
        .execute(&mut *db)
        .await?;
    }
    Ok(Json(body))
}
