//! One owner for each gate, 0 to 6.
use super::access::{self, Action};
use crate::api::{Gate, GateList, GateUpdate};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::audit;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use axum::Json;
use axum::extract::{Path, State};
use serde_json::json;
use uuid::Uuid;

pub async fn list(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<GateList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    let rows: Vec<(i16, Option<Uuid>)> =
        sqlx::query_as("select gate_no, owner_user_id from gates where project_id = $1 order by gate_no")
            .bind(found.id)
            .fetch_all(&state.pool)
            .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.1).collect();
    let people = users::briefs(&state.pool, &ids).await?;
    let items = rows
        .into_iter()
        .map(|(gate_no, owner)| Gate {
            gate_no: gate_no.into(),
            owner: owner.and_then(|id| people.get(&id).cloned()),
        })
        .collect();
    Ok(Json(GateList { items }))
}

pub async fn set_owner(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, gate_no)): Path<(String, i16)>,
    StrictJson(change): StrictJson<GateUpdate>,
) -> Result<Json<Gate>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::SetGateOwners)?;
    if !(0..=6).contains(&gate_no) {
        return Err(ApiError::not_found());
    }
    let owner = change.owner_user_id;
    let mut tx = state.pool.begin().await?;
    if let Some(user) = owner {
        let member: Option<i32> =
            sqlx::query_scalar("select 1 from memberships where project_id = $1 and user_id = $2 for share")
                .bind(found.id)
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?;
        if member.is_none() {
            return Err(ApiError::rule("gate.owner_not_member").detail("A gate owner must be a member of the project"));
        }
    }
    sqlx::query(
        "insert into gates (project_id, gate_no, owner_user_id) values ($1, $2, $3)
         on conflict (project_id, gate_no) do update set owner_user_id = excluded.owner_user_id",
    )
    .bind(found.id)
    .bind(gate_no)
    .bind(owner)
    .execute(&mut *tx)
    .await?;
    audit::Entry::new(Some(&actor), "gate.owner_set")
        .project(found.id)
        .target("gate", gate_no)
        .data(json!({"owner": owner.map_or_else(|| "none".to_string(), |id| id.to_string())}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    // pending approvals at the gate go to its new owner (FR-3.2.10)
    crate::task::approvals::hand_over(&mut tx, found.id, &found.key, gate_no, owner, state.clock.now()).await?;
    let people = users::briefs(&mut *tx, &owner.into_iter().collect::<Vec<_>>()).await?;
    tx.commit().await?;
    Ok(Json(Gate {
        gate_no: gate_no.into(),
        owner: owner.and_then(|id| people.get(&id).cloned()),
    }))
}
