//! The indexer (card #222 R1, R4): every 2 seconds it reads the events after its cursor in id order and re-reads each
//! doc or story they name; body edits arrive as `blocks` events naming their owner. A transaction that took an event id
//! early can commit behind the cursor, so each tick also re-reads the last 5 minutes for events it has not handled;
//! indexing is idempotent, so after a restart that window is simply indexed again. When the events it needs are gone
//! (more than 24 hours behind) or there is no index, it rebuilds instead: a full index built beside the live one and
//! swapped in, so search keeps answering meanwhile.
use super::{Search, source};
use crate::platform::error::Result;
use crate::platform::state::AppState;
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::{HashSet, VecDeque};
use uuid::Uuid;

/// Raised when the index settings change, so the next tick rebuilds.
pub const CONSUMER: &str = "meilisearch-v1";
const BATCH: i64 = 2000;
const BULK: usize = 500;
/// `project` events (a new key) re-read the project's stories, whose IDs carry the key.
const TOPICS: &str = "topic in ('doc', 'story', 'blocks', 'project')";

/// Event ids handled lately, so the look-back window skips them.
#[derive(Default)]
pub struct Seen {
    ids: HashSet<i64>,
    order: VecDeque<i64>,
}

impl Seen {
    const MAX: usize = 50_000;

    fn add(&mut self, id: i64) {
        if self.ids.insert(id) {
            self.order.push_back(id);
            if self.order.len() > Self::MAX
                && let Some(old) = self.order.pop_front()
            {
                self.ids.remove(&old);
            }
        }
    }

    fn contains(&self, id: i64) -> bool {
        self.ids.contains(&id)
    }
}

type EventRow = (i64, String, Value, Option<Uuid>);

/// The docs and stories some events name, each once, in the order first named; their ids count as seen.
pub fn named(seen: &mut Seen, rows: &[EventRow]) -> Vec<(Uuid, String)> {
    let mut out: Vec<(Uuid, String)> = Vec::new();
    let mut have = HashSet::new();
    for (id, topic, payload, project) in rows {
        seen.add(*id);
        let named = match topic.as_str() {
            "project" => *project,
            "blocks" => payload["owner"].as_str().and_then(|s| Uuid::parse_str(s).ok()),
            _ => payload["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()),
        };
        let Some(u) = named else {
            continue;
        };
        if have.insert(u) {
            out.push((u, topic.clone()));
        }
    }
    out
}

async fn offset(db: &mut PgConnection) -> Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("select last_event_id from indexer_offsets where consumer = $1")
            .bind(CONSUMER)
            .fetch_optional(db)
            .await?,
    )
}

async fn set_offset(db: &mut PgConnection, to: i64) -> Result<()> {
    sqlx::query(
        "insert into indexer_offsets (consumer, last_event_id, updated_at) values ($1, $2, now())
         on conflict (consumer) do update set last_event_id = excluded.last_event_id, updated_at = now()",
    )
    .bind(CONSUMER)
    .bind(to)
    .execute(db)
    .await?;
    Ok(())
}

/// Re-reads the named items and writes or removes them; returns how many.
async fn apply(search: &Search, db: &mut PgConnection, named: Vec<(Uuid, String)>) -> Result<u64> {
    let mut put = Vec::new();
    let mut remove = Vec::new();
    for (id, topic) in named {
        if topic == "project" {
            for story in source::stories_of(db, id).await? {
                if let Some(e) = source::story(db, story).await? {
                    put.push(source::entry(&e));
                }
            }
            continue;
        }
        match source::load(db, id, &topic).await? {
            Some(e) => put.push(source::entry(&e)),
            None => remove.push(id.to_string()),
        }
    }
    search.meili.put(&search.index, &put).await?;
    search.meili.remove(&search.index, &remove).await?;
    Ok((put.len() + remove.len()) as u64)
}

