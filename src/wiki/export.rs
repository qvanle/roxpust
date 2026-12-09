//! Export (card #225, FR-2.7.8, FR-2.7.9), ported from the prototype's DocExport. Markdown is the body as the API
//! serves it, with each file the doc uses copied beside it and linked by a relative path; a doc with files, or with
//! children asked for, becomes a .zip with a folder per doc. A PDF is drawn by Typst with DejaVu built in, so
//! Vietnamese reads correctly. Nothing outside the doc is fetched: images come from its own files, others are dropped.
use super::doc;
use crate::blocks::{self, Owner};
use crate::files::attachments::{self, Stored};
use crate::pdf;
use crate::platform::access::Actor;
use crate::platform::error::{ApiError, Result};
use crate::platform::state::AppState;
use crate::project::access::Action;
use crate::task::reading;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use regex::{Captures, Regex};
use serde::Deserialize;
use sqlx::PgConnection;
use std::collections::HashMap;
use std::io::Write;
use std::sync::LazyLock;
use tokio::sync::Semaphore;
use uuid::Uuid;

/// The most docs one export takes (P0 #177: memory grows about 0.5 MiB a page).
pub const MAX_DOCS: usize = 200;
/// PDF exports at once in this instance; a compile cannot be cancelled once started.
static PDFS: Semaphore = Semaphore::const_new(2);
/// Tree depth followed for children.
const MAX_DEPTH: usize = 50;

static ATTACHMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"attachment:([0-9a-fA-F-]{36})").expect("a pattern"));
static ATTACHMENT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""attachmentId"\s*:\s*"([0-9a-fA-F-]{36})""#).expect("a pattern"));
static FILE_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(\s*):::file (\{.*\})[ \t]*\n[ \t]*:::[ \t]*$").expect("a pattern"));
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""name"\s*:\s*"((?:[^"\\]|\\.)*)""#).expect("a pattern"));
static MENTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@\[([^\]]*)\]\((?:user|story|doc):[^)]*\)").expect("a pattern"));
static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*:::[a-z_]*.*$\n?").expect("a pattern"));

#[derive(Deserialize)]
pub struct Params {
    format: String,
    children: Option<bool>,
}

struct Part {
    title: String,
    /// Path from the export's root, `notes/meeting-1`.
    folder: String,
    markdown: String,
    files: Vec<Stored>,
}

/// The file's name in the export: unique by its id's start, with characters file systems refuse replaced.
fn file_name(f: &Stored) -> String {
    let clean: String = f
        .name
        .chars()
        .map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    format!("{}-{clean}", &f.id.to_string()[..8])
}

/// The doc's slug, or its title made into one.
async fn folder_name(db: &mut PgConnection, id: Uuid, title: &str) -> Result<String> {
    let slug: Option<String> = sqlx::query_scalar("select slug::text from doc_slugs where doc_id = $1 and is_current")
        .bind(id)
        .fetch_optional(&mut *db)
        .await?;
    if let Some(s) = slug {
        return Ok(s);
    }
    let t: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let t = t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    Ok(if t.is_empty() { id.to_string() } else { t })
}

/// The doc and, when asked, its live children in tree order, each in a folder inside its parent's.
async fn collect(db: &mut PgConnection, project: (Uuid, &str), root: (Uuid, String), children: bool) -> Result<Vec<Part>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.0, root.1, String::new(), 0usize)];
    while let Some((id, title, parent, depth)) = stack.pop() {
        if out.len() >= MAX_DOCS {
            return Err(
                ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "export.too_large").detail(format!(
                    "An export takes at most {MAX_DOCS} docs; export a smaller part of the tree"
                )),
            );
        }
        let name = folder_name(db, id, &title).await?;
        let folder = if parent.is_empty() { name } else { format!("{parent}/{name}") };
        let markdown = blocks::markdown_of(db, &Owner::doc(project.0, project.1, id)).await?;
        let mut ids: Vec<Uuid> = Vec::new();
        for c in ATTACHMENT
            .captures_iter(&markdown)
            .chain(ATTACHMENT_ID.captures_iter(&markdown))
        {
            if let Ok(u) = Uuid::parse_str(&c[1])
                && !ids.contains(&u)
            {
                ids.push(u);
            }
        }
        let mut files = attachments::stored(db, project.0, &ids).await?;
        files.sort_by_key(|f| ids.iter().position(|i| *i == f.id));
        if children && depth < MAX_DEPTH {
            let kids: Vec<(Uuid, String)> = sqlx::query_as(
                "select id, title from docs where project_id = $1 and parent_id = $2 and deleted_at is null and state = 'active'
                 order by sort_key collate \"C\", id",
            )
            .bind(project.0)
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
            // last pushed is taken first: reversed, they come out in tree order
            for (kid, kid_title) in kids.into_iter().rev() {
                stack.push((kid, kid_title, folder.clone(), depth + 1));
            }
        }
        out.push(Part {
            title,
            folder,
            markdown,
            files,
        });
    }
    Ok(out)
}

