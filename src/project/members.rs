//! Who is in a project: members, and invites for people who have no account yet.
use super::access::{self, Action, ProjectRef};
use crate::api::{Invite, InviteList, InviteStatus, Member, MemberAdd, MemberAdded, MemberList, MemberRoleChange, Role};
use crate::identity::users;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::json::StrictJson;
use crate::platform::state::AppState;
use crate::platform::web::ClientIp;
use crate::platform::{audit, events};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use std::net::IpAddr;
use uuid::Uuid;

const INVITE_VALID: Duration = Duration::days(14);

/// The right needed to give or take a role.
fn action_for(role: Role) -> Action {
    match role {
        Role::Owner => Action::ManageOwners,
        Role::Admin => Action::ManageAdmins,
        Role::Member | Role::Guest => Action::ManageMembersAndGuests,
    }
}

fn last_owner() -> ApiError {
    ApiError::rule("owner.last").detail("A project needs at least one Owner")
}

async fn members(db: &PgPool, project: Uuid, only: Option<Uuid>) -> Result<Vec<Member>> {
    let rows: Vec<(Uuid, String, DateTime<Utc>, Option<Uuid>)> = sqlx::query_as(
        "select user_id, role, added_at, added_by from memberships
         where project_id = $1 and ($2::uuid is null or user_id = $2)",
    )
    .bind(project)
    .bind(only)
    .fetch_all(db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().flat_map(|r| [Some(r.0), r.3]).flatten().collect();
    let people = users::briefs(db, &ids).await?;
    let mut items = rows
        .into_iter()
        .filter_map(|(user, role, added_at, added_by)| {
            let user = people.get(&user)?.clone();
            Some(access::role(&role).map(|role| Member {
                user,
                role,
                added_at,
                added_by: added_by.and_then(|id| people.get(&id).cloned()),
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    items.sort_by(|a, b| {
        a.role
            .cmp(&b.role)
            .then_with(|| a.user.display_name.cmp(&b.user.display_name))
    });
    Ok(items)
}

async fn member(db: &PgPool, project: Uuid, user: Uuid) -> Result<Member> {
    members(db, project, Some(user)).await?.pop().ok_or_else(ApiError::not_found)
}

pub async fn list(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<MemberList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::Read)?;
    let items = members(&state.pool, found.id, None).await?;
    Ok(Json(MemberList { items }))
}

/// Membership changes of one project take turns, so two cannot each remove what the other counted on.
async fn lock_project(db: &mut PgConnection, project: Uuid) -> Result<()> {
    sqlx::query("select 1 from projects where id = $1 for update")
        .bind(project)
        .execute(db)
        .await?;
    Ok(())
}

async fn role_of(db: &mut PgConnection, project: Uuid, user: Uuid) -> Result<Option<Role>> {
    let role: Option<String> = sqlx::query_scalar("select role from memberships where project_id = $1 and user_id = $2")
        .bind(project)
        .bind(user)
        .fetch_optional(db)
        .await?;
    role.as_deref().map(access::role).transpose()
}

async fn only_owner(db: &mut PgConnection, project: Uuid, role: Role) -> Result<bool> {
    if role != Role::Owner {
        return Ok(false);
    }
    let owners: i64 = sqlx::query_scalar("select count(*) from memberships where project_id = $1 and role = 'owner'")
        .bind(project)
        .fetch_one(db)
        .await?;
    Ok(owners == 1)
}

/// By handle, or by email: an email that is not exactly one active account becomes an invite.
pub async fn add(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path(key): Path<String>,
    StrictJson(request): StrictJson<MemberAdd>,
) -> Result<Response> {
    actor.require_not_token()?;
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, action_for(request.role))?;
    let given = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let target: Uuid = if let Some(handle) = given(&request.handle) {
        sqlx::query_scalar("select id from users where handle = $1::citext")
            .bind(handle.strip_prefix('@').unwrap_or(&handle))
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| ApiError::rule("member.unknown_handle").detail(format!("No account has the handle {handle}")))?
    } else if let Some(email) = given(&request.email) {
        let matches: Vec<Uuid> = sqlx::query_scalar("select id from users where email = $1::citext and disabled_at is null")
            .bind(&email)
            .fetch_all(&state.pool)
            .await?;
        match matches[..] {
            [one] => one,
            _ => {
                let invite = invite(&state, &actor, ip, &found, &email.to_lowercase(), request.role).await?;
                let body = MemberAdded {
                    member: None,
                    invite: Some(invite),
                };
                return Ok((StatusCode::CREATED, Json(body)).into_response());
            }
        }
    } else {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
            .detail("Give a handle or an email")
            .field("handle", "validation.required"));
    };

    let mut tx = state.pool.begin().await?;
    lock_project(&mut tx, found.id).await?;
    let (handle, name, disabled): (String, String, bool) =
        sqlx::query_as("select handle::text, display_name, disabled_at is not null from users where id = $1")
            .bind(target)
            .fetch_one(&mut *tx)
            .await?;
    if disabled {
        return Err(ApiError::rule("member.disabled").detail("That account is disabled"));
    }
    let added = sqlx::query(
        "insert into memberships (project_id, user_id, role, added_by, added_at) values ($1, $2, $3, $4, $5)
         on conflict (project_id, user_id) do nothing",
    )
    .bind(found.id)
    .bind(target)
    .bind(request.role.to_string())
    .bind(actor.user_id)
    .bind(state.clock.now())
    .execute(&mut *tx)
    .await?;
    if added.rows_affected() == 0 {
        return Err(
            ApiError::conflict("member.exists").detail(format!("{name} is already in this project; change their role instead"))
        );
    }
    audit::Entry::new(Some(&actor), "member.added")
        .project(found.id)
        .target("user", target)
        .data(json!({"handle": handle, "role": request.role}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    events::publish(&mut tx, Some(found.id), "member", "member.added", json!({"userId": target})).await?;
    tx.commit().await?;
    let body = MemberAdded {
        member: Some(member(&state.pool, found.id, target).await?),
        invite: None,
    };
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

/// `local@domain.tld`, with no spaces.
fn looks_like_email(email: &str) -> bool {
    if email.chars().any(char::is_whitespace) {
        return false;
    }
    email.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.contains('@')
            && domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
    })
}

async fn invite(state: &AppState, actor: &Actor, ip: IpAddr, found: &ProjectRef, email: &str, role: Role) -> Result<Invite> {
    if role == Role::Owner {
        return Err(ApiError::rule("invite.owner").detail("Invite as Admin, Member or Guest; make them Owner once they join"));
    }
    if !looks_like_email(email) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "validation.invalid")
            .detail("Not an email address")
            .field("email", "validation.email"));
    }
    let exists = || ApiError::conflict("invite.exists").detail(format!("There is already an open invite for {email}"));
    let now = state.clock.now();
    let expires_at = now + INVITE_VALID;
    let mut tx = state.pool.begin().await?;
    // an expired invite gives way to a new one
    sqlx::query("delete from invites where project_id = $1 and email = $2::citext and accepted_at is null and expires_at <= $3")
        .bind(found.id)
        .bind(email)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into invites (project_id, email, role, invited_by, created_at, expires_at)
         values ($1, $2::citext, $3, $4, $5, $6)
         on conflict (project_id, email) where accepted_at is null do nothing returning id",
    )
    .bind(found.id)
    .bind(email)
    .bind(role.to_string())
    .bind(actor.user_id)
    .bind(now)
    .bind(expires_at)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(exists)?;
    audit::Entry::new(Some(actor), "invite.created")
        .project(found.id)
        .target("invite", id)
        .data(json!({"email": email, "role": role}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    let people = users::briefs(&mut *tx, &actor.user_id.into_iter().collect::<Vec<_>>()).await?;
    tx.commit().await?;
    Ok(Invite {
        id,
        email: email.to_string(),
        role,
        invited_by: actor.user_id.and_then(|id| people.get(&id).cloned()),
        created_at: now,
        expires_at,
        status: InviteStatus::Open,
    })
}

pub async fn change_role(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, user)): Path<(String, Uuid)>,
    StrictJson(change): StrictJson<MemberRoleChange>,
) -> Result<Json<Member>> {
    actor.require_not_token()?;
    let found = access::resolve(&state.pool, &actor, &key).await?;
    let mut tx = state.pool.begin().await?;
    lock_project(&mut tx, found.id).await?;
    let old = role_of(&mut tx, found.id, user).await?.ok_or_else(ApiError::not_found)?;
    if old != change.role {
        if only_owner(&mut tx, found.id, old).await? {
            return Err(last_owner());
        }
        found.require(&actor, action_for(old))?;
        found.require(&actor, action_for(change.role))?;
        sqlx::query("update memberships set role = $3 where project_id = $1 and user_id = $2")
            .bind(found.id)
            .bind(user)
            .bind(change.role.to_string())
            .execute(&mut *tx)
            .await?;
        audit::Entry::new(Some(&actor), "member.role_changed")
            .project(found.id)
            .target("user", user)
            .data(json!({"from": old, "to": change.role}))
            .ip(ip)
            .record(&mut *tx)
            .await?;
        events::publish(
            &mut tx,
            Some(found.id),
            "member",
            "member.role_changed",
            json!({"userId": user}),
        )
        .await?;
        tx.commit().await?;
    }
    Ok(Json(member(&state.pool, found.id, user).await?))
}

