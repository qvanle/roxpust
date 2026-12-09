//! Markdown import. An upload is kept as a
//! file of owner `import`, so these need Postgres and the stack's MinIO; without MinIO they say so and pass, unless
//! ROX_IT_STACK=required.
mod common;
use axum::http::Method;
use common::{Caller, Reply, World, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::io::Write;
use uuid::Uuid;

const BASE: &str = "/api/v1/projects/alpha";
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78,
    0xda, 0x63, 0xfc, 0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn ready() -> bool {
    let minio =
        std::net::TcpStream::connect_timeout(&"127.0.0.1:9000".parse().unwrap(), std::time::Duration::from_secs(1)).is_ok();
    if !minio {
        assert!(
            std::env::var("ROX_IT_STACK").as_deref() != Ok("required"),
            "import tests need MinIO on localhost:9000"
        );
        eprintln!("skipped: MinIO missing");
    }
    minio
}

struct E {
    w: World,
    member: Caller,
    guest: Caller,
}

async fn setup(pool: PgPool) -> E {
    let bucket = format!("it-{}", &Uuid::new_v4().simple().to_string()[..16]);
    let w = World::new(
        pool,
        &[
            ("ROX_STORAGE_ENDPOINT", "http://localhost:9000"),
            ("ROX_STORAGE_BUCKET", &bucket),
            ("ROX_STORAGE_KEY", "roxpust"),
            ("ROX_STORAGE_SECRET", "roxpust-local-minio"),
            ("ROX_STORAGE_REGION", "us-east-1"),
        ],
    );
    let mut callers = Vec::new();
    for handle in ["own", "mem", "gst"] {
        let id = w.user(handle, false).await;
        callers.push(w.browser(id).await);
    }
    let [owner, member, guest] = callers.try_into().ok().unwrap();
    let made = w
        .call(
            &owner,
            Method::POST,
            "/api/v1/projects",
            json!({"name": "Alpha", "key": "alpha"}),
        )
        .await;
    assert_eq!(made.status, 201);
    for (handle, role) in [("mem", "member"), ("gst", "guest")] {
        let added = w
            .call(
                &owner,
                Method::POST,
                &format!("{BASE}/members"),
                json!({"handle": handle, "role": role}),
            )
            .await;
        assert_eq!(added.status, 201);
    }
    E { w, member, guest }
}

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

const BOUNDARY: &str = "----rox";

/// A multipart body: text fields, and one file.
fn form(fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut b = Vec::new();
    for (k, v) in fields {
        write!(
            b,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
        )
        .unwrap();
    }
    if let Some((name, bytes)) = file {
        write!(
            b,
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .unwrap();
        b.extend_from_slice(bytes);
        b.extend_from_slice(b"\r\n");
    }
    write!(b, "--{BOUNDARY}--\r\n").unwrap();
    b
}

impl E {
    async fn start(&self, who: &Caller, fields: &[(&str, &str)], file: Option<(&str, &[u8])>) -> Reply {
        self.w
            .send_bytes(
                who,
                Method::POST,
                &format!("{BASE}/imports"),
                &format!("multipart/form-data; boundary={BOUNDARY}"),
                form(fields, file),
            )
            .await
    }

    async fn zip(&self, who: &Caller, root: &str, files: &[(&str, &[u8])]) -> Reply {
        self.start(
            who,
            &[("kind", "markdown"), ("root", root)],
            Some(("export.zip", &zip_of(files))),
        )
        .await
    }

    async fn commit(&self, id: &str) -> Reply {
        self.w
            .call(&self.member, Method::POST, &format!("{BASE}/imports/{id}/commit"), json!({}))
            .await
    }

    async fn tree(&self) -> Vec<Value> {
        let r = self.w.get(&self.member, &format!("{BASE}/docs/tree")).await;
        assert_eq!(r.status, 200);
        r.body["items"].as_array().unwrap().clone()
    }

    async fn titles(&self) -> Vec<String> {
        self.tree()
            .await
            .iter()
            .map(|n| n["title"].as_str().unwrap().to_string())
            .collect()
    }

    async fn markdown(&self, id: &str) -> String {
        let r = self
            .w
            .send_with(
                &self.member,
                Method::GET,
                &format!("{BASE}/docs/{id}"),
                ("accept", "text/markdown"),
                Value::Null,
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        r.text
    }
}

const OUTLINE: &[(&str, &[u8])] = &[
    (
        "Ops.md",
        b"# Ops\n\nEverything we run. See [Setup](Ops/Setup.md) and [gone](Missing.md).\n",
    ),
    (
        "Ops/Setup.md",
        b"---\ntitle: Setup guide\n---\nSteps ![shot](../img/shot.png) and [web](https://example.com).\n",
    ),
    ("Ops/Deep/Leaf.md", b"Leaf\n"),
    ("img/shot.png", PNG),
];

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_9_1_a_single_file_becomes_one_doc_with_its_content(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e
        .start(
            &e.member,
            &[("kind", "markdown"), ("root", "free")],
            Some(("Meeting 9.md", b"# Meeting 9\n\nWe agreed on the rota.\n")),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.body);
    common::assert_schema("Import", &r.body);
    assert_eq!(r.body["state"], "preview");
    assert_eq!(
        r.body["docs"],
        json!([{"path": "Meeting 9.md", "title": "Meeting 9", "type": "free", "depth": 0, "files": 0}])
    );
    let id = r.body["id"].as_str().unwrap();
    let done = e.commit(id).await;
    assert_eq!(done.status, 200, "{}", done.body);
    common::assert_schema("Import", &done.body);
    assert_eq!(done.body["state"], "committed");
    let doc = done.body["created"][0]["id"].as_str().unwrap();
    assert!(e.markdown(doc).await.contains("We agreed on the rota."));
    assert!(e.w.actions().await.contains(&"import.committed".to_string()));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_9_5_the_preview_writes_nothing_and_the_commit_makes_the_tree(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let before = e.tree().await.len();
    let r = e.zip(&e.member, "free", OUTLINE).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let docs: Vec<(String, i64, i64)> = r.body["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["title"].as_str().unwrap().into(),
                d["depth"].as_i64().unwrap(),
                d["files"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        docs,
        vec![
            ("Ops".to_string(), 0, 0),
            ("Deep".to_string(), 1, 0),
            ("Setup guide".to_string(), 1, 1),
            ("Leaf".to_string(), 2, 0)
        ]
    );
    assert_eq!(r.body["brokenLinks"], json!([{"file": "Ops.md", "message": "Missing.md"}]));
    assert_eq!(e.tree().await.len(), before, "a preview writes no doc");
    let got =
        e.w.get(&e.member, &format!("{BASE}/imports/{}", r.body["id"].as_str().unwrap()))
            .await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body["docs"], r.body["docs"]);

    let done = e.commit(r.body["id"].as_str().unwrap()).await;
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(e.tree().await.len(), before + 4);
    let created = done.body["created"].as_array().unwrap();
    assert_eq!(created.len(), 4);
    let by = |title: &str| {
        created.iter().find(|c| c["title"] == title).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    // the children sit under their folder
    let tree = e.tree().await;
    let parent_of = |id: &str| {
        tree.iter().find(|n| n["id"] == id).unwrap()["parentId"]
            .as_str()
            .map(String::from)
    };
    assert_eq!(parent_of(&by("Setup guide")), Some(by("Ops")));
    assert_eq!(parent_of(&by("Leaf")), Some(by("Deep")));
    // Ops.md is Ops's body, its link points at the new doc, the broken one keeps only its text
    let ops = e.markdown(&by("Ops")).await;
    assert!(ops.contains(&format!("@[Setup guide](doc:{})", by("Setup guide"))), "{ops}");
    assert!(ops.contains("Everything we run."));
    assert!(ops.contains("and gone."), "{ops}");
    // the image became a file of the Setup doc
    let setup = e.markdown(&by("Setup guide")).await;
    assert!(setup.contains("![shot](attachment:"), "{setup}");
    let files =
        e.w.get(
            &e.member,
            &format!("{BASE}/files?ownerType=doc&ownerId={}", by("Setup guide")),
        )
        .await;
    assert_eq!(files.body["items"][0]["name"], "shot.png");
    assert_eq!(files.body["items"][0]["mime"], "image/png");
    // the committed import is closed
    let again = e.commit(r.body["id"].as_str().unwrap()).await;
    expect(&again, 409, "import.closed");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_9_4_the_guard_refuses_free_docs_under_a_plan_and_a_pillar_in_the_free_area(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e
        .zip(
            &e.member,
            "free",
            &[("Good.md", b"fine"), ("Bad.md", b"---\ntype: pillar\n---\nx")],
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(
        r.body["refusals"],
        json!([{"file": "Bad.md", "message": "A pillar must sit at the chain root"}])
    );
    // confirming anyway writes nothing, and names the file
    let before = e.titles().await;
    let done = e.commit(r.body["id"].as_str().unwrap()).await;
    expect(&done, 422, "import.refused");
    assert!(done.body["detail"].as_str().unwrap().contains("Bad.md"), "{}", done.body);
    assert_eq!(e.titles().await, before);
    // a doc under a plan must be a plan child: free docs are refused there
    let pillar =
        e.w.call(
            &e.member,
            Method::POST,
            &format!("{BASE}/docs"),
            json!({"title": "P", "root": "chain"}),
        )
        .await;
    assert_eq!(pillar.status, 201, "{}", pillar.body);
    let under = e
        .start(
            &e.member,
            &[("kind", "markdown"), ("parentId", pillar.body["id"].as_str().unwrap())],
            Some(("One.md", b"one")),
        )
        .await;
    assert_eq!(under.status, 201, "{}", under.body);
    assert_eq!(under.body["refusals"][0]["file"], "One.md");
    assert_eq!(under.body["refusals"][0]["message"], "A free doc must sit in the free area");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_9_8_front_matter_sets_title_and_type_and_pasted_text_takes_its_heading(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e
        .start(
            &e.member,
            &[("kind", "markdown"), ("root", "free")],
            Some((
                "runbook-a.md",
                b"---\ntitle: Runbook A\ntype: free\n---\n# Runbook A\nDo the thing\n",
            )),
        )
        .await;
    assert_eq!(r.body["docs"][0]["title"], "Runbook A", "{}", r.body);
    assert_eq!(r.body["docs"][0]["type"], "free");
    let pasted = e
        .start(
            &e.member,
            &[("kind", "markdown"), ("root", "free"), ("text", "# Pasted one\n\nhello")],
            None,
        )
        .await;
    assert_eq!(pasted.status, 201, "{}", pasted.body);
    assert_eq!(pasted.body["fileName"], "pasted.md");
    assert_eq!(pasted.body["docs"][0]["title"], "Pasted one");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_9_9_a_guest_is_refused_and_an_empty_start_is_a_validation_error(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e.zip(&e.guest, "free", &[("A.md", b"a")]).await;
    expect(&r, 403, "role.forbidden");
    let none = e.start(&e.member, &[("kind", "markdown")], None).await;
    expect(&none, 422, "validation.required");
    assert_eq!(none.body["detail"], "Choose a file to import, or paste Markdown");
    let empty = e.zip(&e.member, "free", &[("a.png", PNG)]).await;
    expect(&empty, 422, "import.empty");
    let broken = e
        .start(&e.member, &[("kind", "markdown")], Some(("x.zip", b"not a zip")))
        .await;
    expect(&broken, 422, "import.unreadable");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_cancelled_import_is_closed_and_a_stranger_cannot_see_it(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let r = e.zip(&e.member, "free", &[("A.md", b"a")]).await;
    let id = r.body["id"].as_str().unwrap().to_string();
    // a guest may not even look at a markdown import
    let seen = e.w.get(&e.guest, &format!("{BASE}/imports/{id}")).await;
    expect(&seen, 403, "role.forbidden");
    let gone =
        e.w.call(&e.member, Method::DELETE, &format!("{BASE}/imports/{id}"), Value::Null)
            .await;
    assert_eq!(gone.status, 204);
    expect(&e.commit(&id).await, 409, "import.closed");
    expect(
        &e.w.call(&e.member, Method::DELETE, &format!("{BASE}/imports/{id}"), Value::Null)
            .await,
        409,
        "import.closed",
    );
    let missing = e.w.get(&e.member, &format!("{BASE}/imports/{}", Uuid::new_v4())).await;
    expect(&missing, 404, "not_found");
    // the upload is let go, to be erased with the other orphans
    let orphaned: i64 =
        sqlx::query_scalar("select count(*) from attachments where owner_type = 'import' and orphaned_at is not null")
            .fetch_one(&e.w.state.pool)
            .await
            .unwrap();
    assert_eq!(orphaned, 1);
}
