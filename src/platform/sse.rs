//! Server-sent event streams. The SSE id is the event's id, so a browser that reconnects with `Last-Event-ID` gets
//! what it missed. A stream ends after 30 minutes, when its reader falls too far behind, or when the server stops.
use super::hub::Event;
use super::state::AppState;
use axum::http::HeaderMap;
use axum::response::sse::{Event as Frame, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::{self, StreamExt};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

const KEEPALIVE: Duration = Duration::from_secs(25);
const LIFETIME: Duration = Duration::from_secs(30 * 60);
const RETRY: Duration = Duration::from_secs(3);

/// The cursor a reconnecting browser sends.
pub fn last_event_id(headers: &HeaderMap) -> Option<i64> {
    let id = headers.get("last-event-id")?.to_str().ok()?.trim().parse().ok()?;
    (id >= 0).then_some(id)
}

/// Counts the open streams for as long as it lives.
struct Open;

impl Open {
    fn new() -> Open {
        metrics::gauge!("rox_sse_streams").increment(1.0);
        Open
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        metrics::gauge!("rox_sse_streams").decrement(1.0);
    }
}

fn frame(event: &Event) -> Frame {
    Frame::default()
        .id(event.id.to_string())
        .event(&event.topic)
        .data(event.body().to_string())
}

/// `live` must be subscribed before `past` is read, so that nothing falls between them.
pub fn stream(
    state: &AppState,
    live: broadcast::Receiver<Arc<Event>>,
    past: Vec<Event>,
    visible: impl Fn(&Event) -> bool + Send + 'static,
) -> Response {
    let mut sent = -1;
    let mut replayed = vec![Frame::default().comment("open").retry(RETRY)];
    for event in past.iter().filter(|e| visible(e)) {
        sent = event.id;
        replayed.push(frame(event));
    }
    let start = (
        live,
        state.hub.closed(),
        visible,
        sent,
        Instant::now() + LIFETIME,
        Open::new(),
    );
    let following = stream::unfold(start, |(mut live, mut closed, visible, mut sent, until, open)| async move {
        loop {
            let next = tokio::select! {
                _ = closed.wait_for(|c| *c) => return None,
                () = tokio::time::sleep_until(until) => return None,
                next = live.recv() => next,
            };
            match next {
                Ok(event) if event.id > sent && visible(&event) => {
                    sent = event.id;
                    return Some((frame(&event), (live, closed, visible, sent, until, open)));
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_) | RecvError::Closed) => return None,
            }
        }
    });
    let frames = stream::iter(replayed).chain(following).map(Ok::<_, Infallible>);
    Sse::new(frames)
        .keep_alive(KeepAlive::new().interval(KEEPALIVE).text("keepalive"))
        .into_response()
}