/// Removing someone, or leaving.
pub async fn remove(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, user)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    actor.require_not_token()?;
    let found = access::resolve(&state.pool, &actor, &key).await?;
    let mut tx = state.pool.begin().await?;
    lock_project(&mut tx, found.id).await?;
    let old = role_of(&mut tx, found.id, user).await?.ok_or_else(ApiError::not_found)?;
    if only_owner(&mut tx, found.id, old).await? {
        return Err(last_owner());
    }
    let leaving = actor.user_id == Some(user);
    if !leaving {
        found.require(&actor, action_for(old))?;
    } else if found.state == crate::api::ProjectState::Archived {
        return Err(access::archived());
    }
    for table in ["memberships", "user_project_prefs"] {
        sqlx::query(&format!("delete from {table} where project_id = $1 and user_id = $2"))
            .bind(found.id)
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    let action = if leaving { "member.left" } else { "member.removed" };
    audit::Entry::new(Some(&actor), action)
        .project(found.id)
        .target("user", user)
        .data(json!({"role": old}))
        .ip(ip)
        .record(&mut *tx)
        .await?;
    events::publish(&mut tx, Some(found.id), "member", action, json!({"userId": user})).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Id, email, role, who invited, when, and until when.
type InviteRow = (Uuid, String, String, Option<Uuid>, DateTime<Utc>, DateTime<Utc>);

pub async fn invites(State(state): State<AppState>, actor: Actor, Path(key): Path<String>) -> Result<Json<InviteList>> {
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageMembersAndGuests)?;
    let rows: Vec<InviteRow> = sqlx::query_as(
        "select id, email::text, role, invited_by, created_at, expires_at from invites
         where project_id = $1 and accepted_at is null order by created_at desc",
    )
    .bind(found.id)
    .fetch_all(&state.pool)
    .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.3).collect();
    let people = users::briefs(&state.pool, &ids).await?;
    let now = state.clock.now();
    let items = rows
        .into_iter()
        .map(|(id, email, role, by, created_at, expires_at)| {
            Ok(Invite {
                id,
                email,
                role: access::role(&role)?,
                invited_by: by.and_then(|id| people.get(&id).cloned()),
                created_at,
                expires_at,
                status: if expires_at > now {
                    InviteStatus::Open
                } else {
                    InviteStatus::Expired
                },
            })
        })
        .collect::<Result<_>>()?;
    Ok(Json(InviteList { items }))
}

