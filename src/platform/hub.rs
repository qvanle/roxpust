//! Live fan-out on one instance. One connection outside the pool listens; each event is read once and offered to
//! every open stream, which keeps what is for its reader.
use super::events::CHANNEL;
use super::state::AppState;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgPoolOptions};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

/// A stream this far behind is closed; its browser reconnects and replays.
const BACKLOG: usize = 1_000;
/// Ids are taken at insert and committed in any order, so catch-up re-reads this far behind the last one seen.
const MARGIN: i64 = 1_000;
const BATCH: i64 = 500;
const REMEMBERED: usize = 10_000;
/// Cursors of open editors: passed between instances, never stored.
const PRESENCE: &str = "rox_presence";
/// A notification holds 8000 bytes at most; a longer cursor message is dropped.
const MAX_PRESENCE: usize = 7_900;

#[derive(Debug, sqlx::FromRow)]
pub struct Event {
    pub id: i64,
    pub project_id: Option<Uuid>,
    pub topic: String,
    pub kind: String,
    pub payload: Value,
    pub at: DateTime<Utc>,
}

const SELECT: &str = "select id, project_id, topic, kind, payload, at from events";

impl Event {
    /// The `data` of the server-sent event.
    pub fn body(&self) -> Value {
        json!({
            "id": self.id,
            "topic": self.topic,
            "kind": self.kind,
            "at": self.at.to_rfc3339_opts(SecondsFormat::AutoSi, true),
            "payload": self.payload,
        })
    }

    /// Whether the event names this user: "forUsers" on a notice, "users" on an approval.
    pub fn names(&self, user: Uuid) -> bool {
        let user = user.to_string();
        matches!(self.topic.as_str(), "notification" | "approval")
            && ["forUsers", "users"]
                .iter()
                .filter_map(|field| self.payload[field].as_array())
                .flatten()
                .any(|named| named.as_str() == Some(&user))
    }
}

pub struct Hub {
    // ponytail: every stream sees every event; keep a channel per project if one instance gets busy
    events: broadcast::Sender<Arc<Event>>,
    /// Block changes, for open editors alone: typing must not push the other streams behind.
    blocks: broadcast::Sender<Arc<Event>>,
    /// The doc and the message.
    presence: broadcast::Sender<Arc<(Uuid, String)>>,
    /// Open editing sockets per user.
    seats: Mutex<HashMap<Uuid, usize>>,
    /// Counts the times listening started.
    listening: watch::Sender<u64>,
    closed: watch::Sender<bool>,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub {
            events: broadcast::Sender::new(BACKLOG),
            blocks: broadcast::Sender::new(BACKLOG),
            presence: broadcast::Sender::new(BACKLOG),
            seats: Mutex::default(),
            listening: watch::Sender::new(0),
            closed: watch::Sender::new(false),
        }
    }
}

impl Hub {
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.events.subscribe()
    }

    pub fn subscribe_blocks(&self) -> broadcast::Receiver<Arc<Event>> {
        self.blocks.subscribe()
    }

    pub fn subscribe_presence(&self) -> broadcast::Receiver<Arc<(Uuid, String)>> {
        self.presence.subscribe()
    }

    /// False when the user already holds `limit` sockets.
    pub fn take_seat(&self, user: Uuid, limit: usize) -> bool {
        let mut seats = self.seats.lock().unwrap_or_else(|e| e.into_inner());
        let held = seats.entry(user).or_default();
        if *held >= limit {
            return false;
        }
        *held += 1;
        true
    }

    pub fn leave_seat(&self, user: Uuid) {
        let mut seats = self.seats.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(held) = seats.get_mut(&user) {
            *held = held.saturating_sub(1);
            if *held == 0 {
                seats.remove(&user);
            }
        }
    }

    /// Ends every open stream, so that the server can stop.
    pub fn close(&self) {
        self.closed.send_replace(true);
    }

    pub fn closed(&self) -> watch::Receiver<bool> {
        self.closed.subscribe()
    }

    pub fn listening(&self) -> watch::Receiver<u64> {
        self.listening.subscribe()
    }
}

/// One project's events after a cursor, at most 24 hours old.
pub async fn replay_project(db: &PgPool, project: Uuid, after: i64) -> Result<Vec<Event>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{SELECT} where project_id = $1 and id > $2 and at > now() - interval '24 hours' and topic <> 'blocks'
         order by id"
    ))
    .bind(project)
    .bind(after)
    .fetch_all(db)
    .await
}

/// A user's own events after a cursor, at most 24 hours old.
pub async fn replay_user(db: &PgPool, user: Uuid, after: i64) -> Result<Vec<Event>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{SELECT} where id > $1 and at > now() - interval '24 hours' and topic in ('notification', 'approval')
         and (payload->'forUsers' @> jsonb_build_array($2::text) or payload->'users' @> jsonb_build_array($2::text))
         order by id"
    ))
    .bind(after)
    .bind(user.to_string())
    .fetch_all(db)
    .await
}

