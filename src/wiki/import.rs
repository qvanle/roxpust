//! Markdown import (FR-2.9), the manual move from Outline. One .md file, pasted text, or a .zip: folders become parent
//! docs, a folder's same-named .md beside it becomes its body, other .md files become docs. Front matter `title` and
//! `type` are read (FR-2.9.8); otherwise a doc is Free and titled after its file. The guard is asked about every doc
//! before anything is written (FR-2.9.4, FR-2.9.5). Relative links to other imported files become doc links, and to
//! images and files become attachments; links that lead nowhere are listed (FR-2.9.3, FR-2.9.7).
use super::commands::{self, Change, MAX_MARKDOWN, New};
use super::{guard, mentions, slugs};
use crate::api::{DocType, ImportCreated, ImportDoc, ImportProblem};
use crate::blocks::Owner;
use crate::files::attachments;
use crate::files::storage::Storage;
use crate::platform::error::{ApiError, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;
use uuid::Uuid;

const MAX_ENTRIES: usize = 2000;
const MAX_UNZIPPED: u64 = 300 * 1024 * 1024;

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(!?)\[([^\]\n]*)\]\(([^)\s]+)(\s+"[^"]*")?\)"#).unwrap());
static FRONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)\A---\r?\n(.*?)\r?\n---\r?\n?").unwrap());
static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]*:").unwrap());

/// Where the docs go: under a parent doc, or at the root of an area. Kept with the import.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Target {
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// What the preview shows.
pub struct Report {
    pub docs: Vec<ImportDoc>,
    pub refusals: Vec<ImportProblem>,
    pub broken: Vec<ImportProblem>,
}

/// One doc to make: from a folder (with or without a body file) or from a .md file.
struct Node {
    /// The folder (with a trailing slash) or file it came from, for messages.
    path: String,
    /// The directory its links are relative to.
    dir: String,
    title: String,
    kind: DocType,
    body: String,
    parent: Option<usize>,
    depth: i64,
    attachments: Vec<String>,
}

pub struct Plan {
    nodes: Vec<Node>,
    entries: HashMap<String, Vec<u8>>,
    by_file: HashMap<String, usize>,
    by_folder: HashMap<String, usize>,
    refusals: Vec<ImportProblem>,
    broken: Vec<ImportProblem>,
}

impl Plan {
    fn report(&self) -> Report {
        Report {
            docs: self
                .nodes
                .iter()
                .map(|n| ImportDoc {
                    path: n.path.clone(),
                    title: n.title.clone(),
                    type_: n.kind.to_string(),
                    depth: n.depth,
                    files: n.attachments.len() as i64,
                })
                .collect(),
            refusals: self.refusals.clone(),
            broken: self.broken.clone(),
        }
    }
}

fn problem(file: impl Into<String>, message: impl Into<String>) -> ImportProblem {
    ImportProblem {
        file: file.into(),
        message: message.into(),
    }
}

fn refused(detail: impl Into<String>) -> ApiError {
    ApiError::rule("import.refused").detail(detail)
}

/// The target as the request names it: a parent doc, or the chain or free root (free by default).
pub async fn target(db: &mut PgConnection, project: Uuid, parent: Option<Uuid>, root: Option<&str>) -> Result<Target> {
    if root.is_some_and(|r| r != "chain" && r != "free") {
        return Err(ApiError::invalid_field("root", "enum"));
    }
    let root = root
        .map(String::from)
        .or_else(|| parent.is_none().then(|| "free".to_string()));
    let place = commands::place(db, project, parent, root).await?;
    Ok(match place.parent_id() {
        Some(id) => Target {
            parent_id: Some(id),
            root: None,
        },
        None => Target {
            parent_id: None,
            root: Some(place.area),
        },
    })
}

async fn place(db: &mut PgConnection, project: Uuid, target: &Target) -> Result<commands::Place> {
    commands::place(db, project, target.parent_id, target.root.clone()).await
}

