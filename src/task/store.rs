//! SQL over stories: one found by any of its names, ranks, and the filtered, paged list (TD-1, FR-3.3, FR-3.7.5).
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::sort_keys;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const COLUMNS: &str = "s.id, s.project_id, s.number, s.title, s.status, s.sprint_id, s.sort_key, s.assignee_id, s.priority,
    s.due_date, s.tactic_doc_id, s.reporter_id, s.created_at, s.updated_by, s.updated_at, s.updated_via, s.done_at, s.version,
    s.deleted_at, s.deleted_by, s.erased_at";

/// One stories row.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoryRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub number: i32,
    pub title: Option<String>,
    pub status: String,
    pub sprint_id: Option<Uuid>,
    pub sort_key: String,
    pub assignee_id: Option<Uuid>,
    pub priority: String,
    pub due_date: Option<NaiveDate>,
    pub tactic_doc_id: Option<Uuid>,
    pub reporter_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_by: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
    pub updated_via: Option<String>,
    pub done_at: Option<DateTime<Utc>>,
    pub version: i64,
    pub deleted_at: Option<DateTime<Utc>>,
    pub deleted_by: Option<Uuid>,
    pub erased_at: Option<DateTime<Utc>>,
}

impl StoryRow {
    pub fn deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn erased(&self) -> bool {
        self.erased_at.is_some()
    }

    pub fn done(&self) -> bool {
        self.status == "done"
    }

    pub fn title(&self) -> &str {
        self.title.as_deref().unwrap_or("")
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Live,
    WithDeleted,
    Any,
}

/// What a story reference names: a number, or a UUID.
#[derive(Debug, PartialEq)]
enum Named {
    Number(i32),
    Keyed(String, i32),
    Id(Uuid),
}

fn named(reference: &str) -> Option<Named> {
    let r = reference.trim();
    let number = |text: &str| {
        (!text.is_empty() && text.len() <= 9 && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<i32>().ok())
            .flatten()
    };
    if let Some(n) = number(r) {
        return Some(Named::Number(n));
    }
    if let Some((key, n)) = r.rsplit_once('-')
        && !key.is_empty()
        && let Some(n) = number(n)
    {
        return Some(Named::Keyed(key.to_string(), n));
    }
    Uuid::parse_str(r).ok().map(Named::Id)
}

/// The key part of ALPHA-142: this project's current key, or an old one still within its 90 days (FR-3.1.12).
async fn names_project(db: &mut PgConnection, project: Uuid, key: &str, now: DateTime<Utc>) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "select exists (select 1 from project_keys where project_id = $1 and key = $2::citext
                        and (is_current or reserved_until is null or reserved_until > $3))",
    )
    .bind(project)
    .bind(key)
    .bind(now)
    .fetch_one(db)
    .await?)
}

/// A story by number (142), ID with the current or an old key (ALPHA-142) or UUID. Erased ones only with `Scope::Any`.
pub async fn find(
    db: &mut PgConnection,
    project: Uuid,
    reference: &str,
    scope: Scope,
    lock: bool,
    now: DateTime<Utc>,
) -> Result<Option<StoryRow>> {
    let (by_number, number, id) = match named(reference) {
        None => return Ok(None),
        Some(Named::Number(n)) => (true, n, Uuid::nil()),
        Some(Named::Keyed(key, n)) => {
            if !names_project(db, project, &key, now).await? {
                return Ok(None);
            }
            (true, n, Uuid::nil())
        }
        Some(Named::Id(id)) => (false, 0, id),
    };
    let filter = match scope {
        Scope::Live => " and s.deleted_at is null",
        Scope::WithDeleted => " and s.erased_at is null",
        Scope::Any => "",
    };
    let sql = format!(
        "select {COLUMNS} from stories s where s.project_id = $1 and (case when $2 then s.number = $3 else s.id = $4 end){filter}{}",
        if lock { " for update" } else { "" }
    );
    Ok(sqlx::query_as(&sql)
        .bind(project)
        .bind(by_number)
        .bind(number)
        .bind(id)
        .fetch_optional(db)
        .await?)
}

pub async fn require(
    db: &mut PgConnection,
    project: Uuid,
    reference: &str,
    scope: Scope,
    lock: bool,
    now: DateTime<Utc>,
) -> Result<StoryRow> {
    find(db, project, reference, scope, lock, now)
        .await?
        .ok_or_else(ApiError::not_found)
}

