//! Which project a key names for this caller, and what the caller may do there.
use crate::api::{ProjectState, Role};
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use axum::http::StatusCode;
use sqlx::PgExecutor;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Read,
    Comment,
    EditContent,
    ManageMembersAndGuests,
    ManageAdmins,
    ManageOwners,
    RenameProject,
    ArchiveProject,
    DeleteProject,
    SetGateOwners,
    ManageContent,
}

fn role_allows(role: Role, action: Action) -> bool {
    use Action::*;
    match role {
        Role::Owner => true,
        Role::Admin => !matches!(action, ManageOwners | DeleteProject),
        Role::Member => matches!(action, Read | Comment | EditContent),
        Role::Guest => matches!(action, Read | Comment),
    }
}

/// A project as one caller sees it.
#[derive(Clone, Debug)]
pub struct ProjectRef {
    pub id: Uuid,
    /// The current key, whichever one was asked for.
    pub key: String,
    pub name: String,
    pub state: ProjectState,
    /// `None` for a site admin who is not a member.
    pub role: Option<Role>,
    pub via_old_key: bool,
}

impl ProjectRef {
    /// What the role says, before the state of the project.
    fn permits(&self, actor: &Actor, action: Action) -> bool {
        match self.role {
            Some(role) => role_allows(role, action),
            None => actor.site_admin && matches!(action, Action::Read | Action::ArchiveProject | Action::DeleteProject),
        }
    }

    pub fn require(&self, actor: &Actor, action: Action) -> Result<()> {
        let write = action != Action::Read;
        if write && actor.token.as_ref().is_some_and(|t| t.read_only) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "token.scope").detail("This token is read-only"));
        }
        if !self.permits(actor, action) {
            return Err(ApiError::forbidden());
        }
        if write && self.state == ProjectState::DeletionPending && action != Action::DeleteProject {
            return Err(ApiError::forbidden());
        }
        if write && self.state == ProjectState::Archived && !matches!(action, Action::ArchiveProject | Action::DeleteProject) {
            return Err(archived());
        }
        Ok(())
    }
}

pub fn archived() -> ApiError {
    ApiError::conflict("project.archived").detail("The project is archived; restore it to make changes")
}

pub fn role(text: &str) -> Result<Role> {
    text.parse().map_err(|_| ApiError::server(format!("unknown role {text}")))
}

pub fn state(text: &str) -> Result<ProjectState> {
    text.parse()
        .map_err(|_| ApiError::server(format!("unknown project state {text}")))
}

/// The same 404 for a key that names nothing, a project outside a token's list, an outsider, and a project waiting
/// to be erased seen by anyone but its owners: nobody learns which it was.
pub async fn resolve(db: impl PgExecutor<'_>, actor: &Actor, key: &str) -> Result<ProjectRef> {
    let found: Option<(Uuid, String, String, String, bool, Option<String>)> = sqlx::query_as(
        "select p.id, p.name, p.state, c.key::text, k.is_current, m.role
         from project_keys k
         join projects p on p.id = k.project_id
         join project_keys c on c.project_id = p.id and c.is_current
         left join memberships m on m.project_id = p.id and m.user_id = $2
         where k.key = $1::citext",
    )
    .bind(key)
    .bind(actor.user_id)
    .fetch_optional(db)
    .await?;
    let (id, name, project_state, current, is_current, member_role) = found.ok_or_else(ApiError::not_found)?;
    let found = ProjectRef {
        id,
        key: current,
        name,
        state: state(&project_state)?,
        role: member_role.as_deref().map(role).transpose()?,
        via_old_key: !is_current,
    };
    let hidden = !actor.token_reaches(id)
        || (found.role.is_none() && !actor.site_admin)
        || (found.state == ProjectState::DeletionPending && found.role != Some(Role::Owner) && !actor.site_admin);
    if hidden {
        return Err(ApiError::not_found());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    const ALL: [Action; 11] = [
        Read,
        Comment,
        EditContent,
        ManageMembersAndGuests,
        ManageAdmins,
        ManageOwners,
        RenameProject,
        ArchiveProject,
        DeleteProject,
        SetGateOwners,
        ManageContent,
    ];

    fn actor(site_admin: bool) -> Actor {
        Actor {
            user_id: Some(Uuid::nil()),
            handle: "x".into(),
            site_admin,
            bootstrap: false,
            token: None,
        }
    }

    fn project(role: Option<Role>, state: ProjectState) -> ProjectRef {
        ProjectRef {
            id: Uuid::nil(),
            key: "alpha".into(),
            name: "Alpha".into(),
            state,
            role,
            via_old_key: false,
        }
    }

    fn allowed(role: Option<Role>, site_admin: bool) -> Vec<Action> {
        let project = project(role, ProjectState::Active);
        ALL.into_iter()
            .filter(|a| project.require(&actor(site_admin), *a).is_ok())
            .collect()
    }

    #[test]
    fn the_role_matrix() {
        assert_eq!(allowed(Some(Role::Owner), false), ALL);
        let admin: Vec<_> = ALL
            .into_iter()
            .filter(|a| !matches!(a, ManageOwners | DeleteProject))
            .collect();
        assert_eq!(allowed(Some(Role::Admin), false), admin);
        assert_eq!(allowed(Some(Role::Member), false), [Read, Comment, EditContent]);
        assert_eq!(allowed(Some(Role::Guest), false), [Read, Comment]);
        assert_eq!(allowed(None, true), [Read, ArchiveProject, DeleteProject]);
        assert_eq!(allowed(None, false), []);
        // a site admin who is a member has the rights of that role, no more
        assert_eq!(allowed(Some(Role::Guest), true), [Read, Comment]);
    }

    #[test]
    fn refusals_name_the_first_reason() {
        let code = |p: &ProjectRef, a: &Actor, action| p.require(a, action).err().map(|e| e.code);
        let archived = project(Some(Role::Admin), ProjectState::Archived);
        assert_eq!(code(&archived, &actor(false), EditContent), Some("project.archived"));
        assert_eq!(code(&archived, &actor(false), ArchiveProject), None);
        assert_eq!(code(&archived, &actor(false), ManageOwners), Some("role.forbidden"));
        let pending = project(Some(Role::Owner), ProjectState::DeletionPending);
        assert_eq!(code(&pending, &actor(false), ArchiveProject), Some("role.forbidden"));
        assert_eq!(code(&pending, &actor(false), DeleteProject), None);
        let mut reader = actor(false);
        reader.token = Some(crate::platform::access::TokenScope {
            id: Uuid::nil(),
            name: "t".into(),
            read_only: true,
            projects: None,
        });
        assert_eq!(code(&archived, &reader, EditContent), Some("token.scope"));
        assert_eq!(code(&archived, &reader, Read), None);
    }
}