/// What would be made, without writing.
pub async fn preview(db: &mut PgConnection, project: Uuid, file_name: &str, bytes: &[u8], target: &Target) -> Result<Report> {
    Ok(plan_for(db, project, file_name, bytes, target).await?.report())
}

async fn plan_for(db: &mut PgConnection, project: Uuid, file_name: &str, bytes: &[u8], target: &Target) -> Result<Plan> {
    let place = place(db, project, target).await?;
    plan(file_name, bytes, place.parent_type()?, &place.area)
}

/// The docs, made all together or not at all, with their files stored and their links pointed at the new docs.
pub async fn commit(
    change: &mut Change,
    storage: &Storage,
    file_name: &str,
    bytes: &[u8],
    target: &Target,
) -> Result<(Report, Vec<ImportCreated>)> {
    let project = change.project.id;
    let place = place(&mut change.tx, project, target).await?;
    let plan = plan(file_name, bytes, place.parent_type()?, &place.area)?;
    if let Some(first) = plan.refusals.first() {
        let more = plan.refusals.len() - 1;
        return Err(refused(format!(
            "Nothing was imported: {}: {}{}",
            first.file,
            first.message,
            if more > 0 {
                format!(" (and {more} more)")
            } else {
                String::new()
            }
        )));
    }
    // the doc rows first, parents before children, so links can name every new doc
    let mut ids: Vec<Uuid> = Vec::with_capacity(plan.nodes.len());
    for n in &plan.nodes {
        let (parent, parent_type) = match n.parent {
            Some(i) => (Some(ids[i]), Some(plan.nodes[i].kind)),
            None => (place.parent_id(), place.parent_type()?),
        };
        guard::require_fits(n.kind, parent_type, n.parent.is_none().then_some(place.area.as_str()))?;
        guard::require_title(n.kind, None, &n.title)?;
        let sort_key = commands::last_key(&mut change.tx, project, parent, &place.area).await?;
        let new = New {
            parent,
            of: n.kind,
            subdoc_kind: None,
            number: None,
            title: &n.title,
            sort_key,
        };
        ids.push(commands::insert(change, new).await?.id);
    }
    let mut created = Vec::with_capacity(ids.len());
    for (i, n) in plan.nodes.iter().enumerate() {
        let id = ids[i];
        let slug = slugs::current(&mut change.tx, id).await?;
        let mut stored = HashMap::new();
        for file in &n.attachments {
            let Some(bytes) = plan.entries.get(file) else { continue };
            let name = file.rsplit('/').next().unwrap_or(file);
            let at = attachments::store(
                storage,
                &mut change.tx,
                project,
                "doc",
                id,
                name,
                mime(name),
                bytes.clone(),
                change.actor.user_id,
                change.now,
            )
            .await?;
            stored.insert(file.clone(), at.id);
        }
        let markdown = rewrite(n, &plan, &ids, &stored);
        if markdown.encode_utf16().count() > MAX_MARKDOWN {
            return Err(refused(format!(
                "Nothing was imported: {} has more than 1 MB of Markdown",
                n.path
            )));
        }
        change.body(id, &markdown).await?;
        let owner = Owner::doc(project, change.project.key.clone(), id);
        mentions::rebuild_doc(&mut change.tx, &owner, change.now).await?;
        created.push(ImportCreated {
            id,
            ref_: None,
            slug,
            title: n.title.clone(),
        });
    }
    Ok((plan.report(), created))
}

// ---- the plan

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn by_name(a: &String, b: &String) -> std::cmp::Ordering {
    lower(a).cmp(&lower(b)).then_with(|| a.cmp(b))
}

