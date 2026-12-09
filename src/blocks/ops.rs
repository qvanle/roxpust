//! What an open editor asks for: the state on connect, a text update, or a change to the structure. Each runs in one
//! transaction with the events that tell the other editors.
use super::store::{self, Row};
use super::yjs::{self, Body, Stored};
use super::{Owner, markdown};
use crate::platform::access::Actor;
use crate::platform::error::ApiError;
use crate::platform::events;
use crate::platform::sort_keys;
use crate::platform::state::AppState;
use crate::wiki::content;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const MAX_BLOCKS: i64 = 5_000;
const MAX_UPDATE: usize = 64 * 1024;

/// Why an editor's change was not taken, with the blocks as they are now.
#[derive(Debug)]
pub struct Reject {
    pub code: String,
    pub current: Vec<Value>,
}

impl Reject {
    fn new(code: &str) -> Reject {
        Reject {
            code: code.into(),
            current: vec![],
        }
    }

    fn with(code: &str, row: &Row) -> Reject {
        Reject {
            code: code.into(),
            current: vec![row.meta()],
        }
    }
}

impl From<ApiError> for Reject {
    fn from(e: ApiError) -> Reject {
        Reject::new(e.code)
    }
}

impl From<sqlx::Error> for Reject {
    fn from(e: sqlx::Error) -> Reject {
        ApiError::from(e).into()
    }
}

impl From<yjs::Bad> for Reject {
    fn from(_: yjs::Bad) -> Reject {
        Reject::new("invalid")
    }
}

type Result<T> = std::result::Result<T, Reject>;

fn b64(bytes: &[u8]) -> Value {
    STANDARD.encode(bytes).into()
}

fn unb64(text: &str) -> Result<Vec<u8>> {
    STANDARD.decode(text).map_err(|_| Reject::new("invalid"))
}

fn uuid(value: &Value) -> Result<Uuid> {
    value
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| Reject::new("invalid"))
}

/// What the editor lacks: blocks it has not got or holds at an older version, the ids it holds that are gone, and per
/// live block the text it is missing with the server's own state vector.
pub async fn hello(state: &AppState, owner: &Owner, held: &Value) -> Result<Value> {
    let known: HashMap<Uuid, &Value> = held
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((uuid(&b["id"]).ok()?, b)))
        .collect();
    let rows = store::all(&mut *state.pool.acquire().await?, owner).await?;
    let (mut blocks, mut gone) = (Vec::new(), Vec::new());
    let (mut states, mut vectors) = (Map::new(), Map::new());
    for row in &rows {
        let held = known.get(&row.id);
        if row.deleted() {
            if held.is_some() {
                let mut entry = json!({"id": row.id});
                if let Some(into) = row.merged_into {
                    entry["mergedInto"] = json!(into);
                }
                gone.push(entry);
            }
            continue;
        }
        if held.is_none_or(|h| h["version"].as_i64() != Some(row.version)) {
            blocks.push(row.meta());
        }
        let body = Body::load(&row.stored())?;
        let seen = held.and_then(|h| h["sv"].as_str()).map(unb64).transpose()?;
        let diff = body.diff(&seen.unwrap_or_default())?;
        // two zero bytes: an update with nothing in it
        if diff != [0, 0] {
            states.insert(row.id.to_string(), b64(&diff));
        }
        vectors.insert(row.id.to_string(), b64(&body.vector()));
    }
    Ok(json!({"type": "snapshot", "blocks": blocks, "gone": gone, "states": states, "svs": vectors}))
}

/// What became of a text update.
pub enum Text {
    Relayed,
    /// The block was deleted, or joined into another.
    Gone {
        by: Option<Uuid>,
        merged_into: Option<Uuid>,
    },
}

async fn relay_text(db: &mut PgConnection, owner: &Owner, id: Uuid, update: &[u8], origin: Option<&str>) -> Result<()> {
    let payload = json!({"owner": owner.id, "id": id, "update": b64(update), "origin": origin});
    events::publish(db, Some(owner.project), "blocks", "blocks.text", payload).await?;
    Ok(())
}

