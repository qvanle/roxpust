//! The live editing socket: `GET <base>/api/v1/sync?project=<key>&doc=<id>`, or `&story=<ref>` for a description. Text travels as binary frames (a 16-byte
//! block id, then a Yjs update); everything else as JSON with a `type`. What others do arrives through the hub, so it
//! does not matter which instance they are on.
use super::Owner;
use super::ops::{self, Reject, Text};
use crate::platform::access::Actor;
use crate::platform::error::ApiError;
use crate::platform::hub::{Event, Hub};
use crate::platform::state::AppState;
use crate::wiki::content;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

const MAX_MESSAGE: usize = 16 * 1024 * 1024;
const MAX_BINARY: usize = 1024 * 1024;
const SOCKETS_PER_USER: usize = 20;
/// Role and archive state are looked at again at most this often.
const RECHECK: Duration = Duration::from_secs(5);
const PRESENCE_PER_SECOND: u32 = 20;
/// A reader this slow is dropped; its editor connects again.
const SEND_WITHIN: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
pub struct Target {
    project: Option<String>,
    doc: Option<String>,
    story: Option<String>,
}

pub async fn connect(
    State(state): State<AppState>,
    actor: Actor,
    Query(target): Query<Target>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    // a browser names the page that opens a socket; this stands in for the CSRF token, which a socket cannot send
    if headers
        .get(header::ORIGIN)
        .is_some_and(|o| o.as_bytes() != state.config.public_origin.as_bytes())
    {
        return ApiError::forbidden().into_response();
    }
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| serve(state, actor, target, socket))
}

/// One of a user's sockets, counted while it is held.
struct Seat {
    hub: Arc<Hub>,
    user: Option<Uuid>,
}

impl Seat {
    fn take(hub: Arc<Hub>, user: Option<Uuid>) -> Option<Seat> {
        if let Some(user) = user
            && !hub.take_seat(user, SOCKETS_PER_USER)
        {
            return None;
        }
        metrics::gauge!("rox_sync_sockets").increment(1.0);
        Some(Seat { hub, user })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(user) = self.user {
            self.hub.leave_seat(user);
        }
        metrics::gauge!("rox_sync_sockets").decrement(1.0);
    }
}

struct Connection {
    state: AppState,
    actor: Actor,
    owner: Owner,
    socket: WebSocket,
    /// Names this socket in what it sends, so that nothing comes back to it.
    origin: String,
    can_edit: bool,
    checked: Instant,
    presence_window: Instant,
    presence_count: u32,
}

/// The socket is no use any more.
struct Closed;

type Sent = Result<(), Closed>;

async fn send(socket: &mut WebSocket, message: Message) -> Sent {
    match tokio::time::timeout(SEND_WITHIN, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Closed),
    }
}

async fn refuse(mut socket: WebSocket, code: &str) {
    let error = json!({"type": "error", "code": code}).to_string();
    if send(&mut socket, Message::Text(error.into())).await.is_ok() {
        let frame = CloseFrame {
            code: close_code::POLICY,
            reason: "".into(),
        };
        let _ = send(&mut socket, Message::Close(Some(frame))).await;
    }
}

async fn serve(state: AppState, actor: Actor, target: Target, socket: WebSocket) {
    let doc = target.doc.as_deref().and_then(|d| Uuid::parse_str(d).ok());
    let Some(key) = target.project else {
        return refuse(socket, "owner.gone").await;
    };
    let opened = match (doc, target.story.as_deref(), state.pool.acquire().await) {
        (_, _, Err(e)) => Err(e.into()),
        (Some(doc), _, Ok(mut db)) => content::open(&mut db, &actor, &key, doc).await,
        (None, Some(story), Ok(mut db)) => crate::task::description::open(&mut db, &actor, &key, story, state.clock.now()).await,
        (None, None, _) => return refuse(socket, "owner.gone").await,
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(e) if e.status.as_u16() == 403 => return refuse(socket, "role.forbidden").await,
        Err(_) => return refuse(socket, "owner.gone").await,
    };
    let Some(_seat) = Seat::take(state.hub.clone(), actor.user_id) else {
        return refuse(socket, "too_many_sockets").await;
    };
    // before "ready", so that nothing is missed between what the editor loads and what arrives
    let mut changes = state.hub.subscribe_blocks();
    let mut cursors = state.hub.subscribe_presence();
    let mut stopping = state.hub.closed();
    let mut connection = Connection {
        origin: Uuid::new_v4().to_string(),
        can_edit: opened.can_edit,
        owner: opened.owner,
        checked: Instant::now(),
        presence_window: Instant::now(),
        presence_count: 0,
        state,
        actor,
        socket,
    };
    let ready = json!({"type": "ready", "canEdit": opened.can_edit, "title": opened.title});
    if connection.json(ready).await.is_err() {
        return;
    }
    loop {
        let sent = tokio::select! {
            message = connection.socket.recv() => match message {
                Some(Ok(Message::Text(text))) => connection.message(&text).await,
                Some(Ok(Message::Binary(frame))) if frame.len() <= MAX_BINARY => connection.text(&frame).await,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(()),
                _ => Err(Closed),
            },
            change = changes.recv() => match change {
                Ok(event) => connection.relay(&event).await,
                // too far behind, or the server is going: the editor connects again and loads what it lacks
                Err(_) => Err(Closed),
            },
            cursor = cursors.recv() => match cursor {
                Ok(cursor) => connection.cursor(&cursor).await,
                Err(RecvError::Lagged(_)) => Ok(()),
                Err(RecvError::Closed) => Err(Closed),
            },
            // the guard it returns must not live into the other branches
            _ = async { stopping.wait_for(|stop| *stop).await.map(drop) } => Err(Closed),
        };
        if sent.is_err() {
            break;
        }
    }
    let gone = json!({"type": "presence", "origin": connection.origin, "gone": true});
    connection.announce(gone).await;
}