pub async fn by_id(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<StoryRow> {
    sqlx::query_as(&format!(
        "select {COLUMNS} from stories s where s.project_id = $1 and s.id = $2"
    ))
    .bind(project)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(ApiError::not_found)
}

pub async fn by_ids(db: &mut PgConnection, project: Uuid, ids: &[Uuid]) -> Result<Vec<StoryRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as(&format!(
        "select {COLUMNS} from stories s where s.project_id = $1 and s.id = any($2)"
    ))
    .bind(project)
    .bind(ids)
    .fetch_all(db)
    .await?)
}

/// A sprint's live stories in rank order.
pub async fn in_sprint(db: &mut PgConnection, project: Uuid, sprint: Uuid) -> Result<Vec<StoryRow>> {
    Ok(sqlx::query_as(&format!(
        "select {COLUMNS} from stories s where s.project_id = $1 and s.sprint_id = $2 and s.deleted_at is null
         order by s.sort_key, s.id"
    ))
    .bind(project)
    .bind(sprint)
    .fetch_all(db)
    .await?)
}

// ---- rank (FR-3.3.2, FR-3.4.9): one order per sprint and one for the backlog

async fn edge(db: &mut PgConnection, project: Uuid, sprint: Option<Uuid>, max: bool) -> Result<Option<String>> {
    let sql = format!(
        "select {}(sort_key) from stories where project_id = $1 and deleted_at is null and sprint_id is not distinct from $2",
        if max { "max" } else { "min" }
    );
    Ok(sqlx::query_scalar(&sql).bind(project).bind(sprint).fetch_one(db).await?)
}

pub async fn bottom_key(db: &mut PgConnection, project: Uuid, sprint: Option<Uuid>) -> Result<String> {
    Ok(sort_keys::between(edge(db, project, sprint, true).await?.as_deref(), None))
}

pub async fn top_key(db: &mut PgConnection, project: Uuid, sprint: Option<Uuid>) -> Result<String> {
    Ok(sort_keys::between(None, edge(db, project, sprint, false).await?.as_deref()))
}

/// A key right under `above` in its list, skipping `except`.
pub async fn key_after(
    db: &mut PgConnection,
    project: Uuid,
    sprint: Option<Uuid>,
    above: &str,
    except: Option<Uuid>,
) -> Result<String> {
    let next: Option<String> = sqlx::query_scalar(
        "select min(sort_key) from stories where project_id = $1 and deleted_at is null and sprint_id is not distinct from $2
         and sort_key > $3 and id <> $4",
    )
    .bind(project)
    .bind(sprint)
    .bind(above)
    .bind(except.unwrap_or_default())
    .fetch_one(db)
    .await?;
    Ok(sort_keys::between(Some(above), next.as_deref()))
}

/// A key right above `below` in its list, skipping `except`.
pub async fn key_before(
    db: &mut PgConnection,
    project: Uuid,
    sprint: Option<Uuid>,
    below: &str,
    except: Option<Uuid>,
) -> Result<String> {
    let previous: Option<String> = sqlx::query_scalar(
        "select max(sort_key) from stories where project_id = $1 and deleted_at is null and sprint_id is not distinct from $2
         and sort_key < $3 and id <> $4",
    )
    .bind(project)
    .bind(sprint)
    .bind(below)
    .bind(except.unwrap_or_default())
    .fetch_one(db)
    .await?;
    Ok(sort_keys::between(previous.as_deref(), Some(below)))
}

// ---- writes