fn plan(file_name: &str, bytes: &[u8], root_parent: Option<DocType>, root_area: &str) -> Result<Plan> {
    let entries = entries(file_name, bytes)?;
    let mut md_files: Vec<String> = entries.keys().filter(|k| is_markdown(k)).cloned().collect();
    md_files.sort_by(by_name);
    if md_files.is_empty() {
        return Err(ApiError::rule("import.empty").detail("The upload holds no Markdown files"));
    }
    // every folder that holds Markdown, at any depth, is a doc
    let mut folder_set: HashSet<String> = HashSet::new();
    for f in &md_files {
        let mut d = dir_of(f);
        while !d.is_empty() {
            folder_set.insert(d.to_string());
            d = dir_of(d);
        }
    }
    let mut folders: Vec<String> = folder_set.iter().cloned().collect();
    folders.sort_by(by_name);
    // `Ops.md` beside `Ops/` is Ops's body (FR-2.9.2)
    let mut items: Vec<String> = folders.clone();
    for f in &md_files {
        if !folder_set.contains(strip_ext(f)) {
            items.push(f.clone());
        }
    }
    // parents before children: level by level, in name order
    items.sort_by(|a, b| {
        let (da, db) = (a.split('/').count(), b.split('/').count());
        da.cmp(&db).then_with(|| lower(a).cmp(&lower(b)))
    });

    let mut nodes: Vec<Node> = Vec::new();
    let mut by_folder: HashMap<String, usize> = HashMap::new();
    let mut by_file: HashMap<String, usize> = HashMap::new();
    let mut refusals = Vec::new();
    let pasted = file_name == "pasted.md";
    for item in &items {
        let folder = folder_set.contains(item);
        let parent = by_folder.get(dir_of(item)).copied();
        let body_file = if folder {
            [format!("{item}.md"), format!("{item}.markdown")]
                .into_iter()
                .find(|f| entries.contains_key(f))
        } else {
            Some(item.clone())
        };
        let raw = match &body_file {
            Some(f) => String::from_utf8_lossy(&entries[f]).replace("\r\n", "\n"),
            None => String::new(),
        };
        let front = front_matter(&raw);
        let name = item.rsplit('/').next().unwrap_or(item);
        let mut title = match &front.title {
            Some(t) => t.clone(),
            None if folder => name.to_string(),
            None => strip_ext(name).to_string(),
        };
        if pasted && front.title.is_none() {
            title = first_heading(front.body, "Imported doc");
        }
        let title = title.trim().to_string();
        let body = drop_title_heading(front.body, &title);
        let mut kind = DocType::Free;
        let mut problem_text = None;
        if let Some(t) = &front.kind {
            match t.to_lowercase().parse::<DocType>() {
                Ok(k) => kind = k,
                Err(_) => problem_text = Some(format!("Unknown doc type {t}")),
            }
        }
        if problem_text.is_none() && matches!(kind, DocType::Plan | DocType::Cycle | DocType::Subdoc) {
            problem_text = Some("Plans, cycles and sub-docs are made in the app, not imported".to_string());
        }
        if problem_text.is_none() {
            let (parent_type, root) = match parent {
                Some(i) => (Some(nodes[i].kind), None),
                None => (root_parent, Some(root_area)),
            };
            let fits = guard::require_fits(kind, parent_type, root).and_then(|()| guard::require_title(kind, None, &title));
            if let Err(e) = fits {
                problem_text = e.detail;
            }
        }
        if let Some(message) = problem_text {
            refusals.push(problem(body_file.clone().unwrap_or_else(|| format!("{item}/")), message));
        }
        let index = nodes.len();
        nodes.push(Node {
            path: if folder { format!("{item}/") } else { item.clone() },
            dir: match &body_file {
                Some(f) => dir_of(f).to_string(),
                None => item.clone(),
            },
            title,
            kind,
            body,
            parent,
            depth: parent.map_or(0, |i| nodes[i].depth + 1),
            attachments: Vec::new(),
        });
        if folder {
            by_folder.insert(item.clone(), index);
        }
        if let Some(f) = body_file {
            by_file.insert(f, index);
        }
    }
    // links: count the attachments each doc takes, and list what leads nowhere
    let mut broken = Vec::new();
    for n in nodes.iter_mut() {
        let mut seen = HashSet::new();
        let (file, dir) = (file_of(n), n.dir.clone());
        for m in LINK.captures_iter(&n.body) {
            let target = &m[3];
            if is_outside(target) {
                continue;
            }
            match resolve(&dir, target) {
                Some(path) if by_file.contains_key(&path) || folder_set.contains(strip_slash(&path)) => {}
                Some(path) if entries.contains_key(&path) && !is_markdown(&path) => {
                    if seen.insert(path.clone()) {
                        n.attachments.push(path);
                    }
                }
                _ => broken.push(problem(file.clone(), target)),
            }
        }
    }
    Ok(Plan {
        nodes,
        entries,
        by_file,
        by_folder,
        refusals,
        broken,
    })
}

