//! Doc export as Markdown and PDF (card #225; FR-2.7.8, FR-2.7.9; AC-2.7.7, AC-2.7.8), ported from the prototype's
//! ExportIT. The PDF's text is read back with poppler's `pdftotext`. These need Postgres, the stack's MinIO and
//! `pdftotext`; without them they say so and pass, unless ROX_IT_STACK=required.
mod common;
use axum::http::Method;
use common::{Caller, Reply, World, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::io::Read;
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
    let poppler = std::process::Command::new("pdftotext").arg("-v").output().is_ok();
    if !(minio && poppler) {
        assert!(
            std::env::var("ROX_IT_STACK").as_deref() != Ok("required"),
            "export tests need MinIO on localhost:9000 (up: {minio}) and pdftotext (found: {poppler})"
        );
        eprintln!("skipped: MinIO or pdftotext missing");
    }
    minio && poppler
}

struct E {
    w: World,
    member: Caller,
    guest: Caller,
    outsider: Caller,
    http: reqwest::Client,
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
    for handle in ["own", "mem", "gst", "out"] {
        let id = w.user(handle, false).await;
        callers.push(w.browser(id).await);
    }
    let [owner, member, guest, outsider] = callers.try_into().ok().unwrap();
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
    E {
        w,
        member,
        guest,
        outsider,
        http: reqwest::Client::new(),
    }
}

impl E {
    /// id and slug.
    async fn doc(&self, title: &str, markdown: &str, parent: Option<&str>) -> (String, String) {
        let mut body = json!({"title": title, "markdown": markdown});
        match parent {
            Some(p) => body["parentId"] = json!(p),
            None => body["root"] = json!("free"),
        }
        let r = self.w.call(&self.member, Method::POST, &format!("{BASE}/docs"), body).await;
        assert_eq!(r.status, 201, "{}", r.body);
        (r.body["id"].as_str().unwrap().into(), r.body["slug"].as_str().unwrap().into())
    }

    async fn attach(&self, doc: &str, name: &str, bytes: &[u8]) -> String {
        let body = json!({"ownerType": "doc", "ownerId": doc, "name": name, "mime": "image/png", "size": bytes.len()});
        let slot = self.w.call(&self.member, Method::POST, &format!("{BASE}/files"), body).await;
        assert_eq!(slot.status, 201, "{}", slot.body);
        let put = self
            .http
            .put(slot.body["url"].as_str().unwrap())
            .header("content-type", "image/png")
            .body(bytes.to_vec())
            .send()
            .await
            .unwrap();
        assert!(put.status().is_success());
        let id = slot.body["id"].as_str().unwrap();
        let done = self
            .w
            .call(
                &self.member,
                Method::POST,
                &format!("{BASE}/files/{id}/complete"),
                Value::Null,
            )
            .await;
        assert_eq!(done.status, 200);
        id.to_string()
    }

    async fn write(&self, id: &str, markdown: &str) {
        let path = format!("{BASE}/docs/{id}");
        let read = self
            .w
            .send_with(&self.member, Method::GET, &path, ("accept", "text/markdown"), Value::Null)
            .await;
        let tag = read.headers["etag"].to_str().unwrap().to_string();
        let w = self
            .w
            .send_headers(
                &self.member,
                Method::PUT,
                &format!("{path}/content"),
                &[("if-match", &tag)],
                "text/markdown; charset=utf-8",
                markdown.into(),
            )
            .await;
        assert_eq!(w.status, 200, "{}", w.body);
    }

    async fn export(&self, who: &Caller, id: &str, query: &str) -> Reply {
        self.w
            .send_headers(
                who,
                Method::GET,
                &format!("{BASE}/docs/{id}/export?{query}"),
                &[("accept", "*/*")],
                "",
                String::new(),
            )
            .await
    }
}

fn bytes(r: &Reply) -> Vec<u8> {
    r.raw.clone()
}

fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut out = Vec::new();
            f.read_to_end(&mut out).unwrap();
            (f.name().to_string(), out)
        })
        .collect()
}