/// One text update: kept, then passed on. Typing into a block that is gone is kept too, and follows a join.
pub async fn text(state: &AppState, actor: &Actor, owner: &Owner, id: Uuid, update: &[u8], origin: &str) -> Result<Text> {
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let outcome = text_in(&mut tx, actor, owner, id, update, Some(origin), now).await?;
    tx.commit().await?;
    Ok(outcome)
}

/// [`text`] in the caller's transaction. Without an origin, every open editor gets the update.
pub async fn text_in(
    db: &mut PgConnection,
    actor: &Actor,
    owner: &Owner,
    id: Uuid,
    update: &[u8],
    origin: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Text> {
    if update.len() > MAX_UPDATE {
        return Err(Reject::new("too_large"));
    }
    yjs::check(update)?;
    let row = store::one(db, owner, id).await?.ok_or_else(|| Reject::new("block.gone"))?;
    store::append(db, owner, id, update, Some(actor), now).await?;
    let outcome = if row.deleted() {
        if let (Some(into), Some(at)) = (row.merged_into, &row.merged_pos)
            && let Some(target) = store::one(db, owner, into).await?
            && !target.deleted()
        {
            let moved = Body::load(&target.stored())?.late_join(&Body::load(&row.stored())?, update, at)?;
            store::append(db, owner, into, &moved, Some(actor), now).await?;
            relay_text(db, owner, into, &moved, None).await?;
            content::changed(db, owner, actor, now).await?;
        }
        Text::Gone {
            by: row.deleted_by,
            merged_into: row.merged_into,
        }
    } else {
        relay_text(db, owner, id, update, origin).await?;
        content::changed(db, owner, actor, now).await?;
        Text::Relayed
    };
    Ok(outcome)
}

/// What a structure change did; it is both the sender's answer and what the others apply.
#[derive(Default)]
struct Effect {
    blocks: Vec<Value>,
    states: Map<String, Value>,
    updates: Vec<Value>,
    /// Nothing changed: a message sent again after a lost answer.
    noop: bool,
}

impl Effect {
    fn of(rows: &[Row]) -> Effect {
        Effect {
            blocks: rows.iter().map(Row::meta).collect(),
            ..Effect::default()
        }
    }

    fn noop(row: &Row) -> Effect {
        Effect {
            noop: true,
            ..Effect::of(std::slice::from_ref(row))
        }
    }

    fn value(self, op: &str) -> Value {
        json!({"op": op, "blocks": self.blocks, "states": self.states, "updates": self.updates})
    }
}

/// Runs one structure message under the doc's lock, and returns its effect.
pub async fn structure(state: &AppState, actor: &Actor, owner: &Owner, message: &Value, origin: &str) -> Result<Value> {
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    content::lock_for_edit(&mut tx, actor, owner).await?;
    let effect = structure_in(&mut tx, actor, owner, message, Some(origin), now).await?;
    tx.commit().await?;
    Ok(effect)
}

/// [`structure`] for a caller whose transaction already holds the doc's lock.
pub async fn structure_in(
    db: &mut PgConnection,
    actor: &Actor,
    owner: &Owner,
    message: &Value,
    origin: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Value> {
    let op = message["type"].as_str().unwrap_or("");
    let mut change = Structure {
        db: &mut *db,
        owner,
        actor,
        message,
        now,
    };
    let effect = match op {
        "insert" => change.insert().await?,
        "move" => change.move_block().await?,
        "delete" => change.delete().await?,
        "restore" => change.restore().await?,
        "attrs" => change.attrs().await?,
        "split" => change.split().await?,
        "join" => change.join().await?,
        _ => return Err(Reject::new("unknown")),
    };
    let noop = effect.noop;
    let effect = effect.value(op);
    if !noop {
        content::changed(db, owner, actor, now).await?;
        let payload = json!({"owner": owner.id, "effect": effect, "actor": actor.user_id, "origin": origin});
        events::publish(db, Some(owner.project), "blocks", "blocks.op", payload).await?;
    }
    Ok(effect)
}

struct Structure<'a> {
    db: &'a mut PgConnection,
    owner: &'a Owner,
    actor: &'a Actor,
    message: &'a Value,
    now: DateTime<Utc>,
}

impl Structure<'_> {
    async fn find(&mut self, id: Uuid) -> Result<Option<Row>> {
        Ok(store::one(self.db, self.owner, id).await?)
    }

    async fn reread(&mut self, ids: &[Uuid]) -> Result<Vec<Row>> {
        let mut rows = Vec::with_capacity(ids.len());
        for id in ids {
            rows.push(self.find(*id).await?.ok_or_else(|| Reject::new("block.gone"))?);
        }
        Ok(rows)
    }

    async fn named(&mut self, field: &str) -> Result<Row> {
        let id = uuid(&self.message[field])?;
        self.find(id).await?.ok_or_else(|| Reject::new("block.gone"))
    }

    /// A block named by the message, still there and at the version the sender saw.
    async fn live(&mut self, field: &str, version: &str) -> Result<Row> {
        let row = self.named(field).await?;
        if row.deleted() {
            return Err(Reject::with("block.gone", &row));
        }
        if self.message[version].as_i64().is_some_and(|v| v >= 0 && v != row.version) {
            return Err(Reject::with("version.conflict", &row));
        }
        Ok(row)
    }

    async fn parent(&mut self) -> Result<Option<Uuid>> {
        let message = self.message;
        if !message["parentId"].is_string() {
            return Ok(None);
        }
        match self.find(uuid(&message["parentId"])?).await? {
            Some(row) if !row.deleted() => Ok(Some(row.id)),
            Some(row) => Err(Reject::with("parent.gone", &row)),
            None => Err(Reject::new("parent.gone")),
        }
    }

    /// A sort key after `after` among the parent's live children, without `own`. An anchor that is gone places the
    /// block after its nearest surviving earlier sibling, or first: never a reject.
    async fn key_after(&mut self, parent: Option<Uuid>, after: Option<Uuid>, own: Uuid) -> Result<String> {
        let siblings: Vec<Row> = store::live(self.db, self.owner)
            .await?
            .into_iter()
            .filter(|r| r.parent_block_id == parent && r.id != own)
            .collect();
        let anchor = match after {
            Some(id) => self.find(id).await?,
            None => None,
        };
        let Some(anchor) = anchor else {
            return Ok(sort_keys::between(None, siblings.first().map(|r| r.sort_key.as_str())));
        };
        let (mut before, mut next) = (None::<&str>, None::<&str>);
        for sibling in &siblings {
            if (sibling.sort_key.as_str(), sibling.id) <= (anchor.sort_key.as_str(), anchor.id) {
                before = Some(&sibling.sort_key);
            } else if next.is_none() {
                next = Some(&sibling.sort_key);
            }
        }
        if before.zip(next).is_some_and(|(b, n)| b >= n) {
            next = None;
        }
        Ok(sort_keys::between(before, next))
    }

    fn after_id(&self) -> Result<Option<Uuid>> {
        let after = &self.message["afterId"];
        after.is_string().then(|| uuid(after)).transpose()
    }

    fn kind_of(&self, field: &str, otherwise: &str) -> Result<String> {
        let kind = self.message[field].as_str().unwrap_or(otherwise);
        check_kind(kind)?;
        Ok(kind.to_string())
    }

    fn attributes(&self, field: &str) -> Value {
        let given = &self.message[field];
        if given.is_object() { given.clone() } else { json!({}) }
    }

    async fn room(&mut self) -> Result<bool> {
        Ok(store::count_live(self.db, self.owner).await? < MAX_BLOCKS)
    }

    async fn insert(&mut self) -> Result<Effect> {
        let id = uuid(&self.message["id"])?;
        if let Some(existing) = self.find(id).await? {
            return Ok(Effect::noop(&existing));
        }
        if store::taken(self.db, id).await? {
            return Err(Reject::new("invalid"));
        }
        if !self.room().await? {
            return Err(Reject::new("too_large"));
        }
        let parent = self.parent().await?;
        let sort_key = self.key_after(parent, self.after_id()?, id).await?;
        let sent = self.message["text"].as_str();
        let state = sent.map(unb64).transpose()?;
        if state.as_ref().is_some_and(|s| s.len() > MAX_UPDATE) {
            return Err(Reject::new("too_large"));
        }
        let plain = match &state {
            Some(state) => Body::load(&Stored {
                state: Some(state.clone()),
                updates: vec![],
            })?
            .plain(),
            None => String::new(),
        };
        let kind = self.kind_of("blockType", "paragraph")?;
        let block = store::New {
            id,
            parent,
            sort_key: &sort_key,
            kind: &kind,
            attrs: self.attributes("attrs"),
            ytext: state.as_deref(),
            plain: &plain,
        };
        store::insert(self.db, self.owner, block, self.now).await?;
        let mut effect = Effect::of(&self.reread(&[id]).await?);
        if let Some(sent) = sent {
            effect.states.insert(id.to_string(), sent.into());
        }
        Ok(effect)
    }

    async fn move_block(&mut self) -> Result<Effect> {
        let mut row = self.live("id", "version").await?;
        let parent = self.parent().await?;
        // never under itself or its own child
        let mut above = parent;
        let mut seen = HashSet::new();
        while let Some(id) = above.filter(|id| seen.insert(*id)) {
            if id == row.id {
                return Err(Reject::with("cycle", &row));
            }
            above = self.find(id).await?.and_then(|r| r.parent_block_id);
        }
        row.sort_key = self.key_after(parent, self.after_id()?, row.id).await?;
        row.parent_block_id = parent;
        store::restructure(self.db, &row, self.now).await?;
        Ok(Effect::of(&self.reread(&[row.id]).await?))
    }

    /// A delete carries the deleter's state vector: a block holding text they had not seen stays.
    async fn delete(&mut self) -> Result<Effect> {
        let row = self.live("id", "version").await?;
        let seen = self.message["sv"].as_str().map(unb64).transpose()?;
        if Body::load(&row.stored())?.newer_than(&seen.unwrap_or_default())? {
            return Err(Reject::with("version.conflict", &row));
        }
        let rows = store::live(self.db, self.owner).await?;
        let ids = with_descendants(row.id, &rows);
        store::mark_deleted(self.db, &ids, self.actor.user_id, self.now).await?;
        Ok(Effect::of(&self.reread(&ids).await?))
    }

    /// Undo of a delete while the doc is open, with any text typed into it meanwhile.
    async fn restore(&mut self) -> Result<Effect> {
        let row = self.named("id").await?;
        if !row.deleted() {
            return Ok(Effect::noop(&row));
        }
        if let Some(parent) = row.parent_block_id
            && self.find(parent).await?.is_none_or(|p| p.deleted())
        {
            return Err(Reject::with("parent.gone", &row));
        }
        // what went in the same delete comes back with it
        let together: Vec<Row> = store::all(self.db, self.owner)
            .await?
            .into_iter()
            .filter(|r| r.deleted_at == row.deleted_at && r.merged_into.is_none())
            .collect();
        let ids = with_descendants(row.id, &together);
        store::undelete(self.db, &ids, self.now).await?;
        let rows = self.reread(&ids).await?;
        let mut effect = Effect::of(&rows);
        for row in &rows {
            let state = Body::load(&row.stored())?.state();
            effect.states.insert(row.id.to_string(), b64(&state));
        }
        Ok(effect)
    }

    async fn attrs(&mut self) -> Result<Effect> {
        let mut row = self.live("id", "version").await?;
        let mut attributes = row.attributes();
        for (key, value) in self.message["patch"].as_object().into_iter().flatten() {
            if key == "type" {
                let kind = value.as_str().ok_or_else(|| Reject::new("invalid"))?;
                check_kind(kind)?;
                row.kind = kind.to_string();
            } else if value.is_null() {
                attributes.shift_remove(key);
            } else {
                attributes.insert(key.clone(), value.clone());
            }
        }
        row.attrs = attributes.into();
        store::restructure(self.db, &row, self.now).await?;
        Ok(Effect::of(&self.reread(&[row.id]).await?))
    }

    /// Enter in the middle: the tail moves to a new block, cut at a relative position.
    async fn split(&mut self) -> Result<Effect> {
        let new_id = uuid(&self.message["newId"])?;
        if let Some(already) = self.find(new_id).await? {
            return Ok(Effect::noop(&already));
        }
        if store::taken(self.db, new_id).await? {
            return Err(Reject::new("invalid"));
        }
        let row = self.live("id", "version").await?;
        if !self.room().await? {
            return Err(Reject::with("too_large", &row));
        }
        store::lock(self.db, row.id).await?;
        // read again under the lock, so that no compaction runs between
        let row = self.live("id", "version").await?;
        let at = self.message["at"].as_str().filter(|s| !s.is_empty()).map(unb64).transpose()?;
        let body = Body::load(&row.stored())?;
        let (update, tail) = body.split(at.as_deref());
        store::append(self.db, self.owner, row.id, &update, Some(self.actor), self.now).await?;
        store::set_plain(self.db, row.id, &body.plain()).await?;
        let sort_key = self.key_after(row.parent_block_id, Some(row.id), new_id).await?;
        let kind = self.kind_of("newType", &row.kind)?;
        let state = Body::from_delta(&tail).state();
        let block = store::New {
            id: new_id,
            parent: row.parent_block_id,
            sort_key: &sort_key,
            kind: &kind,
            attrs: self.attributes("newAttrs"),
            ytext: Some(&state),
            plain: &markdown::plain_text(&tail),
        };
        store::insert(self.db, self.owner, block, self.now).await?;
        store::bump(self.db, row.id, self.now).await?;
        let mut effect = Effect::of(&self.reread(&[row.id, new_id]).await?);
        effect.states.insert(new_id.to_string(), b64(&state));
        effect.updates.push(json!({"id": row.id, "update": b64(&update)}));
        Ok(effect)
    }

    /// Backspace at the start: the block's text is added to the one before it, which it is merged into.
    async fn join(&mut self) -> Result<Effect> {
        let from = self.live("id", "version").await?;
        let into = self.live("intoId", "intoVersion").await?;
        if from.id == into.id {
            return Err(Reject::with("invalid", &from));
        }
        store::lock(self.db, into.id).await?;
        let into = self.live("intoId", "intoVersion").await?;
        let body = Body::load(&into.stored())?;
        let (update, merged_at) = body.join(&Body::load(&from.stored())?)?;
        store::append(self.db, self.owner, into.id, &update, Some(self.actor), self.now).await?;
        store::set_plain(self.db, into.id, &body.plain()).await?;
        store::mark_joined(self.db, from.id, into.id, &merged_at, self.actor.user_id, self.now).await?;
        store::bump(self.db, into.id, self.now).await?;
        // children of the joined block move to the block it joined
        for mut child in store::live(self.db, self.owner).await? {
            if child.parent_block_id == Some(from.id) && child.id != into.id {
                child.parent_block_id = Some(into.id);
                store::restructure(self.db, &child, self.now).await?;
            }
        }
        let mut effect = Effect::of(&self.reread(&[into.id, from.id]).await?);
        effect.updates.push(json!({"id": into.id, "update": b64(&update)}));
        Ok(effect)
    }
}

fn check_kind(kind: &str) -> Result<()> {
    const KINDS: [&str; 8] = ["table", "row", "cell", "divider", "image", "file", "doc_link", "task_list"];
    if markdown::has_text(kind) || KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(Reject::new("invalid"))
    }
}

/// The block and every block under it among `rows`, in their order.
fn with_descendants(root: Uuid, rows: &[Row]) -> Vec<Uuid> {
    let mut found = HashSet::from([root]);
    loop {
        let before = found.len();
        for row in rows {
            if row.parent_block_id.is_some_and(|p| found.contains(&p)) {
                found.insert(row.id);
            }
        }
        if found.len() == before {
            break;
        }
    }
    rows.iter().filter(|r| found.contains(&r.id)).map(|r| r.id).collect()
}