impl Connection {
    async fn json(&mut self, message: Value) -> Sent {
        send(&mut self.socket, Message::Text(message.to_string().into())).await
    }

    async fn editable(&mut self) -> bool {
        if self.checked.elapsed() > RECHECK {
            self.can_edit = match self.state.pool.acquire().await {
                Ok(mut db) => content::can_edit(&mut db, &self.actor, &self.owner).await.unwrap_or(false),
                Err(_) => false,
            };
            self.checked = Instant::now();
        }
        self.can_edit
    }

    async fn message(&mut self, text: &str) -> Sent {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return self.json(json!({"type": "reject", "code": "invalid"})).await;
        };
        let cid = message["cid"].as_str();
        match message["type"].as_str().unwrap_or("") {
            "hello" => match ops::hello(&self.state, &self.owner, &message["blocks"]).await {
                Ok(snapshot) => self.json(snapshot).await,
                Err(r) => self.json(json!({"type": "reject", "code": r.code})).await,
            },
            "ping" => self.json(json!({"type": "pong"})).await,
            "presence" => {
                self.presence(&message).await;
                Ok(())
            }
            "insert" | "move" | "delete" | "restore" | "attrs" | "split" | "join" => {
                if !self.editable().await {
                    return self
                        .rejected(
                            cid,
                            Reject {
                                code: "role.forbidden".into(),
                                current: vec![],
                            },
                        )
                        .await;
                }
                match ops::structure(&self.state, &self.actor, &self.owner, &message, &self.origin).await {
                    Ok(effect) => self.json(json!({"type": "ack", "cid": cid, "effect": effect})).await,
                    Err(r) => self.rejected(cid, r).await,
                }
            }
            _ => self.json(json!({"type": "reject", "cid": cid, "code": "unknown"})).await,
        }
    }

    async fn rejected(&mut self, cid: Option<&str>, r: Reject) -> Sent {
        self.json(json!({"type": "reject", "cid": cid, "code": r.code, "current": r.current}))
            .await
    }

    async fn text(&mut self, frame: &[u8]) -> Sent {
        let Some((id, update)) = frame.split_first_chunk::<16>().filter(|(_, u)| !u.is_empty()) else {
            return Ok(());
        };
        let id = Uuid::from_bytes(*id);
        if !self.editable().await {
            return self.json(json!({"type": "error", "code": "role.forbidden", "id": id})).await;
        }
        match ops::text(&self.state, &self.actor, &self.owner, id, update, &self.origin).await {
            Ok(Text::Relayed) => Ok(()),
            Ok(Text::Gone { by, merged_into }) => {
                let mut gone = json!({"type": "gone", "id": id, "by": by});
                if let Some(into) = merged_into {
                    gone["mergedInto"] = json!(into);
                }
                self.json(gone).await
            }
            Err(r) => self.json(json!({"type": "reject", "code": r.code, "id": id})).await,
        }
    }

    /// A cursor or selection: passed to the doc's other editors, never stored. The server names the sender.
    async fn presence(&mut self, message: &Value) {
        // a flood guard, not a throttle: the editor already sends at most every 100 ms
        if self.presence_window.elapsed() > Duration::from_secs(1) {
            self.presence_window = Instant::now();
            self.presence_count = 0;
        }
        self.presence_count += 1;
        if self.presence_count > PRESENCE_PER_SECOND {
            return;
        }
        let mut out = json!({"type": "presence", "origin": self.origin, "user": self.actor.user_id,
            "handle": self.actor.handle});
        if message["at"].is_object() {
            out["at"] = message["at"].clone();
        }
        self.announce(out).await;
    }

    async fn announce(&mut self, message: Value) {
        if let Err(e) = crate::platform::hub::announce(&self.state.pool, self.owner.id, &message.to_string()).await {
            tracing::debug!("presence was not sent: {e}");
        }
    }

    /// Another editor's cursor.
    async fn cursor(&mut self, cursor: &(Uuid, String)) -> Sent {
        let (doc, message) = cursor;
        if *doc != self.owner.id || message.contains(&format!("\"origin\":\"{}\"", self.origin)) {
            return Ok(());
        }
        send(&mut self.socket, Message::Text(message.clone().into())).await
    }

    /// Another editor's change. Never back to its sender.
    async fn relay(&mut self, event: &Event) -> Sent {
        let payload = &event.payload;
        if event.project_id != Some(self.owner.project)
            || payload["owner"].as_str() != Some(&self.owner.id.to_string())
            || payload["origin"].as_str() == Some(&self.origin)
        {
            return Ok(());
        }
        match event.kind.as_str() {
            "blocks.text" => {
                let id = payload["id"].as_str().and_then(|id| Uuid::parse_str(id).ok());
                let update = payload["update"].as_str().and_then(|u| STANDARD.decode(u).ok());
                let (Some(id), Some(update)) = (id, update) else {
                    return Ok(());
                };
                let frame = [id.as_bytes().as_slice(), &update].concat();
                send(&mut self.socket, Message::Binary(frame.into())).await
            }
            // the blocks were replaced (a version was restored): the editor loads them afresh
            "reset" => self.json(json!({"type": "reset", "by": payload["by"]})).await,
            "blocks.op" => {
                let op = json!({"type": "op", "effect": payload["effect"], "actor": payload["actor"]});
                self.json(op).await
            }
            _ => Ok(()),
        }
    }
}