/// A column and its new value, for [`update`].
pub enum Set {
    Text(&'static str, Option<String>),
    Id(&'static str, Option<Uuid>),
    Date(&'static str, Option<NaiveDate>),
    At(&'static str, Option<DateTime<Utc>>),
}

/// Sets the columns, raises the version and records who changed it last; returns the row as it is now.
pub async fn update(db: &mut PgConnection, row: &StoryRow, sets: Vec<Set>, by: &Actor, now: DateTime<Utc>) -> Result<StoryRow> {
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new("update stories set ");
    for set in sets {
        match set {
            Set::Text(c, v) => q.push(c).push(" = ").push_bind(v),
            Set::Id(c, v) => q.push(c).push(" = ").push_bind(v),
            Set::Date(c, v) => q.push(c).push(" = ").push_bind(v),
            Set::At(c, v) => q.push(c).push(" = ").push_bind(v),
        };
        q.push(", ");
    }
    q.push("version = version + 1, updated_by = ")
        .push_bind(by.user_id)
        .push(", updated_at = ")
        .push_bind(now)
        .push(", updated_via = ")
        .push_bind(by.token.as_ref().map(|t| t.name.clone()))
        .push(" where id = ")
        .push_bind(row.id);
    q.build().execute(&mut *db).await?;
    by_id(db, row.project_id, row.id).await
}

// ---- the list (FR-3.3.1, FR-3.3.3, FR-3.7.5)

/// What a list asks for, names already turned into IDs. `sprint` is `None` (every story), `Some(None)` (the backlog)
/// or a sprint.
#[derive(Default)]
pub struct Query {
    pub sprint: Option<Option<Uuid>>,
    pub statuses: Vec<String>,
    pub priorities: Vec<String>,
    pub labels: Vec<Uuid>,
    pub assignees: Vec<Uuid>,
    pub no_assignee: bool,
    pub tactics: Vec<Uuid>,
    pub no_tactic: bool,
    pub text: Option<String>,
    pub number: Option<i32>,
}

pub struct Page {
    pub rows: Vec<StoryRow>,
    pub next: Option<String>,
}

fn bad_cursor() -> ApiError {
    ApiError::rule("validation.cursor").detail("The cursor is not one this list gave")
}

/// A ranked cursor is `sortKey|id`, an unranked one the last number; both base64url.
fn read_cursor(cursor: &str, ranked: bool) -> Result<(String, Uuid, i32)> {
    let raw = URL_SAFE_NO_PAD
        .decode(cursor.trim_end_matches('='))
        .map_err(|_| bad_cursor())?;
    let text = String::from_utf8(raw).map_err(|_| bad_cursor())?;
    if ranked {
        let (key, id) = text.rsplit_once('|').ok_or_else(bad_cursor)?;
        Ok((key.to_string(), Uuid::parse_str(id).map_err(|_| bad_cursor())?, 0))
    } else {
        Ok((String::new(), Uuid::nil(), text.parse().map_err(|_| bad_cursor())?))
    }
}

fn write_cursor(row: &StoryRow, ranked: bool) -> String {
    let text = if ranked {
        format!("{}|{}", row.sort_key, row.id)
    } else {
        row.number.to_string()
    };
    URL_SAFE_NO_PAD.encode(text)
}

fn either<'a>(q: &mut QueryBuilder<'a, Postgres>, column: &str, ids: &'a [Uuid], none: bool) {
    if ids.is_empty() && !none {
        return;
    }
    q.push(" and (");
    if !ids.is_empty() {
        q.push(column).push(" = any(").push_bind(ids).push(")");
    }
    if none {
        if !ids.is_empty() {
            q.push(" or ");
        }
        q.push(column).push(" is null");
    }
    q.push(")");
}

fn like(text: &str) -> String {
    let escaped = text.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

pub async fn list(db: &mut PgConnection, project: Uuid, query: &Query, cursor: Option<&str>, limit: i64) -> Result<Page> {
    let ranked = query.sprint.is_some();
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(format!(
        "select {COLUMNS} from stories s where s.deleted_at is null and s.project_id = "
    ));
    q.push_bind(project);
    if let Some(sprint) = query.sprint {
        q.push(" and s.sprint_id is not distinct from ").push_bind(sprint);
    }
    if !query.statuses.is_empty() {
        q.push(" and s.status = any(").push_bind(&query.statuses).push(")");
    }
    if !query.priorities.is_empty() {
        q.push(" and s.priority = any(").push_bind(&query.priorities).push(")");
    }
    for label in &query.labels {
        q.push(" and exists (select 1 from story_labels sl where sl.story_id = s.id and sl.label_id = ")
            .push_bind(*label)
            .push(")");
    }
    either(&mut q, "s.assignee_id", &query.assignees, query.no_assignee);
    either(&mut q, "s.tactic_doc_id", &query.tactics, query.no_tactic);
    if let Some(n) = query.number {
        q.push(" and s.number = ").push_bind(n);
    } else if let Some(text) = query.text.as_deref().filter(|t| !t.trim().is_empty()) {
        q.push(" and s.title ilike ").push_bind(like(text));
    }
    if let Some(cursor) = cursor.filter(|c| !c.trim().is_empty()) {
        let (key, id, number) = read_cursor(cursor, ranked)?;
        if ranked {
            q.push(" and (s.sort_key, s.id) > (")
                .push_bind(key)
                .push(" collate \"C\", ")
                .push_bind(id)
                .push(")");
        } else {
            q.push(" and s.number > ").push_bind(number);
        }
    }
    q.push(if ranked {
        " order by s.sort_key, s.id"
    } else {
        " order by s.number"
    })
    .push(" limit ")
    .push_bind(limit + 1);
    let mut rows: Vec<StoryRow> = q.build_query_as().fetch_all(db).await?;
    let mut next = None;
    if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        next = rows.last().map(|r| write_cursor(r, ranked));
    }
    Ok(Page { rows, next })
}

// ---- what cards and rows show beside the row

/// Labels per story.
pub async fn labels(db: &mut PgConnection, stories: &[Uuid]) -> Result<HashMap<Uuid, Vec<Uuid>>> {
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as("select story_id, label_id from story_labels where story_id = any($1)")
        .bind(stories)
        .fetch_all(db)
        .await?;
    let mut out: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (story, label) in rows {
        out.entry(story).or_default().push(label);
    }
    Ok(out)
}

/// Sub-tasks done and in all, per story (FR-3.1.4).
pub async fn subtask_counts(db: &mut PgConnection, stories: &[Uuid]) -> Result<HashMap<Uuid, (i64, i64)>> {
    let rows: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "select story_id, count(*) filter (where done), count(*) from subtasks where story_id = any($1) group by story_id",
    )
    .bind(stories)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(s, d, t)| (s, (d, t))).collect())
}

