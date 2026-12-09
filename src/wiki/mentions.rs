//! Who and what a doc or a comment mentions, rebuilt each time it is saved. A member newly mentioned gets an in-app
//! notice that links to the place; no email is sent.
use crate::blocks;
use crate::notify;
use crate::platform::error::Result;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashSet;
use std::sync::LazyLock;
use uuid::Uuid;

/// `@[label](user:id)`, as the editor writes a mention.
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@\[[^\]]*\]\((user|doc|story):([0-9a-fA-F-]{36})\)").expect("a pattern"));
/// `@handle`, as people type it, in any case.
static HANDLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)@([a-z0-9._-]{2,32})").expect("a pattern"));

type Target = (String, Uuid);

/// What a mention points at, if it is something that can be pointed at.
fn target(kind: &str, id: &str) -> Option<Target> {
    let id = Uuid::parse_str(id).ok()?;
    matches!(kind, "user" | "doc" | "story").then(|| (kind.to_string(), id))
}

/// The `@handle`s typed in a text: not part of an address or of the link form, and without a full stop that ends the
/// sentence ("thanks, @mina."). Handles are matched without regard to case.
fn handles(body: &str) -> Vec<String> {
    HANDLE
        .captures_iter(body)
        .filter(|c| {
            let before = body[..c.get(0).map_or(0, |m| m.start())].chars().next_back();
            !before.is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, '_' | '@' | '['))
        })
        .map(|c| c[1].trim_end_matches('.').to_lowercase())
        .filter(|h| h.len() >= 2)
        .collect()
}

/// A story description's mentions; its last editor is who mentioned (FR-3.6.6).
pub async fn rebuild_story(db: &mut PgConnection, owner: &blocks::Owner, now: DateTime<Utc>) -> Result<()> {
    let found: Option<(i32, Option<Uuid>)> =
        sqlx::query_as("select number, updated_by from stories where project_id = $1 and id = $2 for no key update")
            .bind(owner.project)
            .bind(owner.id)
            .fetch_optional(&mut *db)
            .await?;
    let Some((number, by)) = found else {
        return Ok(());
    };
    let targets: HashSet<Target> = blocks::mentions(db, owner)
        .await?
        .iter()
        .filter_map(|(kind, id)| target(kind, id))
        .collect();
    let added = replace(db, owner.project, "story", owner.id, targets).await?;
    let reference = format!("{}-{number}", owner.key.to_uppercase());
    let data = json!({"story": owner.id, "path": format!("/task/{reference}")});
    tell(db, owner.project, &added, by, &format!("in {reference}"), data, now).await?;
    Ok(())
}

/// A doc's mentions, from its body; its last editor is who mentioned.
pub async fn rebuild_doc(db: &mut PgConnection, owner: &blocks::Owner, now: DateTime<Utc>) -> Result<()> {
    // the row lock keeps two rebuilds from telling the same person twice
    let found: Option<(String, Option<Uuid>)> =
        sqlx::query_as("select title, updated_by from docs where project_id = $1 and id = $2 for no key update")
            .bind(owner.project)
            .bind(owner.id)
            .fetch_optional(&mut *db)
            .await?;
    let Some((title, by)) = found else {
        return Ok(());
    };
    let targets: HashSet<Target> = blocks::mentions(db, owner)
        .await?
        .iter()
        .filter_map(|(kind, id)| target(kind, id))
        .collect();
    let added = replace(db, owner.project, "doc", owner.id, targets).await?;
    let data = json!({"doc": owner.id, "path": format!("/wiki/{}", owner.id)});
    tell(db, owner.project, &added, by, &format!("in {title}"), data, now).await?;
    Ok(())
}

/// What the notice about a comment says, and from whom.
pub struct Notice<'a> {
    pub by: Option<Uuid>,
    pub place: &'a str,
    pub data: Value,
}

/// A comment's mentions, from its Markdown. Returns who was told.
pub async fn rebuild_comment(
    db: &mut PgConnection,
    project: Uuid,
    comment: Uuid,
    body: &str,
    notice: Notice<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>> {
    let mut targets: HashSet<Target> = LINK.captures_iter(body).filter_map(|c| target(&c[1], &c[2])).collect();
    let handles = handles(body);
    if !handles.is_empty() {
        let users: Vec<Uuid> = sqlx::query_scalar("select id from users where handle = any($1::text[]::citext[])")
            .bind(&handles)
            .fetch_all(&mut *db)
            .await?;
        targets.extend(users.into_iter().map(|id| ("user".to_string(), id)));
    }
    let added = replace(db, project, "comment", comment, targets).await?;
    tell(db, project, &added, notice.by, notice.place, notice.data, now).await
}

/// Replaces a source's rows and gives back the targets that are new.
async fn replace(db: &mut PgConnection, project: Uuid, source: &str, id: Uuid, targets: HashSet<Target>) -> Result<Vec<Target>> {
    let before: Vec<Target> =
        sqlx::query_as("delete from mentions where source_type = $1 and source_id = $2 returning target_type, target_id")
            .bind(source)
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
    let (kinds, ids): (Vec<&str>, Vec<Uuid>) = targets.iter().map(|(kind, id)| (kind.as_str(), *id)).unzip();
    sqlx::query(
        "insert into mentions (project_id, source_type, source_id, target_type, target_id)
         select $1, $2, $3, kind, target from unnest($4::text[], $5::uuid[]) as t (kind, target)",
    )
    .bind(project)
    .bind(source)
    .bind(id)
    .bind(&kinds)
    .bind(&ids)
    .execute(db)
    .await?;
    Ok(targets.into_iter().filter(|t| !before.contains(t)).collect())
}

/// The notice for the members among the new targets, never for the one who wrote the mention.
async fn tell(
    db: &mut PgConnection,
    project: Uuid,
    added: &[Target],
    by: Option<Uuid>,
    place: &str,
    data: Value,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>> {
    let mentioned: Vec<Uuid> = added
        .iter()
        .filter(|(kind, id)| kind == "user" && Some(*id) != by)
        .map(|(_, id)| *id)
        .collect();
    if mentioned.is_empty() {
        return Ok(vec![]);
    }
    let members: Vec<Uuid> = sqlx::query_scalar("select user_id from memberships where project_id = $1 and user_id = any($2)")
        .bind(project)
        .bind(&mentioned)
        .fetch_all(&mut *db)
        .await?;
    let text = format!("{} mentioned you {place}", name(db, by).await?);
    notify::create(db, &members, Some(project), "mention", &text, data, now).await?;
    Ok(members)
}

/// What a notice calls the person.
pub async fn name(db: &mut PgConnection, user: Option<Uuid>) -> Result<String> {
    let name: Option<String> = sqlx::query_scalar("select display_name from users where id = $1")
        .bind(user)
        .fetch_optional(db)
        .await?;
    Ok(name.unwrap_or_else(|| "Someone".into()))
}

#[cfg(test)]
mod tests {
    use super::handles;

    #[test]
    fn a_handle_ends_before_a_full_stop_and_matches_in_any_case() {
        assert_eq!(handles("thanks, @mina."), ["mina"]);
        assert_eq!(handles("@Member1 please look"), ["member1"]);
        assert_eq!(handles("ask @first.last, then @a.b."), ["first.last", "a.b"]);
    }

    #[test]
    fn an_address_or_a_link_is_no_handle() {
        assert!(handles("write to mina@example.com").is_empty());
        assert!(handles("@[Mina](user:00000000-0000-0000-0000-000000000000)").is_empty());
        assert!(handles("@.").is_empty());
    }
}