/// One tick: everything the events name up to a second ago, then the late commits.
pub async fn tick(state: AppState) -> Result<u64> {
    let Some(search) = state.search.clone() else {
        return Ok(0);
    };
    if !search.indexer {
        return Ok(0);
    }
    let _one = search.running.lock().await;
    let mut db = state.pool.acquire().await?;
    let start = offset(&mut db).await?;
    let oldest: Option<i64> = sqlx::query_scalar("select min(id) from events").fetch_one(&mut *db).await?;
    let Some(mut at) = start.filter(|o| oldest.is_none_or(|old| *o >= old - 1)) else {
        drop(db);
        return rebuild_locked(&state, &search).await;
    };
    if !search.meili.exists(&search.index).await? {
        drop(db);
        return rebuild_locked(&state, &search).await;
    }
    let mut n = 0;
    loop {
        // a moment's grace: a transaction that took an id earlier may commit a little later
        let rows: Vec<EventRow> = sqlx::query_as(&format!(
            "select id, topic, payload, project_id from events where id > $1 and {TOPICS} and at < now() - interval '1 second'
             order by id limit $2"
        ))
        .bind(at)
        .bind(BATCH)
        .fetch_all(&mut *db)
        .await?;
        let Some(last) = rows.last().map(|r| r.0) else {
            break;
        };
        let names = named(&mut search.seen.lock().expect("seen"), &rows);
        n += apply(&search, &mut db, names).await?;
        at = last;
        set_offset(&mut db, at).await?;
        if (rows.len() as i64) < BATCH {
            break;
        }
    }
    Ok(n + late(&search, &mut db, at).await?)
}

/// Events at or behind the cursor from the last 5 minutes that this process has not handled.
async fn late(search: &Search, db: &mut PgConnection, at: i64) -> Result<u64> {
    let rows: Vec<EventRow> = sqlx::query_as(&format!(
        "select id, topic, payload, project_id from events where id <= $1 and {TOPICS} and at > now() - interval '5 minutes'
         order by id"
    ))
    .bind(at)
    .fetch_all(&mut *db)
    .await?;
    let names = {
        let mut seen = search.seen.lock().expect("seen");
        let fresh: Vec<EventRow> = rows.into_iter().filter(|r| !seen.contains(r.0)).collect();
        named(&mut seen, &fresh)
    };
    if names.is_empty() {
        return Ok(0);
    }
    apply(search, db, names).await
}

/// The Search reindex job: a full index built beside the live one, then swapped in.
pub async fn reindex(state: AppState) -> Result<u64> {
    let Some(search) = state.search.clone() else {
        return Ok(0);
    };
    let _one = search.running.lock().await;
    rebuild_locked(&state, &search).await
}

async fn rebuild_locked(state: &AppState, search: &Search) -> Result<u64> {
    let mut db = state.pool.acquire().await?;
    // events after this are replayed into the new index by the next ticks
    let up_to: i64 = sqlx::query_scalar("select coalesce(max(id), 0) from events")
        .fetch_one(&mut *db)
        .await?;
    let next = format!("{}_next", search.index);
    search.meili.create(&next).await?;
    let mut batch = Vec::new();
    let mut n = 0;
    for (id, kind) in source::all(&mut db).await? {
        let found = match kind {
            "doc" => source::doc(&mut db, id).await?,
            _ => source::story(&mut db, id).await?,
        };
        if let Some(e) = found {
            batch.push(source::entry(&e));
        }
        if batch.len() >= BULK {
            search.meili.put(&next, &batch).await?;
            n += batch.len() as u64;
            batch.clear();
        }
    }
    search.meili.put(&next, &batch).await?;
    n += batch.len() as u64;
    search.meili.swap(&search.index, &next).await?;
    set_offset(&mut db, up_to).await?;
    tracing::info!(items = n, "search index rebuilt");
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn events_name_each_item_once_and_body_edits_name_their_owner() {
        let doc = Uuid::new_v4();
        let story = Uuid::new_v4();
        let project = Uuid::new_v4();
        let rows = vec![
            (1, "doc".to_string(), json!({"id": doc}), Some(project)),
            (
                2,
                "blocks".to_string(),
                json!({"owner": doc, "id": Uuid::new_v4()}),
                Some(project),
            ),
            (3, "story".to_string(), json!({"id": story}), Some(project)),
            (4, "story".to_string(), json!({"id": "not an id"}), Some(project)),
            (5, "project".to_string(), json!({"key": "core"}), Some(project)),
        ];
        let mut seen = Seen::default();
        let names = named(&mut seen, &rows);
        let want = vec![
            (doc, "doc".to_string()),
            (story, "story".to_string()),
            (project, "project".to_string()),
        ];
        assert_eq!(names, want);
        assert!((1..=5).all(|i| seen.contains(i)));
    }

    #[test]
    fn the_seen_set_forgets_the_oldest() {
        let mut seen = Seen::default();
        for i in 0..(Seen::MAX as i64 + 10) {
            seen.add(i);
        }
        assert!(!seen.contains(0));
        assert!(seen.contains(Seen::MAX as i64 + 9));
        assert_eq!(seen.ids.len(), Seen::MAX);
    }
}