fn is_outside(target: &str) -> bool {
    SCHEME.is_match(target) || target.starts_with('#') || target.starts_with('/')
}

/// The body with links pointing at the new docs and files; links that lead nowhere keep only their text.
fn rewrite(n: &Node, plan: &Plan, ids: &[Uuid], stored: &HashMap<String, Uuid>) -> String {
    LINK.replace_all(&n.body, |m: &regex::Captures| {
        let (bang, text, target) = (&m[1], &m[2], &m[3]);
        if is_outside(target) {
            return m[0].to_string();
        }
        let path = resolve(&n.dir, target);
        let doc = path
            .as_ref()
            .and_then(|p| plan.by_file.get(p).or_else(|| plan.by_folder.get(strip_slash(p))).copied());
        match (doc, path.as_ref().and_then(|p| stored.get(p))) {
            (Some(i), _) => format!("@[{}](doc:{})", plan.nodes[i].title, ids[i]),
            (None, Some(file)) => format!("{bang}[{text}](attachment:{file})"),
            _ => text.to_string(),
        }
    })
    .into_owned()
}

fn file_of(n: &Node) -> String {
    match n.path.strip_suffix('/') {
        Some(folder) => format!("{folder}.md"),
        None => n.path.clone(),
    }
}

// ---- reading the upload

fn unreadable() -> ApiError {
    ApiError::rule("import.unreadable").detail("The .zip could not be read")
}

fn too_large(detail: String) -> ApiError {
    ApiError::rule("import.too_large").detail(detail)
}

/// Path to bytes: the .zip's files, or the one .md. Hidden files and macOS metadata are left out.
fn entries(file_name: &str, bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>> {
    let mut out = HashMap::new();
    if !lower(file_name).ends_with(".zip") {
        let name = if is_markdown(file_name) {
            file_name.to_string()
        } else {
            format!("{file_name}.md")
        };
        out.insert(name, bytes.to_vec());
        return Ok(out);
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| unreadable())?;
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).map_err(|_| unreadable())?;
        if e.is_dir() {
            continue;
        }
        let Some(path) = normalize(e.name()) else { continue };
        if path.starts_with("__MACOSX/") || path.rsplit('/').next().is_some_and(|n| n.starts_with('.')) {
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            return Err(too_large(format!("A .zip may hold at most {MAX_ENTRIES} files")));
        }
        let mut b = Vec::new();
        (&mut e)
            .take(MAX_UNZIPPED - total + 1)
            .read_to_end(&mut b)
            .map_err(|_| unreadable())?;
        total += b.len() as u64;
        if total > MAX_UNZIPPED {
            return Err(too_large("The .zip unpacks to more than 300 MB".into()));
        }
        out.insert(path, b);
    }
    Ok(out)
}

