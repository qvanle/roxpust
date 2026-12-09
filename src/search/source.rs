//! What docs and stories give search: each item as it should be indexed now, every live item for a rebuild, and which
//! hits are still live. Docs give their type, status, author and archive state; stories their ID and status.
use crate::blocks::{self, Owner};
use crate::platform::error::Result;
use crate::task::context;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// One indexed item, as Meilisearch stores it.
pub fn entry(e: &Entry) -> Value {
    json!({
        "id": e.id,
        "kind": e.kind,
        "projectId": e.project,
        "type": e.kind_type,
        "title": e.title,
        "body": e.body,
        "status": e.status,
        "author": e.author,
        "archived": e.archived,
        "slug": e.slug,
        "ref": e.reference,
        "number": e.number,
        "extra": e.extra,
        "updatedAt": e.updated_at,
    })
}

pub struct Entry {
    pub id: Uuid,
    pub project: Uuid,
    pub kind: &'static str,
    /// The doc type, or `story`.
    pub kind_type: String,
    pub title: String,
    pub body: String,
    pub status: Option<String>,
    pub author: Option<Uuid>,
    pub archived: bool,
    pub slug: Option<String>,
    pub reference: Option<String>,
    pub number: Option<i32>,
    /// Other words to match, such as a story's Vikunja ID (FR-3.8.7).
    pub extra: Option<String>,
    pub updated_at: DateTime<Utc>,
}

type DocRow = (
    Uuid,
    Uuid,
    String,
    String,
    Option<String>,
    Option<Uuid>,
    bool,
    DateTime<Utc>,
    Option<String>,
    String,
);

pub async fn doc(db: &mut PgConnection, id: Uuid) -> Result<Option<Entry>> {
    let row: Option<DocRow> = sqlx::query_as(
        "select d.id, d.project_id, d.type, d.title, d.status, d.created_by, d.state = 'archived', d.updated_at, s.slug::text,
             k.key::text
         from docs d
         join project_keys k on k.project_id = d.project_id and k.is_current
         left join doc_slugs s on s.doc_id = d.id and s.project_id = d.project_id and s.is_current
         where d.id = $1 and d.deleted_at is null",
    )
    .bind(id)
    .fetch_optional(&mut *db)
    .await?;
    let Some((id, project, kind, title, status, author, archived, updated_at, slug, key)) = row else {
        return Ok(None);
    };
    let body = blocks::markdown_of(db, &Owner::doc(project, key, id)).await?;
    Ok(Some(Entry {
        id,
        project,
        kind: "doc",
        kind_type: kind,
        title,
        body,
        status,
        author,
        archived,
        slug,
        reference: None,
        number: None,
        extra: None,
        updated_at,
    }))
}

type StoryRow = (
    Uuid,
    Uuid,
    i32,
    Option<String>,
    String,
    Option<Uuid>,
    DateTime<Utc>,
    String,
    Option<String>,
);

pub async fn story(db: &mut PgConnection, id: Uuid) -> Result<Option<Entry>> {
    let row: Option<StoryRow> = sqlx::query_as(
        "select s.id, s.project_id, s.number, s.title, s.status, s.reporter_id, s.updated_at, k.key::text, s.vikunja_id
         from stories s join project_keys k on k.project_id = s.project_id and k.is_current
         where s.id = $1 and s.deleted_at is null and s.erased_at is null",
    )
    .bind(id)
    .fetch_optional(&mut *db)
    .await?;
    let Some((id, project, number, title, status, author, updated_at, key, vikunja)) = row else {
        return Ok(None);
    };
    let body = blocks::markdown_of(db, &Owner::story(project, key.clone(), id)).await?;
    Ok(Some(Entry {
        id,
        project,
        kind: "story",
        kind_type: "story".into(),
        title: title.unwrap_or_default(),
        body,
        status: Some(status),
        author,
        archived: false,
        slug: None,
        reference: Some(context::reference(&key, number)),
        number: Some(number),
        extra: vikunja,
        updated_at,
    }))
}

/// A doc event names a doc and a story event a story; a body edit may be either.
pub async fn load(db: &mut PgConnection, id: Uuid, topic: &str) -> Result<Option<Entry>> {
    if topic != "story"
        && let Some(e) = doc(db, id).await?
    {
        return Ok(Some(e));
    }
    if topic != "doc" {
        return story(db, id).await;
    }
    Ok(None)
}

/// A project's live stories.
pub async fn stories_of(db: &mut PgConnection, project: Uuid) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "select id from stories where project_id = $1 and deleted_at is null and erased_at is null order by id",
    )
    .bind(project)
    .fetch_all(db)
    .await?)
}

/// Every live doc and story id, for a rebuild: (id, kind).
pub async fn all(db: &mut PgConnection) -> Result<Vec<(Uuid, &'static str)>> {
    let docs: Vec<Uuid> = sqlx::query_scalar("select id from docs where deleted_at is null order by id")
        .fetch_all(&mut *db)
        .await?;
    let stories: Vec<Uuid> =
        sqlx::query_scalar("select id from stories where deleted_at is null and erased_at is null order by id")
            .fetch_all(&mut *db)
            .await?;
    Ok(docs
        .into_iter()
        .map(|id| (id, "doc"))
        .chain(stories.into_iter().map(|id| (id, "story")))
        .collect())
}

/// Which of these hits are still live in the project, and whether each is archived: the re-check before a hit is
/// shown, so one archived or deleted since it was indexed never shows by mistake.
pub async fn live(db: &mut PgConnection, project: Uuid, ids: &[Uuid]) -> Result<HashMap<Uuid, bool>> {
    let docs: Vec<(Uuid, bool)> =
        sqlx::query_as("select id, state = 'archived' from docs where project_id = $1 and id = any($2) and deleted_at is null")
            .bind(project)
            .bind(ids)
            .fetch_all(&mut *db)
            .await?;
    let stories: Vec<Uuid> = sqlx::query_scalar(
        "select id from stories where project_id = $1 and id = any($2) and deleted_at is null and erased_at is null",
    )
    .bind(project)
    .bind(ids)
    .fetch_all(&mut *db)
    .await?;
    Ok(docs.into_iter().chain(stories.into_iter().map(|id| (id, false))).collect())
}