/// What has been handed out, so that a notification and a catch-up never give the same event twice.
#[derive(Default)]
struct Delivered {
    ids: HashSet<i64>,
    order: VecDeque<i64>,
    last: i64,
}

impl Delivered {
    /// False when it was handed out before.
    fn add(&mut self, id: i64) -> bool {
        if !self.ids.insert(id) {
            return false;
        }
        self.order.push_back(id);
        if self.order.len() > REMEMBERED
            && let Some(old) = self.order.pop_front()
        {
            self.ids.remove(&old);
        }
        self.last = self.last.max(id);
        true
    }
}

fn hand(state: &AppState, delivered: &mut Delivered, event: Event) {
    if !delivered.add(event.id) {
        return;
    }
    let lag = (Utc::now() - event.at).to_std().unwrap_or_default();
    metrics::histogram!("rox_events_lag_seconds").record(lag.as_secs_f64());
    // an error only means that no stream is open
    let channel = if event.topic == "blocks" {
        &state.hub.blocks
    } else {
        &state.hub.events
    };
    let _ = channel.send(Arc::new(event));
}

/// Sends a cursor message about a doc to every instance's editors.
pub async fn announce(db: &PgPool, doc: Uuid, message: &str) -> Result<(), sqlx::Error> {
    let payload = format!("{doc}|{message}");
    if payload.len() > MAX_PRESENCE {
        return Ok(());
    }
    sqlx::query("select pg_notify($1, $2)")
        .bind(PRESENCE)
        .bind(payload)
        .execute(db)
        .await?;
    Ok(())
}

/// Listens for the life of the process, reconnecting with a growing pause and catching up on what it missed.
pub async fn listen(state: AppState) {
    let mut delivered = Delivered::default();
    let mut started = false;
    let mut pause = Duration::from_millis(250);
    loop {
        let error = match attempt(&state, &mut delivered, &mut started, &mut pause).await {
            Ok(()) => "the connection closed".to_string(),
            Err(e) => e.to_string(),
        };
        tracing::warn!(
            "event listener lost its connection ({error}); reconnecting in {} ms",
            pause.as_millis()
        );
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(10));
    }
}

async fn attempt(
    state: &AppState,
    delivered: &mut Delivered,
    started: &mut bool,
    pause: &mut Duration,
) -> Result<(), sqlx::Error> {
    // its own connection: held for the life of the process, so never one of the request pool's
    let own = PgPoolOptions::new()
        .max_connections(1)
        .max_lifetime(None)
        .idle_timeout(None)
        .connect_with((*state.pool.connect_options()).clone().application_name("roxpust-events"))
        .await?;
    let mut listener = PgListener::connect_with(&own).await?;
    listener.eager_reconnect(false);
    listener.listen_all([CHANNEL, PRESENCE]).await?;
    if !*started {
        delivered.last = sqlx::query_scalar("select coalesce(max(id), 0) from events")
            .fetch_one(&state.pool)
            .await?;
        *started = true;
    } else {
        let mut from = (delivered.last - MARGIN).max(0);
        loop {
            let batch: Vec<Event> = sqlx::query_as(&format!("{SELECT} where id > $1 order by id limit $2"))
                .bind(from)
                .bind(BATCH)
                .fetch_all(&state.pool)
                .await?;
            let Some(last) = batch.last() else { break };
            from = last.id;
            for event in batch {
                hand(state, delivered, event);
            }
        }
    }
    *pause = Duration::from_millis(250);
    state.hub.listening.send_modify(|n| *n += 1);
    loop {
        match tokio::time::timeout(Duration::from_secs(5), listener.try_recv()).await {
            // a quiet spell: a dead connection shows itself only when used
            Err(_) => {
                sqlx::query("select 1").execute(&mut listener).await?;
            }
            Ok(Ok(Some(notice))) if notice.channel() == PRESENCE => {
                if let Some((doc, message)) = notice.payload().split_once('|')
                    && let Ok(doc) = Uuid::parse_str(doc)
                {
                    let _ = state.hub.presence.send(Arc::new((doc, message.to_string())));
                }
            }
            Ok(Ok(Some(notice))) => {
                let Ok(id) = notice.payload().parse::<i64>() else {
                    continue;
                };
                if !delivered.ids.contains(&id) {
                    let event: Option<Event> = sqlx::query_as(&format!("{SELECT} where id = $1"))
                        .bind(id)
                        .fetch_optional(&state.pool)
                        .await?;
                    if let Some(event) = event {
                        hand(state, delivered, event);
                    }
                }
            }
            Ok(Ok(None)) => return Ok(()),
            Ok(Err(e)) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_handed_out_once_and_old_ones_are_forgotten() {
        let mut delivered = Delivered::default();
        assert!(delivered.add(5));
        assert!(!delivered.add(5));
        assert!(delivered.add(3));
        assert_eq!(delivered.last, 5);
        for id in 100..100 + REMEMBERED as i64 {
            delivered.add(id);
        }
        assert_eq!((delivered.ids.len(), delivered.ids.contains(&5)), (REMEMBERED, false));
    }
}