/// The path without empty and `.` parts and with `..` applied; `None` when it leaves the upload or names nothing.
fn normalize(raw: &str) -> Option<String> {
    let slashed = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for s in slashed.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A relative link, from a directory inside the upload, to the path it names; `None` if it leaves the upload.
fn resolve(dir: &str, link: &str) -> Option<String> {
    let mut l = link;
    if let Some(i) = l.find('#') {
        l = &l[..i];
    }
    if let Some(i) = l.find('?') {
        l = &l[..i];
    }
    if l.is_empty() {
        return None;
    }
    let l = percent_decode(l);
    normalize(&if dir.is_empty() { l } else { format!("{dir}/{l}") })
}

/// `%XX` decoded as UTF-8; a `+` stays a plus; the text as written when an escape is broken.
fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
            match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(byte) => {
                    out.push(byte);
                    i += 3;
                }
                None => return text.to_string(),
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn strip_slash(p: &str) -> &str {
    p.strip_suffix('/').unwrap_or(p)
}

fn is_markdown(path: &str) -> bool {
    let l = lower(path);
    l.ends_with(".md") || l.ends_with(".markdown")
}

/// The path without its .md or .markdown ending.
fn strip_ext(path: &str) -> &str {
    let l = lower(path);
    let cut = if l.ends_with(".markdown") {
        9
    } else if l.ends_with(".md") {
        3
    } else {
        0
    };
    // the ending is ASCII, so the same number of bytes ends the original
    &path[..path.len() - cut]
}

fn mime(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| lower(e)).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

struct Front<'a> {
    title: Option<String>,
    kind: Option<String>,
    body: &'a str,
}

/// `title:` and `type:` from YAML front matter; the rest of it is ignored.
fn front_matter(md: &str) -> Front<'_> {
    let Some(m) = FRONT.captures(md) else {
        return Front {
            title: None,
            kind: None,
            body: md,
        };
    };
    let (mut title, mut kind) = (None, None);
    for line in m[1].split('\n') {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        let v = v.strip_prefix(['"', '\'']).unwrap_or(v);
        let v = v.strip_suffix(['"', '\'']).unwrap_or(v);
        if v.is_empty() {
            continue;
        }
        match k.trim().to_lowercase().as_str() {
            "title" => title = Some(v.to_string()),
            "type" => kind = Some(v.to_string()),
            _ => {}
        }
    }
    Front {
        title,
        kind,
        body: &md[m.get(0).map_or(0, |all| all.end())..],
    }
}

/// Outline puts the title as the first heading; the doc already has it as its title.
fn drop_title_heading(body: &str, title: &str) -> String {
    let trimmed = body.trim_start();
    let first = trimmed.lines().next().unwrap_or("");
    if first == format!("# {title}") {
        return trimmed[first.len()..].trim_start().to_string();
    }
    body.to_string()
}