/// The Markdown with files linked by relative path and the app's own syntax made plain.
fn portable(part: &Part) -> String {
    let by_id: HashMap<String, &Stored> = part.files.iter().map(|f| (f.id.to_string(), f)).collect();
    let md = FILE_BLOCK.replace_all(&part.markdown, |c: &Captures| {
        let label = NAME
            .captures(&c[2])
            .map_or("file".to_string(), |n| n[1].replace("\\\"", "\""));
        let file = ATTACHMENT_ID
            .captures(&c[2])
            .and_then(|i| by_id.get(&i[1].to_lowercase()).copied());
        match file {
            Some(f) => format!("{}[{label}](files/{})", &c[1], file_name(f)),
            None => format!("{}{label}", &c[1]),
        }
    });
    let md = ATTACHMENT.replace_all(&md, |c: &Captures| match by_id.get(&c[1].to_lowercase()) {
        Some(f) => format!("files/{}", file_name(f)),
        None => String::new(),
    });
    let md = MENTION.replace_all(&md, "@$1");
    DIRECTIVE.replace_all(&md, "").into_owned()
}

fn attachment(name: &str, content_type: &str, bytes: Vec<u8>) -> Response {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let disposition = format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        crate::files::sign::encode(name, false)
    );
    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        bytes,
    )
        .into_response()
}

async fn bytes_of(state: &AppState, f: &Stored) -> Result<Option<Vec<u8>>> {
    let store = state
        .storage
        .clone()
        .ok_or_else(|| crate::files::storage::unavailable("ROX_STORAGE_ENDPOINT is not set"))?;
    store.get(&f.storage_key).await
}

pub async fn export(
    State(state): State<AppState>,
    actor: Actor,
    Path((key, name)): Path<(String, String)>,
    Query(p): Query<Params>,
) -> Result<Response> {
    if !matches!(p.format.as_str(), "md" | "pdf") {
        return Err(ApiError::invalid_field("format", "enum"));
    }
    let (project, mut db) = reading(&state, &actor, &key, Action::Read).await?;
    let root = doc::find(&mut db, project.id, &name)
        .await?
        .filter(|d| !d.deleted())
        .ok_or_else(ApiError::not_found)?;
    let parts = collect(
        &mut db,
        (project.id, &project.key),
        (root.id, root.title.clone()),
        p.children.unwrap_or(false),
    )
    .await?;
    drop(db);
    let base = parts[0].folder.clone();
    if p.format == "pdf" {
        let Ok(_turn) = PDFS.try_acquire() else {
            let mut busy = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "export.busy")
                .detail("Other exports are running; try again in a moment");
            busy.retry_after = Some(5);
            return Err(busy);
        };
        let mut docs = Vec::new();
        for part in &parts {
            let mut images = HashMap::new();
            for f in part.files.iter().filter(|f| f.mime.starts_with("image/")) {
                if let Some(bytes) = bytes_of(&state, f).await? {
                    images.insert(f.id.to_string(), (bytes, f.mime.clone()));
                }
            }
            docs.push(pdf::Part {
                title: part.title.clone(),
                markdown: part.markdown.clone(),
                images,
            });
        }
        let made = tokio::task::spawn_blocking(move || pdf::render(&docs))
            .await
            .map_err(ApiError::server)?
            .map_err(|why| {
                tracing::warn!("pdf export of {}: {why}", root.id);
                ApiError::rule("export.failed").detail("The PDF could not be made from this doc")
            })?;
        return Ok(attachment(&format!("{base}.pdf"), "application/pdf", made));
    }
    if parts.len() == 1 && parts[0].files.is_empty() {
        let md = portable(&parts[0]).into_bytes();
        return Ok(attachment(&format!("{base}.md"), "text/markdown; charset=utf-8", md));
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let failed = |e: &dyn std::fmt::Display| ApiError::server(format!("zip: {e}"));
    for part in &parts {
        let leaf = part.folder.rsplit('/').next().unwrap_or(&part.folder);
        zip.start_file(format!("{}/{leaf}.md", part.folder), options)
            .map_err(|e| failed(&e))?;
        zip.write_all(portable(part).as_bytes()).map_err(|e| failed(&e))?;
        for f in &part.files {
            let Some(bytes) = bytes_of(&state, f).await? else {
                continue;
            };
            zip.start_file(format!("{}/files/{}", part.folder, file_name(f)), options)
                .map_err(|e| failed(&e))?;
            zip.write_all(&bytes).map_err(|e| failed(&e))?;
        }
    }
    let bytes = zip.finish().map_err(|e| failed(&e))?.into_inner();
    Ok(attachment(&format!("{base}.zip"), "application/zip", bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(id: &str, name: &str) -> Stored {
        Stored {
            id: Uuid::parse_str(id).unwrap(),
            name: name.into(),
            mime: "image/png".into(),
            storage_key: String::new(),
        }
    }

    #[test]
    fn files_are_linked_beside_the_doc_and_app_syntax_is_made_plain() {
        let img = "11111111-1111-4111-8111-111111111111";
        let pdf = "22222222-2222-4222-8222-222222222222";
        let gone = "33333333-3333-4333-8333-333333333333";
        let part = Part {
            title: "Notes".into(),
            folder: "notes".into(),
            markdown: format!(
                "![diagram](attachment:{img})\n\n:::file {{\"attachmentId\":\"{pdf}\",\"name\":\"plan \\\"v2\\\".pdf\",\"size\":3}}\n:::\n\n![old](attachment:{gone})\n\n@[Mai](user:1) said\n:::callout 💡\nhi\n:::\n"
            ),
            files: vec![stored(img, "sơ đồ.png"), stored(pdf, "a/b:c.pdf")],
        };
        assert_eq!(
            portable(&part),
            "![diagram](files/11111111-sơ đồ.png)\n\n[plan \"v2\".pdf](files/22222222-a_b_c.pdf)\n\n![old]()\n\n@Mai said\nhi\n"
        );
    }
}
