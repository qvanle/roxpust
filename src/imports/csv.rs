//! CSV import from Vikunja (FR-3.8; card #224), ported from `CsvImport.java`: columns map to story fields, every row is
//! checked before anything is written, and the commit makes every row that is not skipped, or none. Statuses are kept
//! as the file gives them, with no gate approval, and each story's history says "Imported". Unknown labels are made;
//! unknown assignees or tactics fail the row. Rows whose title matches a live story are flagged so they can be skipped.
use crate::api::{CsvPreview, CsvRow, ImportCreated};
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::task::export::{FIELDS, tactics};
use crate::task::{DESCRIPTION_MAX, TITLE_MAX, context};
use crate::task::{Imported, import_one};
use crate::wiki::Change;
use chrono::NaiveDate;
use serde_json::json;
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const MAX_ROWS: usize = 5000;
const LABEL_COLOR: &str = "#64748b";

const GUESS: [(&str, &[&str]); 9] = [
    ("title", &["title", "name", "task", "summary"]),
    ("description", &["description", "desc", "body", "notes"]),
    ("status", &["status", "bucket", "state", "column"]),
    ("assignee", &["assignee", "assignees", "assigned to", "assigned", "owner"]),
    ("priority", &["priority", "prio"]),
    ("labels", &["labels", "label", "tags"]),
    ("due_date", &["due_date", "due date", "due", "duedate", "deadline"]),
    ("tactic", &["tactic", "project", "epic"]),
    ("vikunja_id", &["vikunja_id", "vikunja id", "id", "task id"]),
];

fn status_word(s: &str) -> &str {
    match s {
        "todo" | "to-do" | "to do" => "idea",
        "doing" | "in progress" => "implementing",
        "in review" => "review",
        other => other,
    }
}

pub struct Parsed {
    pub columns: Vec<String>,
    headers: Vec<String>,
    records: Vec<csv::StringRecord>,
}

/// One checked row: what it would make, or why it fails.
struct Checked {
    row: CsvRow,
    story: Imported,
    fresh: Vec<String>,
}

fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let unreadable = |e: csv::Error| ApiError::rule("import.unreadable").detail(format!("The CSV could not be read: {e}"));
    let headers: Vec<String> = reader.headers().map_err(unreadable)?.iter().map(str::to_string).collect();
    let columns: Vec<String> = headers.iter().filter(|h| !h.trim().is_empty()).cloned().collect();
    if columns.is_empty() {
        return Err(ApiError::rule("import.empty").detail("The CSV has no header row"));
    }
    let mut records = Vec::new();
    for record in reader.records() {
        records.push(record.map_err(unreadable)?);
        if records.len() > MAX_ROWS {
            return Err(ApiError::rule("import.too_large").detail("A CSV import takes at most 5000 rows"));
        }
    }
    Ok(Parsed {
        columns,
        headers,
        records,
    })
}

/// The mapping given, else a guess from the column names; every field maps to at most one column that exists.
pub fn mapping(columns: &[String], given: &HashMap<String, String>) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    if !given.is_empty() {
        for field in FIELDS {
            let Some(column) = given.get(field) else { continue };
            if column.trim().is_empty() {
                continue;
            }
            if !columns.contains(column) {
                return Err(ApiError::rule("import.mapping").detail(format!("No column named {column}")));
            }
            out.push((field.to_string(), column.clone()));
        }
        if let Some(unknown) = given.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(ApiError::rule("import.mapping").detail(format!("Unknown field {unknown}")));
        }
    } else {
        for (field, names) in GUESS {
            let found = columns
                .iter()
                .find(|c| names.contains(&c.trim().to_lowercase().as_str()) && !out.iter().any(|(_, used)| used == *c));
            if let Some(column) = found {
                out.push((field.to_string(), column.clone()));
            }
        }
    }
    if !out.iter().any(|(f, _)| f == "title") {
        return Err(ApiError::rule("import.mapping").detail("Map a column to the story title"));
    }
    Ok(out)
}

/// A cell, with the apostrophe an export put before a formula-looking value taken off again (`export::safe`).
fn cell(parsed: &Parsed, record: &csv::StringRecord, map: &[(String, String)], field: &str) -> String {
    let Some((_, column)) = map.iter().find(|(f, _)| f == field) else {
        return String::new();
    };
    let Some(at) = parsed.headers.iter().position(|h| h == column) else {
        return String::new();
    };
    let value = record.get(at).unwrap_or("");
    let mut chars = value.chars();
    let value = match (chars.next(), chars.next()) {
        (Some('\''), Some('=' | '+' | '-' | '@' | '\t' | '\r')) => &value[1..],
        _ => value,
    };
    value.trim().to_string()
}