fn first_heading(body: &str, fallback: &str) -> String {
    body.lines()
        .filter_map(|l| l.strip_prefix("# "))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
            for (name, data) in files {
                z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
        }
        out
    }

    fn titles(p: &Plan) -> Vec<(String, i64)> {
        p.nodes.iter().map(|n| (n.title.clone(), n.depth)).collect()
    }

    #[test]
    fn paths_are_normalised() {
        assert_eq!(normalize("a/./b//c.md").as_deref(), Some("a/b/c.md"));
        assert_eq!(normalize("a/b/../c.md").as_deref(), Some("a/c.md"));
        assert_eq!(normalize("../c.md"), None);
        assert_eq!(normalize("a\\b.md").as_deref(), Some("a/b.md"));
        assert_eq!(normalize("/"), None);
    }

    #[test]
    fn links_resolve_against_their_directory() {
        assert_eq!(resolve("Guides", "../Ops.md").as_deref(), Some("Ops.md"));
        assert_eq!(resolve("Guides", "img/a%20b.png#x").as_deref(), Some("Guides/img/a b.png"));
        assert_eq!(resolve("", "a+b.png").as_deref(), Some("a+b.png"));
        assert_eq!(resolve("Guides", "../../x.md"), None);
        assert_eq!(resolve("Guides", "#top"), None);
    }

    #[test]
    fn front_matter_gives_title_and_type() {
        let f = front_matter("---\ntitle: \"Hello\"\ntype: pillar\nother: x\n---\nBody\n");
        assert_eq!(f.title.as_deref(), Some("Hello"));
        assert_eq!(f.kind.as_deref(), Some("pillar"));
        assert_eq!(f.body, "Body\n");
        let none = front_matter("# Just text\n");
        assert!(none.title.is_none() && none.body == "# Just text\n");
    }

    #[test]
    fn the_title_heading_is_dropped_once() {
        assert_eq!(drop_title_heading("# Ops\n\nText\n", "Ops"), "Text\n");
        assert_eq!(drop_title_heading("# Other\nText", "Ops"), "# Other\nText");
    }

    #[test]
    fn a_zip_becomes_docs_parents_first() {
        let zip = zip_of(&[
            (
                "Ops.md",
                b"# Ops\nSee [setup](Ops/Setup.md) and ![pic](img/a.png) and [gone](Missing.md).",
            ),
            ("Ops/Setup.md", b"Steps\n"),
            ("Ops/Deep/Leaf.md", b"Leaf\n"),
            ("img/a.png", b"png"),
            ("__MACOSX/x.md", b"junk"),
            (".hidden.md", b"junk"),
        ]);
        let p = plan("notes.zip", &zip, None, "free").unwrap();
        assert!(p.refusals.is_empty());
        assert_eq!(
            titles(&p),
            vec![
                ("Ops".to_string(), 0),
                ("Deep".to_string(), 1),
                ("Setup".to_string(), 1),
                ("Leaf".to_string(), 2),
            ]
        );
        // the folder's body is the file beside it, with its title heading dropped
        assert!(p.nodes[0].body.starts_with("See [setup]"));
        assert_eq!(p.nodes[0].attachments, vec!["img/a.png".to_string()]);
        assert_eq!(p.broken.len(), 1);
        assert_eq!(
            (p.broken[0].file.as_str(), p.broken[0].message.as_str()),
            ("Ops.md", "Missing.md")
        );
    }

    #[test]
    fn links_are_rewritten_to_the_new_docs_and_files() {
        let zip = zip_of(&[
            ("A.md", b"[b](B.md) ![i](i.png) [gone](nope.md) [web](https://x.y)"),
            ("B.md", b"b"),
            ("i.png", b"p"),
        ]);
        let p = plan("x.zip", &zip, None, "free").unwrap();
        let ids = [Uuid::from_u128(1), Uuid::from_u128(2)];
        let file = Uuid::from_u128(9);
        let out = rewrite(&p.nodes[0], &p, &ids, &HashMap::from([("i.png".to_string(), file)]));
        assert_eq!(
            out,
            format!("@[B](doc:{}) ![i](attachment:{file}) gone [web](https://x.y)", ids[1])
        );
    }

    #[test]
    fn the_guard_refuses_what_does_not_fit() {
        let zip = zip_of(&[
            ("Bad.md", b"---\ntype: pillar\n---\nx"),
            ("Odd.md", b"---\ntype: banana\n---\nx"),
            ("P.md", b"---\ntype: plan\n---\nx"),
        ]);
        let p = plan("x.zip", &zip, None, "free").unwrap();
        let said: Vec<_> = p.refusals.iter().map(|r| (r.file.as_str(), r.message.as_str())).collect();
        assert_eq!(
            said,
            vec![
                ("Bad.md", "A pillar must sit at the chain root"),
                ("Odd.md", "Unknown doc type banana"),
                ("P.md", "Plans, cycles and sub-docs are made in the app, not imported"),
            ]
        );
    }

    #[test]
    fn pasted_text_takes_its_first_heading() {
        let p = plan("pasted.md", b"intro\n# The Title\nmore", None, "free").unwrap();
        assert_eq!(p.nodes[0].title, "The Title");
        let none = plan("pasted.md", b"no heading", None, "free").unwrap();
        assert_eq!(none.nodes[0].title, "Imported doc");
    }

    #[test]
    fn nothing_to_import_is_said() {
        let zip = zip_of(&[("a.png", b"p")]);
        let e = plan("x.zip", &zip, None, "free").err().unwrap();
        assert_eq!(e.code, "import.empty");
        assert_eq!(
            plan("x.zip", b"not a zip", None, "free").err().unwrap().code,
            "import.unreadable"
        );
    }
}