/// Stories blocked by one that is not Done (FR-3.1.7); a blocker in Trash no longer blocks.
pub async fn blocked(db: &mut PgConnection, stories: &[Uuid]) -> Result<HashSet<Uuid>> {
    let rows: Vec<Uuid> = sqlx::query_scalar(
        "select distinct l.to_story_id from story_links l join stories b on b.id = l.from_story_id
         where l.kind = 'blocks' and l.to_story_id = any($1) and b.status <> 'done' and b.deleted_at is null",
    )
    .bind(stories)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The stories that block this one and are not Done (FR-3.1.7, FR-3.2.15).
pub async fn blockers(db: &mut PgConnection, project: Uuid, story: Uuid) -> Result<Vec<StoryRow>> {
    Ok(sqlx::query_as(&format!(
        "select {COLUMNS} from story_links l join stories s on s.id = l.from_story_id
         where l.project_id = $1 and l.to_story_id = $2 and l.kind = 'blocks' and s.status <> 'done' and s.deleted_at is null
         order by s.number"
    ))
    .bind(project)
    .bind(story)
    .fetch_all(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_story_is_named_by_number_key_or_uuid() {
        assert_eq!(named("142"), Some(Named::Number(142)));
        assert_eq!(named(" ALPHA-7 "), Some(Named::Keyed("ALPHA".into(), 7)));
        assert_eq!(named("my-key-3"), Some(Named::Keyed("my-key".into(), 3)));
        let id = Uuid::new_v4();
        assert_eq!(named(&id.to_string()), Some(Named::Id(id)));
        assert_eq!(named("1234567890"), None);
        assert_eq!(named("ALPHA-"), None);
        assert_eq!(named("words"), None);
    }

    #[test]
    fn cursors_come_back_as_they_went() {
        let row = StoryRow {
            id: Uuid::new_v4(),
            project_id: Uuid::nil(),
            number: 17,
            title: Some("t".into()),
            status: "idea".into(),
            sprint_id: None,
            sort_key: "a0|x".into(),
            assignee_id: None,
            priority: "medium".into(),
            due_date: None,
            tactic_doc_id: None,
            reporter_id: None,
            created_at: Utc::now(),
            updated_by: None,
            updated_at: Utc::now(),
            updated_via: None,
            done_at: None,
            version: 0,
            deleted_at: None,
            deleted_by: None,
            erased_at: None,
        };
        let (key, id, _) = read_cursor(&write_cursor(&row, true), true).unwrap();
        assert_eq!((key.as_str(), id), ("a0|x", row.id));
        assert_eq!(read_cursor(&write_cursor(&row, false), false).unwrap().2, 17);
        assert!(read_cursor("not base64!", true).is_err());
    }
}