/// Our words, or Vikunja's numbers (1 low to 5 do now).
fn priority(v: &str) -> Option<&'static str> {
    match v.trim().to_lowercase().as_str() {
        "" | "0" | "unset" | "medium" | "2" => Some("medium"),
        "low" | "1" => Some("low"),
        "high" | "3" => Some("high"),
        "urgent" | "4" | "5" | "do now" => Some("urgent"),
        _ => None,
    }
}

/// A member of the project by email or handle (FR-3.8.2).
async fn person(db: &mut PgConnection, project: Uuid, who: &str) -> Result<Option<Uuid>> {
    let w = who.strip_prefix('@').unwrap_or(who);
    let sql = if w.contains('@') {
        "select u.id from users u join memberships m on m.user_id = u.id and m.project_id = $1
         where u.email = $2::citext and u.disabled_at is null order by u.created_at limit 1"
    } else {
        "select u.id from users u join memberships m on m.user_id = u.id and m.project_id = $1
         where u.handle = $2::citext limit 1"
    };
    Ok(sqlx::query_scalar(sql).bind(project).bind(w).fetch_optional(db).await?)
}

async fn check(db: &mut PgConnection, project: Uuid, parsed: &Parsed, map: &[(String, String)]) -> Result<Vec<Checked>> {
    let mut label_ids: HashMap<String, Uuid> = HashMap::new();
    for l in crate::task::labels_of(db, project).await? {
        label_ids.insert(l.name.to_lowercase(), l.id);
    }
    let mut by_tactic: HashMap<String, Uuid> = HashMap::new();
    for (id, title) in tactics(db, project).await? {
        by_tactic.entry(title.to_lowercase()).or_insert(id);
        let name = match title.strip_prefix("Tactic ").and_then(|rest| rest.split_once(':')) {
            Some((_, name)) => name.trim_start().to_string(),
            None => title.clone(),
        };
        by_tactic.entry(name.to_lowercase()).or_insert(id);
    }
    let titles: HashSet<String> = sqlx::query_scalar::<_, String>(
        "select lower(title) from stories where project_id = $1 and deleted_at is null and erased_at is null",
    )
    .bind(project)
    .fetch_all(&mut *db)
    .await?
    .into_iter()
    .collect();
    let mut people: HashMap<String, Option<Uuid>> = HashMap::new();
    let mut out = Vec::new();
    for (i, record) in parsed.records.iter().enumerate() {
        let get = |field: &str| cell(parsed, record, map, field);
        let title = get("title");
        let mut error: Option<String> = None;
        if title.is_empty() {
            error = Some("no title".into());
        } else if utf16(&title) > TITLE_MAX {
            error = Some("title over 200 characters".into());
        }

        let given_status = get("status");
        let lowered = given_status.to_lowercase();
        let status = if lowered.is_empty() { "idea" } else { status_word(&lowered) }.to_string();
        if error.is_none() && !context::STATUSES.contains(&status.as_str()) {
            error = Some(format!("unknown status {given_status}"));
        }

        let who = get("assignee");
        let mut assignee = None;
        if !who.is_empty() {
            let key = who.to_lowercase();
            if !people.contains_key(&key) {
                let found = person(db, project, &who).await?;
                people.insert(key.clone(), found);
            }
            assignee = people[&key];
            if assignee.is_none() && error.is_none() {
                error = Some(format!("unknown assignee {who}"));
            }
        }

        let given_priority = get("priority");
        let prio = priority(&given_priority);
        if prio.is_none() && error.is_none() {
            error = Some(format!("unknown priority {given_priority}"));
        }

        let mut due = None;
        let due_text = get("due_date");
        if !due_text.is_empty() {
            let head: String = due_text.chars().take(10).collect();
            match (head.len() == 10)
                .then(|| NaiveDate::parse_from_str(&head, "%Y-%m-%d").ok())
                .flatten()
            {
                Some(d) => due = Some(d),
                None if error.is_none() => error = Some("due date is not YYYY-MM-DD".into()),
                None => {}
            }
        }

        let tactic_text = get("tactic");
        let mut tactic = None;
        if !tactic_text.is_empty() {
            tactic = by_tactic.get(&tactic_text.to_lowercase()).copied();
            if tactic.is_none() && error.is_none() {
                error = Some(format!("unknown tactic {tactic_text}"));
            }
        }

        let mut known = Vec::new();
        let mut fresh: Vec<String> = Vec::new();
        let mut names = Vec::new();
        for part in get("labels").split([',', ';']) {
            let name = part.trim();
            if name.is_empty() {
                continue;
            }
            if utf16(name) > 50 {
                if error.is_none() {
                    error = Some("label over 50 characters".into());
                }
                continue;
            }
            names.push(name.to_string());
            match label_ids.get(&name.to_lowercase()) {
                Some(id) => known.push(*id),
                None if !fresh.iter().any(|f| f == name) => fresh.push(name.to_string()),
                None => {}
            }
        }
        let vikunja = get("vikunja_id");
        let description = get("description");
        if utf16(&description) > DESCRIPTION_MAX && error.is_none() {
            error = Some("description over 1 MB".into());
        }
        let duplicate = !title.is_empty() && titles.contains(&title.to_lowercase());
        out.push(Checked {
            row: CsvRow {
                row: (i + 1) as i64,
                title: title.clone(),
                status: status.clone(),
                assignee: (!who.is_empty()).then(|| who.clone()),
                labels: names,
                new_labels: fresh.clone(),
                error,
                duplicate,
            },
            story: Imported {
                title,
                description: (!description.is_empty()).then_some(description),
                status,
                assignee,
                priority: prio.unwrap_or("medium").to_string(),
                due_date: due,
                tactic,
                labels: known,
                vikunja_id: (!vikunja.is_empty()).then_some(vikunja),
            },
            fresh,
        });
    }
    Ok(out)
}

