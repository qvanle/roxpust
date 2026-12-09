//! A project's live stream, and who on it receives what.
use super::access::{self, Action, ProjectRef};
use crate::api::Role;
use crate::platform::access::Actor;
use crate::platform::error::Result;
use crate::platform::hub::{self, Event};
use crate::platform::sse;
use crate::platform::state::AppState;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use uuid::Uuid;

/// Every reader, unless the payload narrows it: to named users, or to a role and above. A site admin who is not a
/// member counts as a guest.
fn visible(event: &Event, user: Option<Uuid>, role: Option<Role>) -> bool {
    let me = user.map(|u| u.to_string());
    let is_me = |named: &serde_json::Value| me.is_some() && named.as_str() == me.as_deref();
    if let Some(users) = event.payload["forUsers"].as_array() {
        return users.iter().any(is_me);
    }
    if !event.payload["forUser"].is_null() {
        return is_me(&event.payload["forUser"]);
    }
    let rank = |role: Role| match role {
        Role::Owner => 0,
        Role::Admin => 1,
        Role::Member => 2,
        Role::Guest => 3,
    };
    match event.payload["minRole"].as_str() {
        None => true,
        Some(needed) => needed
            .parse::<Role>()
            .is_ok_and(|needed| rank(role.unwrap_or(Role::Guest)) <= rank(needed)),
    }
}

pub async fn events(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let found: ProjectRef = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    let live = state.hub.subscribe();
    let past = match sse::last_event_id(&headers) {
        Some(after) => hub::replay_project(&state.pool, found.id, after).await?,
        None => Vec::new(),
    };
    let (project, user, role) = (found.id, actor.user_id, found.role);
    Ok(sse::stream(&state, live, past, move |e| {
        e.project_id == Some(project) && visible(e, user, role)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn event(payload: Value) -> Event {
        Event {
            id: 1,
            project_id: None,
            topic: "project".into(),
            kind: "x".into(),
            payload,
            at: chrono::Utc::now(),
        }
    }

    #[test]
    fn who_sees_an_event() {
        let (me, other) = (Uuid::new_v4(), Uuid::new_v4());
        let sees = |payload: Value, role| visible(&event(payload), Some(me), role);
        assert!(sees(json!({}), Some(Role::Guest)));
        assert!(sees(json!({"forUsers": [me]}), None));
        assert!(!sees(json!({"forUsers": [other]}), Some(Role::Owner)));
        assert!(sees(json!({"forUser": me}), Some(Role::Guest)));
        assert!(!sees(json!({"forUser": other}), Some(Role::Owner)));
        assert!(sees(json!({"minRole": "admin"}), Some(Role::Owner)));
        assert!(!sees(json!({"minRole": "admin"}), Some(Role::Member)));
        assert!(!sees(json!({"minRole": "member"}), None));
        assert!(!visible(&event(json!({"forUsers": [me]})), None, None));
    }
}