pub async fn cancel_invite(
    State(state): State<AppState>,
    actor: Actor,
    ClientIp(ip): ClientIp,
    Path((key, invite)): Path<(String, Uuid)>,
) -> Result<StatusCode> {
    actor.require_not_token()?;
    let found = access::resolve(&state.pool, &actor, &key).await?;
    found.require(&actor, Action::ManageMembersAndGuests)?;
    let mut tx = state.pool.begin().await?;
    let gone = sqlx::query("delete from invites where id = $1 and project_id = $2 and accepted_at is null")
        .bind(invite)
        .bind(found.id)
        .execute(&mut *tx)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    audit::Entry::new(Some(&actor), "invite.cancelled")
        .project(found.id)
        .target("invite", invite)
        .ip(ip)
        .record(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whoever signs in joins the projects that hold an open invite for their email.
pub async fn accept_invites(state: &AppState, user: &Actor, email: &str) -> Result<()> {
    let now = state.clock.now();
    let mut tx = state.pool.begin().await?;
    let open: Vec<(Uuid, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "select id, project_id, role, invited_by from invites
         where email = $1::citext and accepted_at is null and expires_at > $2 for update",
    )
    .bind(email)
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    for (id, project, role, invited_by) in open {
        let added = sqlx::query(
            "insert into memberships (project_id, user_id, role, added_by, added_at) values ($1, $2, $3, $4, $5)
             on conflict (project_id, user_id) do nothing",
        )
        .bind(project)
        .bind(user.user_id)
        .bind(&role)
        .bind(invited_by)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("update invites set accepted_at = $2, accepted_user_id = $3 where id = $1")
            .bind(id)
            .bind(now)
            .bind(user.user_id)
            .execute(&mut *tx)
            .await?;
        if added.rows_affected() > 0 {
            audit::Entry::new(Some(user), "invite.accepted")
                .project(project)
                .target("invite", id)
                .data(json!({"role": role}))
                .record(&mut *tx)
                .await?;
            let payload = json!({"userId": user.user_id});
            events::publish(&mut tx, Some(project), "member", "member.added", payload).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_looks_like_an_email() {
        for good in ["a@b.co", "a.b+c@d.e.f"] {
            assert!(looks_like_email(good), "{good}");
        }
        for bad in ["", "a", "a@b", "@b.co", "a@.co", "a@b.", "a@@b.co", "a b@c.de"] {
            assert!(!looks_like_email(bad), "{bad}");
        }
    }
}
