//! GET /search (FR-2.7.1, FR-2.7.2, FR-3.1.12): references and titles before bodies, with the best passage as a
//! snippet. Every hit is checked again against the database before it is returned (card #222 R3), so one the caller
//! may not see, or archived or deleted since it was indexed, never shows.
use super::source;
use crate::api::{SearchHit, SearchHitKind, SearchResults, SnippetPart};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::project::access::Action;
use crate::task::reading;
use axum::Json;
use axum::extract::{Path, Query, State};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;
use uuid::Uuid;

const PRE: &str = "\u{1}";
const POST: &str = "\u{2}";

#[derive(Deserialize)]
pub struct Params {
    q: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    author: Option<String>,
    status: Option<String>,
    archived: Option<bool>,
    limit: Option<i64>,
}

/// A value inside a Meilisearch filter.
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The highlighted passage cut into plain and matched parts.
pub fn parts(text: &str) -> Vec<SnippetPart> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(s) = rest.find(PRE) {
        out.push((rest[..s].to_string(), false));
        let after = &rest[s + PRE.len()..];
        let e = after.find(POST).unwrap_or(after.len());
        out.push((after[..e].to_string(), true));
        rest = after.get(e + POST.len()..).unwrap_or("");
    }
    out.push((rest.to_string(), false));
    out.into_iter()
        .filter(|(t, _)| !t.is_empty())
        .map(|(text, hit)| SnippetPart { text, hit })
        .collect()
}

/// `ALPHA-12`, with a key that may hold hyphens: the key and the number.
pub fn story_id(q: &str) -> Option<(String, i32)> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([A-Za-z][A-Za-z0-9-]*)-(\d{1,9})$").expect("a pattern"));
    let c = ID.captures(q.trim())?;
    Some((c[1].to_lowercase(), c[2].parse().ok()?))
}

pub async fn search(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    Query(p): Query<Params>,
) -> Result<Json<SearchResults>> {
    let q = p.q.trim().to_string();
    if q.is_empty() || p.q.encode_utf16().count() > 200 {
        return Err(ApiError::invalid_field("q", "size"));
    }
    let size = p.limit.unwrap_or(20);
    if !(1..=50).contains(&size) {
        return Err(ApiError::invalid_field("limit", "range"));
    }
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let Some(search) = state.search.clone() else {
        return Err(super::meili::unavailable("ROX_SEARCH_URL is not set"));
    };
    let archived = p.archived.unwrap_or(false);
    let mut filter = vec![
        format!("projectId = {}", quote(&project.id.to_string())),
        format!("archived = {archived}"),
    ];
    if let Some(t) = p.kind.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        filter.push(format!("type = {}", quote(&t.to_lowercase())));
    }
    if let Some(s) = p.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        filter.push(format!("status = {}", quote(&s.to_lowercase())));
    }
    if let Some(a) = p.author.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        let handle = a.trim_start_matches('@');
        let user: Option<Uuid> = sqlx::query_scalar("select id from users where handle = $1::citext")
            .bind(handle)
            .fetch_optional(&mut *db)
            .await?;
        let Some(user) = user else {
            return Ok(Json(SearchResults { items: vec![] }));
        };
        filter.push(format!("author = {}", quote(&user.to_string())));
    }
    let wanted = (size * 2).min(100); // room for hits the re-check drops
    let query = |q: &str, filter: &[String]| {
        json!({
            "q": q,
            "filter": filter.join(" AND "),
            "limit": wanted,
            "attributesToRetrieve": ["id", "kind", "type", "title", "status", "slug", "number", "updatedAt"],
            "attributesToCrop": ["body"],
            "cropLength": 30,
            "cropMarker": "…",
            "attributesToHighlight": ["body"],
            "highlightPreTag": PRE,
            "highlightPostTag": POST,
        })
    };
    let mut hits = Vec::new();
    // a story ID with this project's key, or an old one in its 90 days, finds the story first (FR-3.1.12)
    if let Some((k, number)) = story_id(&q) {
        let ours: bool = sqlx::query_scalar(
            "select exists (select 1 from project_keys where key = $1::citext and project_id = $2
                 and (is_current or reserved_until > $3))",
        )
        .bind(&k)
        .bind(project.id)
        .bind(state.clock.now())
        .fetch_one(&mut *db)
        .await?;
        if ours {
            let mut f = filter.clone();
            f.push("kind = \"story\"".into());
            f.push(format!("number = {number}"));
            hits.extend(search.meili.search(&search.index, &query("", &f)).await?);
        }
    }
    hits.extend(search.meili.search(&search.index, &query(&q, &filter)).await?);

    let mut ids: Vec<Uuid> = hits
        .iter()
        .filter_map(|h| h["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()))
        .collect();
    ids.dedup();
    let live = source::live(&mut db, project.id, &ids).await?;
    let mut shown = HashSet::new();
    let mut items = Vec::new();
    for h in &hits {
        let Some(id) = h["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) else {
            continue;
        };
        if live.get(&id) != Some(&archived) || !shown.insert(id) {
            continue;
        }
        items.push(hit(id, h, &project.key));
        if items.len() as i64 >= size {
            break;
        }
    }
    Ok(Json(SearchResults { items }))
}

/// A story's ID is made with the current key, whatever key it was indexed under.
fn hit(id: Uuid, h: &Value, key: &str) -> SearchHit {
    let text = |name: &str| h[name].as_str().map(String::from);
    let body = h["_formatted"]["body"].as_str().unwrap_or("");
    let story = h["kind"] == "story";
    SearchHit {
        kind: if story { SearchHitKind::Story } else { SearchHitKind::Doc },
        id,
        title: text("title").unwrap_or_default(),
        type_: text("type").unwrap_or_default(),
        status: text("status"),
        archived: h["archived"].as_bool().unwrap_or(false),
        slug: text("slug"),
        ref_: h["number"]
            .as_i64()
            .filter(|_| story)
            .map(|n| crate::task::context::reference(key, n as i32)),
        snippet: parts(body),
        updated_at: h["updatedAt"].as_str().and_then(|t| t.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_split_on_the_marks() {
        let p = parts("the \u{1}runbook\u{2} for \u{1}disks\u{2}");
        let got: Vec<(&str, bool)> = p.iter().map(|p| (p.text.as_str(), p.hit)).collect();
        assert_eq!(
            got,
            vec![("the ", false), ("runbook", true), (" for ", false), ("disks", true)]
        );
        assert!(parts("").is_empty());
        let open = parts("a \u{1}b");
        assert_eq!(open.last().map(|p| (p.text.as_str(), p.hit)), Some(("b", true)));
    }

    #[test]
    fn story_ids_take_keys_with_hyphens() {
        assert_eq!(story_id(" ALPHA-12 "), Some(("alpha".into(), 12)));
        assert_eq!(story_id("ops-team-7"), Some(("ops-team".into(), 7)));
        assert_eq!(story_id("runbook"), None);
        assert_eq!(story_id("12-3"), None);
    }

    #[test]
    fn filter_values_are_quoted() {
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
