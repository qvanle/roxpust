//! The doc API for tokens: Markdown read with an ETag, merged writes, addressing and events (AC-2.8), ported from the
//! prototype's `MarkdownApiIT`.
mod common;
use axum::http::Method;
use chrono::Duration;
use common::{Caller, Reply, World, expect};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use yrs::updates::decoder::Decode;
use yrs::{Doc, OffsetKind, Options, ReadTxn, Text, TextRef, Transact, TransactionMut, Update};

const BASE: &str = "/api/v1/projects/alpha";

struct Api {
    w: World,
    admin: Caller,
    member: Caller,
    member_id: Uuid,
    token: Caller,
    guest_token: Caller,
}

async fn api(pool: PgPool) -> Api {
    let w = World::new(pool, &[]);
    let mut people = Vec::new();
    for handle in ["olive", "adam", "mina", "gus"] {
        let id = w.user(handle, false).await;
        people.push((id, w.browser(id).await));
    }
    let owner = people[0].1.clone();
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(w.call(&owner, Method::POST, "/api/v1/projects", body).await.status, 201);
    for (handle, role) in [("adam", "admin"), ("mina", "member"), ("gus", "guest")] {
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&owner, Method::POST, &format!("{BASE}/members"), body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    let all = |name: &str| json!({"name": name, "access": "read_write", "allProjects": true});
    let (token, _) = w.token(&people[2].1, all("ci")).await;
    let (guest_token, _) = w.token(&people[3].1, all("peek")).await;
    Api {
        admin: people[1].1.clone(),
        member: people[2].1.clone(),
        member_id: people[2].0,
        w,
        token,
        guest_token,
    }
}

/// The Markdown below the front matter.
fn content(markdown: &str) -> &str {
    markdown.split_once("\n---\n\n").map_or(markdown, |(_, rest)| rest)
}

fn etag(reply: &Reply) -> String {
    reply.headers["etag"].to_str().unwrap().to_string()
}

impl Api {
    async fn make(&self, who: &Caller, body: Value) -> Value {
        let made = self.w.call(who, Method::POST, &format!("{BASE}/docs"), body).await;
        assert_eq!(made.status, 201, "{}", made.body);
        made.body
    }

    async fn doc(&self, title: &str, markdown: &str) -> String {
        let body = json!({"root": "free", "title": title, "markdown": markdown});
        self.make(&self.member, body).await["id"].as_str().unwrap().to_string()
    }

    async fn read(&self, who: &Caller, name: &str) -> Reply {
        let path = format!("{BASE}/docs/{name}");
        let accept = ("accept", "text/markdown");
        self.w.send_with(who, Method::GET, &path, accept, Value::Null).await
    }

    async fn write(&self, who: &Caller, id: &str, if_match: Option<&str>, markdown: &str) -> Reply {
        let path = format!("{BASE}/docs/{id}/content");
        let headers: Vec<(&str, &str)> = if_match.map(|tag| ("if-match", tag)).into_iter().collect();
        self.w
            .send_headers(
                who,
                Method::PUT,
                &path,
                &headers,
                "text/markdown; charset=utf-8",
                markdown.into(),
            )
            .await
    }

    /// A write that must succeed; returns the content afterwards and the new ETag.
    async fn written(&self, who: &Caller, id: &str, if_match: &str, markdown: &str) -> (String, String, Value) {
        let reply = self.write(who, id, Some(if_match), markdown).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        common::assert_schema("DocContentWrite", &reply.body);
        let after = content(reply.body["markdown"].as_str().unwrap()).to_string();
        (after, etag(&reply), reply.body["skipped"].clone())
    }

    /// Someone types in the doc's first block, as an open editor would.
    async fn type_in(&self, doc: &str, change: impl FnOnce(&TextRef, &mut TransactionMut)) {
        let (block, state, updates): (Uuid, Vec<u8>, Vec<Vec<u8>>) = sqlx::query_as(
            "select id, ytext, array(select update from block_updates where block_id = b.id order by seq)
             from blocks b where owner_id = $1 and deleted_at is null order by sort_key limit 1",
        )
        .bind(Uuid::parse_str(doc).unwrap())
        .fetch_one(&self.w.state.pool)
        .await
        .unwrap();
        let held = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let text = held.get_or_insert_text("t");
        for update in std::iter::once(state).chain(updates) {
            held.transact_mut().apply_update(Update::decode_v1(&update).unwrap()).unwrap();
        }
        let before = held.transact().state_vector();
        change(&text, &mut held.transact_mut());
        let update = held.transact().encode_state_as_update_v1(&before);
        sqlx::query(
            "insert into block_updates (project_id, block_id, update, at)
             select project_id, id, $2, $3 from blocks where id = $1",
        )
        .bind(block)
        .bind(update)
        .bind(self.w.state.clock.now())
        .execute(&self.w.state.pool)
        .await
        .unwrap();
    }
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn ac_2_8_3_a_markdown_read_has_the_docs_facts_and_an_etag(pool: PgPool) {
    let a = api(pool).await;
    let body = json!({"root": "free", "title": "Runbook", "markdown": "# Steps\n\nRestart the **worker**.\n"});
    let made = a.make(&a.member, body).await;
    let id = made["id"].as_str().unwrap();

    let read = a.read(&a.token, id).await;
    assert_eq!(read.status, 200, "{}", read.text);
    assert_eq!(read.headers["content-type"], "text/markdown;charset=UTF-8");
    assert!(etag(&read).starts_with("\"md-"));
    assert!(read.text.starts_with(&format!("---\nid: {id}\n")), "{}", read.text);
    let slug = format!("slug: {}\n", made["slug"].as_str().unwrap());
    for fact in [
        &slug,
        "title: \"Runbook\"\n",
        "type: free\n",
        "parent: null\n",
        "status: null\n",
        "version: ",
        "updated: ",
    ] {
        assert!(read.text.contains(fact), "{fact} in {}", read.text);
    }
    assert_eq!(content(&read.text), "# Steps\n\nRestart the **worker**.\n");

    // JSON stays the default
    let json = a.w.get(&a.member, &format!("{BASE}/docs/{id}")).await;
    assert_eq!(json.body["title"], "Runbook");
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn ac_2_8_6_id_slug_and_path_name_the_same_doc(pool: PgPool) {
    let a = api(pool).await;
    let parent = a.doc("Reliability", "").await;
    let child = a
        .make(&a.member, json!({"parentId": parent, "title": "Runbooks", "markdown": "x\n"}))
        .await;
    let id = child["id"].as_str().unwrap();
    for name in [id, child["slug"].as_str().unwrap(), "Reliability%2FRunbooks"] {
        let read = a.read(&a.member, name).await;
        assert_eq!(read.status, 200, "{name}: {}", read.text);
        assert!(read.text.starts_with(&format!("---\nid: {id}\n")), "{name}");
    }
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn writes_need_a_fresh_etag_and_merge_into_the_live_doc(pool: PgPool) {
    let a = api(pool).await;
    let id = a.doc("Notes", "first line\n\nsecond line\n").await;
    let read = a.read(&a.token, &id).await;
    let tag = etag(&read);
    expect(&a.write(&a.token, &id, None, "x\n").await, 428, "etag.required");
    expect(&a.write(&a.token, &id, Some("\"md-nope\""), "x\n").await, 412, "etag.expired");
    // a guest token may not write
    assert_eq!(
        a.write(&a.guest_token, &id, Some(&tag), content(&read.text)).await.status,
        403
    );

    let edited = read.text.replace("second line", "second line, edited") + "\nthird line\n";
    let (after, next, skipped) = a.written(&a.token, &id, &tag, &edited).await;
    let wanted = "first line\n\nsecond line, edited\n\nthird line\n";
    assert_eq!(after, wanted);
    assert_ne!(next, tag);
    assert_eq!(skipped, json!([]));
    assert_eq!(content(&a.read(&a.member, &id).await.text), wanted);

    // AC-2.8.7 (API half): the change is recorded as made through the token
    let doc = a.w.get(&a.member, &format!("{BASE}/docs/{id}")).await.body;
    assert_eq!(doc["lastEditVia"], "ci");
    assert_eq!(doc["lastEditor"]["id"], a.member_id.to_string());
    assert!(a.w.actions().await.contains(&"doc.content_written".to_string()));

    // an ETag is good for 24 hours
    a.w.state.clock.advance(Duration::hours(25));
    expect(&a.write(&a.token, &id, Some(&next), "late\n").await, 412, "etag.expired");
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn ac_2_8_4_a_write_from_an_older_read_keeps_what_was_typed_since(pool: PgPool) {
    let a = api(pool).await;
    let id = a.doc("Notes", "weekly sync notes\n\nagenda\n").await;
    let read = a.read(&a.token, &id).await;
    // someone types into the first paragraph after the token read it
    a.type_in(&id, |text, txn| text.insert(txn, 17, " (typed live)")).await;
    let edited = content(&read.text).replace("agenda", "agenda: deploy, review");
    let (after, _, _) = a.written(&a.token, &id, &etag(&read), &edited).await;
    assert_eq!(after, "weekly sync notes (typed live)\n\nagenda: deploy, review\n");

    // and a token edit of the same paragraph merges word by word with the typing
    let read = a.read(&a.token, &id).await;
    a.type_in(&id, |text, txn| text.insert(txn, 0, "Our ")).await;
    let edited = content(&read.text).replace("weekly sync notes", "weekly stand-up notes");
    let (after, _, _) = a.written(&a.token, &id, &etag(&read), &edited).await;
    assert!(after.starts_with("Our weekly stand-up notes (typed live)\n"), "{after}");
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn ac_2_8_1_and_2_a_member_token_does_everything_and_a_guest_token_cannot_create(pool: PgPool) {
    let a = api(pool).await;
    let docs = format!("{BASE}/docs");
    let nope = json!({"root": "free", "title": "Nope"});
    assert_eq!(a.w.call(&a.guest_token, Method::POST, &docs, nope).await.status, 403);
    let made = a
        .make(&a.token, json!({"root": "free", "title": "Token doc", "markdown": "hello\n"}))
        .await;
    let id = made["id"].as_str().unwrap();
    let parent = a.make(&a.token, json!({"root": "free", "title": "Parent"})).await;
    let one = format!("{docs}/{id}");

    let rename = json!({"title": "Token doc renamed"});
    let to = json!({"parentId": parent["id"]});
    for (method, path, body, status) in [
        (Method::PATCH, one.clone(), rename, 200),
        (Method::POST, format!("{one}/move"), to, 200),
        (Method::POST, format!("{one}/archive"), Value::Null, 200),
        (Method::POST, format!("{one}/unarchive"), Value::Null, 200),
        (Method::DELETE, one.clone(), Value::Null, 204),
    ] {
        // a rename needs the version the caller last saw
        let version = a.w.get(&a.token, &one).await.body["version"].to_string();
        let tag = format!("\"{version}\"");
        let done = a.w.send_with(&a.token, method, &path, ("if-match", &tag), body).await;
        assert_eq!(done.status, status, "{path}: {}", done.text);
    }
    assert_eq!(a.w.get(&a.token, &one).await.body["state"], "deleted");

    // restore is for Owners and Admins
    let restore = format!("{BASE}/trash/{id}/restore");
    assert_eq!(a.w.call(&a.token, Method::POST, &restore, Value::Null).await.status, 403);
    assert_eq!(a.w.call(&a.admin, Method::POST, &restore, Value::Null).await.status, 200);
    let actions = a.w.actions().await;
    for action in ["created", "renamed", "moved", "archived", "unarchived", "deleted", "restored"] {
        assert!(actions.contains(&format!("doc.{action}")), "{action} in {actions:?}");
    }
}

#[sqlx::test]
#[ignore = "needs postgres"]
async fn ac_2_8_9_create_edit_move_delete_are_four_events_in_order(pool: PgPool) {
    let a = api(pool).await;
    let parent = a.doc("Parent", "").await;
    let id = a.doc("Evented", "one\n").await;
    let read = a.read(&a.member, &id).await;
    a.written(&a.member, &id, &etag(&read), "one, two\n").await;
    let one = format!("{BASE}/docs/{id}");
    let to = json!({"parentId": parent});
    assert_eq!(
        a.w.call(&a.member, Method::POST, &format!("{one}/move"), to).await.status,
        200
    );
    assert_eq!(a.w.call(&a.member, Method::DELETE, &one, Value::Null).await.status, 204);
    let kinds: Vec<String> =
        sqlx::query_scalar("select kind from events where topic = 'doc' and payload->>'id' = $1 order by id")
            .bind(&id)
            .fetch_all(&a.w.state.pool)
            .await
            .unwrap();
    assert_eq!(kinds, ["doc.created", "doc.updated", "doc.moved", "doc.deleted"]);
}