fn report(parsed: &Parsed, map: &[(String, String)], checked: &[Checked]) -> CsvPreview {
    CsvPreview {
        columns: parsed.columns.clone(),
        mapping: map.iter().cloned().collect(),
        failing: checked.iter().filter(|c| c.row.error.is_some()).count() as i64,
        total: checked.len() as i64,
        rows: checked.iter().map(|c| c.row.clone()).collect(),
    }
}

pub async fn preview(db: &mut PgConnection, project: Uuid, bytes: &[u8], given: &HashMap<String, String>) -> Result<CsvPreview> {
    let parsed = parse(bytes)?;
    let map = mapping(&parsed.columns, given)?;
    let checked = check(db, project, &parsed, &map).await?;
    Ok(report(&parsed, &map, &checked))
}

pub async fn commit(
    change: &mut Change,
    file: &str,
    bytes: &[u8],
    given: &HashMap<String, String>,
    skip: &[i64],
) -> Result<(CsvPreview, Vec<ImportCreated>)> {
    let parsed = parse(bytes)?;
    let map = mapping(&parsed.columns, given)?;
    let project = change.project.clone();
    let checked = check(&mut change.tx, project.id, &parsed, &map).await?;
    let failing: Vec<&Checked> = checked
        .iter()
        .filter(|c| c.row.error.is_some() && !skip.contains(&c.row.row))
        .collect();
    if let Some(first) = failing.first() {
        let more = if failing.len() > 1 {
            format!(" (and {} more rows)", failing.len() - 1)
        } else {
            String::new()
        };
        return Err(ApiError::rule("import.refused").detail(format!(
            "Nothing was imported: row {}: {}{more}",
            first.row.row,
            first.row.error.as_deref().unwrap_or("")
        )));
    }
    // labels the file names that do not exist yet are made once (FR-3.8.6)
    let mut by_name: HashMap<String, Uuid> = HashMap::new();
    for l in crate::task::labels_of(&mut change.tx, project.id).await? {
        by_name.insert(l.name.to_lowercase(), l.id);
    }
    let mut created = Vec::new();
    for c in &checked {
        if skip.contains(&c.row.row) {
            continue;
        }
        let mut ids = c.story.labels.clone();
        for name in &c.fresh {
            let id = match by_name.get(&name.to_lowercase()) {
                Some(id) => *id,
                None => {
                    let id = Uuid::new_v4();
                    sqlx::query("insert into labels (id, project_id, name, color) values ($1, $2, $3, $4)")
                        .bind(id)
                        .bind(project.id)
                        .bind(name)
                        .bind(LABEL_COLOR)
                        .execute(&mut *change.tx)
                        .await?;
                    audit::Entry::new(Some(&change.actor), "label.created")
                        .project(project.id)
                        .target("label", id)
                        .data(json!({"name": name}))
                        .ip(change.ip)
                        .record(&mut *change.tx)
                        .await?;
                    by_name.insert(name.to_lowercase(), id);
                    id
                }
            };
            ids.push(id);
        }
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(*id));
        let story = Imported {
            title: c.story.title.clone(),
            description: c.story.description.clone(),
            status: c.story.status.clone(),
            assignee: c.story.assignee,
            priority: c.story.priority.clone(),
            due_date: c.story.due_date,
            tactic: c.story.tactic,
            labels: ids,
            vikunja_id: c.story.vikunja_id.clone(),
        };
        let (id, number) = import_one(&mut change.tx, &project, &change.actor, &story, file, change.now).await?;
        created.push(ImportCreated {
            id,
            ref_: Some(context::reference(&project.key, number)),
            slug: None,
            title: story.title,
        });
    }
    Ok((report(&parsed, &map, &checked), created))
}