fn pdf_text(pdf: &[u8]) -> String {
    let dir = std::env::temp_dir().join(format!("rox-export-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("out.pdf");
    std::fs::write(&file, pdf).unwrap();
    let out = std::process::Command::new("pdftotext")
        .arg("-enc")
        .arg("UTF-8")
        .arg(&file)
        .arg("-")
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    use unicode_normalization::UnicodeNormalization;
    String::from_utf8(out.stdout).unwrap().nfc().collect()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_7_a_doc_with_an_image_exports_as_a_zip_with_its_file_and_as_a_pdf_showing_it(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let (id, slug) = e.doc("Ghi chú vận hành", "Đường ống chính\n", None).await;
    let img = e.attach(&id, "sơ đồ.png", PNG).await;
    e.write(
        &id,
        &format!("# Đường ống chính\n\nKiểm tra van mỗi tuần.\n\n![sơ đồ](attachment:{img})\n\n| Tầng | Van |\n| --- | --- |\n| Hầm | V1 |\n"),
    )
    .await;

    let md = e.export(&e.guest, &id, "format=md").await;
    assert_eq!(md.status, 200, "{}", md.text);
    assert_eq!(md.headers["content-type"], "application/zip");
    assert!(
        md.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains(&format!("{slug}.zip"))
    );
    let entries = unzip(&bytes(&md));
    let md_name = format!("{slug}/{slug}.md");
    let text = String::from_utf8(entries.iter().find(|(n, _)| *n == md_name).expect("the .md").1.clone()).unwrap();
    assert!(
        text.contains("Kiểm tra van mỗi tuần.") && !text.contains("attachment:"),
        "{text}"
    );
    let (file, png) = entries
        .iter()
        .find(|(n, _)| n.starts_with(&format!("{slug}/files/")))
        .expect("the image");
    assert_eq!(png, PNG);
    assert!(text.contains(&format!("]({})", &file[slug.len() + 1..])), "{text}");

    let pdf = e.export(&e.guest, &id, "format=pdf").await;
    assert_eq!(pdf.status, 200, "{}", pdf.text);
    assert_eq!(pdf.headers["content-type"], "application/pdf");
    let raw = bytes(&pdf);
    assert!(raw.starts_with(b"%PDF-"));
    let t = pdf_text(&raw);
    for want in ["Ghi chú vận hành", "Đường ống chính", "Kiểm tra van mỗi tuần.", "Hầm"] {
        assert!(t.contains(want), "{want} in {t}");
    }
    assert!(String::from_utf8_lossy(&raw).contains("/Image"), "the image is drawn");
    expect(&e.export(&e.outsider, &id, "format=md").await, 404, "not_found");
    expect(&e.export(&e.guest, &id, "format=docx").await, 400, "validation.invalid");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_plain_doc_exports_as_one_markdown_file(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let (id, slug) = e.doc("Plain", "Just text, with @mentions left alone.\n", None).await;
    let md = e.export(&e.guest, &id, "format=md").await;
    assert_eq!(md.status, 200);
    assert!(md.headers["content-type"].to_str().unwrap().starts_with("text/markdown"));
    assert!(
        md.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains(&format!("{slug}.md"))
    );
    assert!(md.text.contains("Just text"));
    // by slug too, as links name docs
    assert_eq!(e.export(&e.guest, &slug, "format=md").await.status, 200);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn ac_2_7_8_with_children_the_zip_has_a_folder_per_doc_matching_the_tree(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let (notes, n) = e.doc("Notes", "top\n", None).await;
    let (m1, s1) = e.doc("Meeting 1", "first meeting\n", Some(&notes)).await;
    let (_, s2) = e.doc("Meeting 2", "second meeting\n", Some(&notes)).await;
    let (_, deep) = e.doc("Actions", "do things\n", Some(&m1)).await;
    let zip = e.export(&e.member, &notes, "format=md&children=true").await;
    assert_eq!(zip.status, 200);
    let names: Vec<String> = unzip(&bytes(&zip)).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        vec![
            format!("{n}/{n}.md"),
            format!("{n}/{s1}/{s1}.md"),
            format!("{n}/{s1}/{deep}/{deep}.md"),
            format!("{n}/{s2}/{s2}.md"),
        ]
    );
    let pdf = e.export(&e.member, &notes, "format=pdf&children=true").await;
    let t = pdf_text(&bytes(&pdf));
    let at: Vec<usize> = ["first meeting", "do things", "second meeting"]
        .iter()
        .map(|w| t.find(w).unwrap_or_else(|| panic!("{w} in {t}")))
        .collect();
    assert!(at.windows(2).all(|p| p[0] < p[1]), "{at:?}");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_export_of_more_than_200_docs_is_refused(pool: PgPool) {
    if !ready() {
        return;
    }
    let e = setup(pool).await;
    let (root, _) = e.doc("Big", "x\n", None).await;
    // made in the database: 200 children through the API would take long
    sqlx::query(
        "insert into docs (id, project_id, area, parent_id, type, title, state, sort_key, created_by, updated_by)
         select gen_random_uuid(), d.project_id, d.area, d.id, 'free', 'Child ' || n, 'active', lpad(n::text, 4, '0'),
             d.created_by, d.created_by
         from docs d, generate_series(1, 200) n where d.id = $1::uuid",
    )
    .bind(&root)
    .execute(&e.w.state.pool)
    .await
    .unwrap();
    expect(
        &e.export(&e.member, &root, "format=pdf&children=true").await,
        413,
        "export.too_large",
    );
    assert_eq!(
        e.export(&e.member, &root, "format=md").await.status,
        200,
        "alone it is one doc"
    );
}
