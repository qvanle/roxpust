//! Comment threads, anchors that follow their words, and the notices of mentions and replies (AC-2.4.6 to 2.4.10),
//! ported from the prototype.
mod common;
use axum::http::Method;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Duration;
use common::{Caller, World, expect};
use roxpust::blocks::compaction;
use roxpust::wiki::jobs;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Any, Assoc, Doc, IndexedSequence, OffsetKind, Options, ReadTxn, Text, TextRef, Transact, TransactionMut, Update};

const BASE: &str = "/api/v1/projects/alpha";

struct Person {
    id: Uuid,
    caller: Caller,
}

struct Talk {
    w: World,
    owner: Person,
    admin: Person,
    member: Person,
    guest: Person,
    doc: String,
    block: Uuid,
}

async fn person(w: &World, handle: &str) -> Person {
    let id = w.user(handle, false).await;
    Person {
        id,
        caller: w.browser(id).await,
    }
}

async fn talk(pool: PgPool) -> Talk {
    let w = World::new(pool, &[]);
    let owner = person(&w, "olive").await;
    let admin = person(&w, "adam").await;
    let member = person(&w, "mina").await;
    let guest = person(&w, "gus").await;
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(
        w.call(&owner.caller, Method::POST, "/api/v1/projects", body).await.status,
        201
    );
    for (handle, role) in [("adam", "admin"), ("mina", "member"), ("gus", "guest")] {
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&owner.caller, Method::POST, &format!("{BASE}/members"), body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    let body = json!({"root": "free", "title": "Notes", "markdown": "notes from weekly sync today\n"});
    let made = w.call(&member.caller, Method::POST, &format!("{BASE}/docs"), body).await;
    assert_eq!(made.status, 201, "{}", made.body);
    let doc = made.body["id"].as_str().unwrap().to_string();
    let block = sqlx::query_scalar("select id from blocks where owner_id = $1")
        .bind(Uuid::parse_str(&doc).unwrap())
        .fetch_one(&w.state.pool)
        .await
        .unwrap();
    Talk {
        w,
        owner,
        admin,
        member,
        guest,
        doc,
        block,
    }
}

impl Talk {
    fn threads(&self) -> String {
        format!("{BASE}/docs/{}/threads", self.doc)
    }

    async fn post(&self, who: &Person, path: &str, body: Value) -> common::Reply {
        self.w.call(&who.caller, Method::POST, path, body).await
    }

    /// A new thread, or a comment in one, checked against the contract.
    async fn said(&self, who: &Person, path: &str, body: Value) -> Value {
        let reply = self.post(who, path, body).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        common::assert_schema("CommentThread", &reply.body);
        reply.body
    }

    async fn list(&self, who: &Person) -> Vec<Value> {
        let reply = self.w.get(&who.caller, &self.threads()).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        common::assert_schema("CommentThreadList", &reply.body);
        reply.body["items"].as_array().unwrap().clone()
    }

    /// The block's text as a client holds it.
    async fn held(&self) -> (Doc, TextRef) {
        let (state, updates): (Vec<u8>, Vec<Vec<u8>>) = sqlx::query_as(
            "select ytext, array(select update from block_updates where block_id = $1 order by seq) from blocks where id = $1",
        )
        .bind(self.block)
        .fetch_one(&self.w.state.pool)
        .await
        .unwrap();
        let doc = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let text = doc.get_or_insert_text("t");
        for update in std::iter::once(state).chain(updates) {
            doc.transact_mut().apply_update(Update::decode_v1(&update).unwrap()).unwrap();
        }
        (doc, text)
    }

    async fn position(&self, index: u32) -> String {
        let (doc, text) = self.held().await;
        let txn = doc.transact();
        STANDARD.encode(text.sticky_index(&txn, index, Assoc::After).unwrap().encode_v1())
    }

    /// Someone types: the update, stored as the socket would store it.
    async fn edit(&self, change: impl FnOnce(&TextRef, &mut TransactionMut)) {
        let (doc, text) = self.held().await;
        let before = doc.transact().state_vector();
        change(&text, &mut doc.transact_mut());
        let update = doc.transact().encode_state_as_update_v1(&before);
        sqlx::query(
            "insert into block_updates (project_id, block_id, update, at)
             select project_id, id, $2, $3 from blocks where id = $1",
        )
        .bind(self.block)
        .bind(update)
        .bind(self.w.state.clock.now())
        .execute(&self.w.state.pool)
        .await
        .unwrap();
    }

    /// The kind and path of each notice, oldest first.
    async fn notices(&self, who: &Person) -> Vec<String> {
        sqlx::query_scalar(
            "select kind || ':' || coalesce(data->'data'->>'path', '') from notifications
             where user_id = $1 and kind in ('mention', 'reply') order by created_at, id",
        )
        .bind(who.id)
        .fetch_all(&self.w.state.pool)
        .await
        .unwrap()
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("select count(*) from {table}"))
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_guest_comments_a_member_replies_and_the_guest_resolves(pool: PgPool) {
    let t = talk(pool).await;
    let thread = t.said(&t.guest, &t.threads(), json!({"body": "Is this current?"})).await;
    assert_eq!(thread["state"], "open");
    assert!(thread.get("anchor").is_none());
    let one = format!("{}/{}", t.threads(), thread["id"].as_str().unwrap());
    let replied = t
        .said(&t.member, &format!("{one}/comments"), json!({"body": "Yes, as of today"}))
        .await;
    assert_eq!(replied["comments"].as_array().unwrap().len(), 2);
    assert_eq!(replied["comments"][1]["author"]["handle"], "mina");
    let resolved = t.post(&t.guest, &format!("{one}/resolve"), Value::Null).await;
    assert_eq!(resolved.status, 200, "{}", resolved.body);
    assert_eq!(resolved.body["state"], "resolved");
    assert_eq!(resolved.body["resolvedBy"]["handle"], "gus");
    // resolved threads are listed after the open ones
    t.w.state.clock.advance(Duration::seconds(1));
    t.said(&t.member, &t.threads(), json!({"body": "Another"})).await;
    let list = t.list(&t.guest).await;
    assert_eq!((&list[0]["state"], &list[1]["state"]), (&json!("open"), &json!("resolved")));
    let reopened = t.post(&t.guest, &format!("{one}/reopen"), Value::Null).await;
    assert_eq!(reopened.body["state"], "open");
    assert!(reopened.body.get("resolvedBy").is_none());

    // an outsider sees nothing
    let outsider = person(&t.w, "otto").await;
    assert_eq!(t.w.get(&outsider.caller, &t.threads()).await.status, 404);
    // an archived doc takes no comments
    let archive = format!("{BASE}/docs/{}/archive", t.doc);
    assert_eq!(t.post(&t.member, &archive, Value::Null).await.status, 200);
    let refused = t.post(&t.member, &t.threads(), json!({"body": "late"})).await;
    expect(&refused, 409, "doc.archived");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn an_anchor_follows_its_words_and_is_detached_when_they_are_deleted(pool: PgPool) {
    let t = talk(pool).await;
    let anchor = json!({"blockId": t.block, "start": t.position(11).await, "end": t.position(22).await});
    let body = json!({"anchor": anchor, "quote": "weekly sync", "body": "Move to Friday?"});
    let thread = t.said(&t.member, &t.threads(), body).await;
    assert_eq!(thread["state"], "open");
    assert_eq!(thread["quote"], "weekly sync");
    assert_eq!(thread["anchor"], anchor);
    t.edit(|text, txn| text.insert(txn, 0, "Our ")).await;
    t.edit(|text, txn| text.insert(txn, 32, " at ten")).await;
    assert_eq!(t.list(&t.member).await[0]["state"], "open");
    // "weekly sync" goes
    t.edit(|text, txn| text.remove_range(txn, 15, 11)).await;
    assert_eq!(t.list(&t.member).await[0]["state"], "detached");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn mentions_and_replies_notify_with_a_link_to_the_thread(pool: PgPool) {
    let t = talk(pool).await;
    let thread = t
        .said(
            &t.member,
            &t.threads(),
            json!({"body": "@adam can you check? (adam@adam.test)"}),
        )
        .await;
    let id = thread["id"].as_str().unwrap();
    let path = format!("/wiki/{}?thread={id}", t.doc);
    assert_eq!(t.notices(&t.admin).await, [format!("mention:{path}")]);
    assert!(t.notices(&t.member).await.is_empty());
    let bell = t.w.get(&t.admin.caller, "/api/v1/me/notifications").await.body;
    assert_eq!(bell["items"][0]["link"], format!("/alpha{path}"));

    // a reply tells the earlier participants, never the replier; a mention is not doubled with a reply
    let comments = format!("{}/{id}/comments", t.threads());
    t.w.state.clock.advance(Duration::seconds(1));
    t.said(&t.admin, &comments, json!({"body": "Done"})).await;
    assert_eq!(t.notices(&t.member).await, [format!("reply:{path}")]);
    t.w.state.clock.advance(Duration::seconds(1));
    let thanks = format!("Thanks @[Adam](user:{})", t.admin.id);
    t.said(&t.member, &comments, json!({"body": thanks})).await;
    assert_eq!(
        t.notices(&t.admin).await,
        [format!("mention:{path}"), format!("mention:{path}")]
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_mention_in_a_doc_notifies_once_and_goes_with_the_doc(pool: PgPool) {
    let t = talk(pool).await;
    // typed into the body: heard of once the block is quiet and compacted
    let mention = Any::from_json(&format!(
        r#"{{"mention": {{"kind": "user", "id": "{}", "label": "Gus"}}}}"#,
        t.guest.id
    ))
    .unwrap();
    t.edit(|text, txn| {
        text.insert_embed(txn, 0, mention);
    })
    .await;
    assert!(t.notices(&t.guest).await.is_empty());
    t.w.state.clock.advance(Duration::seconds(31));
    assert_eq!(compaction::run(t.w.state.clone()).await.unwrap(), 1);
    let path = format!("mention:/wiki/{}", t.doc);
    assert_eq!(t.notices(&t.guest).await, std::slice::from_ref(&path));
    // compacted again with the mention still there: nobody is told twice
    t.edit(|text, txn| text.insert(txn, 0, "Hi ")).await;
    t.w.state.clock.advance(Duration::seconds(31));
    compaction::run(t.w.state.clone()).await.unwrap();
    assert_eq!(t.notices(&t.guest).await, [path]);

    // a body given at create names people at once
    let body = json!({"root": "free", "title": "Plan", "markdown": format!("Ask @[Olive](user:{})\n", t.owner.id)});
    let made = t.post(&t.member, &format!("{BASE}/docs"), body).await;
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(t.notices(&t.owner).await.len(), 1);

    // erased with the doc: its threads, comments and mentions
    t.said(&t.member, &t.threads(), json!({"body": "@adam"})).await;
    assert_eq!(t.count("mentions").await, 3);
    let gone =
        t.w.call(
            &t.member.caller,
            Method::DELETE,
            &format!("{BASE}/docs/{}", t.doc),
            Value::Null,
        )
        .await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    t.w.state.clock.advance(Duration::days(8));
    assert_eq!(jobs::trash_purge(t.w.state.clone()).await.unwrap(), 1);
    assert_eq!(t.count("comment_threads").await, 0);
    assert_eq!(t.count("comments").await, 0);
    assert_eq!(t.count("mentions").await, 1);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn empty_comments_and_stale_anchors_are_refused(pool: PgPool) {
    let t = talk(pool).await;
    let empty = t.post(&t.member, &t.threads(), json!({"body": "   "})).await;
    expect(&empty, 422, "validation.required");
    let stale = json!({"anchor": {"blockId": Uuid::new_v4(), "start": "x", "end": "y"}, "body": "hm"});
    expect(&t.post(&t.member, &t.threads(), stale).await, 422, "comment.anchor");
    let thread = t.said(&t.member, &t.threads(), json!({"body": " x "})).await;
    assert_eq!(thread["comments"][0]["bodyMd"], "x");
    let unknown = format!("{}/{}/comments", t.threads(), Uuid::new_v4());
    assert_eq!(t.post(&t.member, &unknown, json!({"body": "x"})).await.status, 404);
}
