//! The live editing socket (AC-2.3, AC-2.4): real clients against a listening server, each with its own Yjs documents.
mod common;
use axum::http::Method;
use base64::{Engine, engine::general_purpose::STANDARD};
use common::{Caller, World};
use futures_util::{SinkExt, StreamExt};
use roxpust::blocks::{self, Owner};
use roxpust::platform::hub;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use uuid::Uuid;
use yrs::updates::{decoder::Decode, encoder::Encode};
use yrs::{Assoc, Doc, GetString, IndexedSequence, OffsetKind, Options, ReadTxn, StateVector, Text, TextRef, Transact, Update};

/// A block's text as an editor holds it.
struct Held {
    doc: Doc,
    text: TextRef,
}

impl Held {
    fn new() -> Held {
        let doc = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let text = doc.get_or_insert_text("t");
        Held { doc, text }
    }

    fn of(state: &Value) -> Held {
        let held = Held::new();
        held.apply(&unb64(state));
        held
    }

    fn apply(&self, update: &[u8]) {
        let update = Update::decode_v1(update).unwrap();
        self.doc.transact_mut().apply_update(update).unwrap();
    }

    fn read(&self) -> String {
        self.text.get_string(&self.doc.transact())
    }

    /// Types, and returns the update to send.
    fn type_at(&self, at: u32, words: &str) -> Vec<u8> {
        let before = self.doc.transact().state_vector();
        self.text.insert(&mut self.doc.transact_mut(), at, words);
        self.doc.transact().encode_state_as_update_v1(&before)
    }

    fn state(&self) -> String {
        STANDARD.encode(self.doc.transact().encode_state_as_update_v1(&StateVector::default()))
    }

    fn vector(&self) -> String {
        STANDARD.encode(self.doc.transact().state_vector().encode_v1())
    }

    fn position(&self, at: u32) -> String {
        let txn = self.doc.transact();
        STANDARD.encode(self.text.sticky_index(&txn, at, Assoc::After).unwrap().encode_v1())
    }
}

fn unb64(value: &Value) -> Vec<u8> {
    STANDARD.decode(value.as_str().unwrap()).unwrap()
}

struct Editor {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Editor {
    async fn send(&mut self, message: Value) {
        self.socket.send(Message::text(message.to_string())).await.unwrap();
    }

    async fn typed(&mut self, block: &str, update: &[u8]) {
        let frame = [Uuid::parse_str(block).unwrap().as_bytes().as_slice(), update].concat();
        self.socket.send(Message::binary(frame)).await.unwrap();
    }

    async fn next(&mut self) -> Message {
        tokio::time::timeout(Duration::from_secs(5), self.socket.next())
            .await
            .expect("a message within 5 seconds")
            .expect("an open socket")
            .unwrap()
    }

    /// The next JSON message of this type; cursor messages in between are passed over unless asked for.
    async fn json(&mut self, kind: &str) -> Value {
        loop {
            let message = self.next().await;
            let Message::Text(text) = message else {
                panic!("wanted {kind}, got {message:?}");
            };
            let value: Value = serde_json::from_str(&text).unwrap();
            if value["type"] == kind {
                return value;
            }
            assert_eq!(value["type"], "presence", "wanted {kind}, got {value}");
        }
    }

    /// The next text update: the block and the bytes.
    async fn update(&mut self) -> (String, Vec<u8>) {
        match self.next().await {
            Message::Binary(frame) => (Uuid::from_slice(&frame[..16]).unwrap().to_string(), frame[16..].to_vec()),
            other => panic!("wanted a text update, got {other:?}"),
        }
    }

    /// Waits until the server has handled everything sent before.
    async fn settle(&mut self) {
        self.send(json!({"type": "ping"})).await;
        self.json("pong").await;
    }

    async fn hello(&mut self, held: Value) -> Value {
        self.send(json!({"type": "hello", "blocks": held})).await;
        self.json("snapshot").await
    }

    /// A structure message; its effect.
    async fn change(&mut self, mut message: Value) -> Value {
        message["cid"] = "c1".into();
        self.send(message).await;
        let ack = self.json("ack").await;
        assert_eq!(ack["cid"], "c1");
        ack["effect"].clone()
    }

    async fn refused(&mut self, mut message: Value) -> Value {
        message["cid"] = "c2".into();
        self.send(message).await;
        self.json("reject").await
    }
}

/// One instance of the app, listening on a port and to the database.
async fn instance(pool: &PgPool) -> (World, SocketAddr) {
    let w = World::new(pool.clone(), &[]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = w.app.clone().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut listening = w.state.hub.listening();
    tokio::spawn(hub::listen(w.state.clone()));
    listening.wait_for(|n| *n > 0).await.unwrap();
    (w, address)
}

/// `doc` is a doc's id, or a whole target such as `story=ALPHA-1`.
async fn connect(address: SocketAddr, who: &Caller, doc: &str, origin: Option<&str>) -> Result<Editor, Error> {
    let target = if doc.contains('=') {
        doc.to_string()
    } else {
        format!("doc={doc}")
    };
    let url = format!("ws://{address}/pma/api/v1/sync?project=alpha&{target}");
    let mut request = url.into_client_request()?;
    if let Some(cookie) = &who.cookie {
        request.headers_mut().insert("cookie", cookie.parse().unwrap());
    }
    if let Some(origin) = origin {
        request.headers_mut().insert("origin", origin.parse().unwrap());
    }
    let (socket, _) = connect_async(request).await?;
    Ok(Editor { socket })
}

/// An editor past its "ready".
async fn open(address: SocketAddr, who: &Caller, doc: &str) -> Editor {
    let mut editor = connect(address, who, doc, Some("http://localhost:8080")).await.unwrap();
    editor.json("ready").await;
    editor
}

struct Scene {
    w: World,
    address: SocketAddr,
    olive: Caller,
    mina: Caller,
    gus: Caller,
}

async fn scene(pool: &PgPool) -> Scene {
    let (w, address) = instance(pool).await;
    let mut people = Vec::new();
    for handle in ["olive", "mina", "gus"] {
        let id = w.user(handle, false).await;
        people.push(w.browser(id).await);
    }
    let [olive, mina, gus]: [Caller; 3] = people.try_into().ok().unwrap();
    let body = json!({"name": "Alpha", "key": "alpha"});
    assert_eq!(w.call(&olive, Method::POST, "/api/v1/projects", body).await.status, 201);
    for (handle, role) in [("mina", "member"), ("gus", "guest")] {
        let body = json!({"handle": handle, "role": role});
        let added = w.call(&olive, Method::POST, "/api/v1/projects/alpha/members", body).await;
        assert_eq!(added.status, 201, "{}", added.body);
    }
    Scene {
        w,
        address,
        olive,
        mina,
        gus,
    }
}

impl Scene {
    async fn doc(&self, markdown: &str) -> String {
        let body = json!({"root": "free", "title": "Notes", "markdown": markdown});
        let made = self
            .w
            .call(&self.mina, Method::POST, "/api/v1/projects/alpha/docs", body)
            .await;
        assert_eq!(made.status, 201, "{}", made.body);
        made.body["id"].as_str().unwrap().to_string()
    }

    async fn markdown(&self, doc: &str) -> String {
        let project: Uuid = sqlx::query_scalar("select project_id from docs where id = $1")
            .bind(Uuid::parse_str(doc).unwrap())
            .fetch_one(&self.w.state.pool)
            .await
            .unwrap();
        let owner = Owner::doc(project, "alpha", Uuid::parse_str(doc).unwrap());
        let mut db = self.w.state.pool.acquire().await.unwrap();
        blocks::markdown_of(&mut db, &owner).await.unwrap()
    }
}

/// The ids in a snapshot, in the order of their sort keys, with each block's text.
fn loaded(snapshot: &Value) -> Vec<(String, Value, Held)> {
    let mut metas = snapshot["blocks"].as_array().unwrap().clone();
    metas.sort_by_key(|m| m["sortKey"].as_str().unwrap().to_string());
    metas
        .into_iter()
        .map(|meta| {
            let id = meta["id"].as_str().unwrap().to_string();
            let held = Held::of(&snapshot["states"][&id]);
            (id, meta, held)
        })
        .collect()
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn two_editors_converge_and_a_late_one_gets_everything(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("Hello world\n").await;
    let mut one = open(s.address, &s.mina, &doc).await;
    let mut two = open(s.address, &s.olive, &doc).await;
    let (id, _, first) = loaded(&one.hello(json!([])).await).remove(0);
    let (_, _, second) = loaded(&two.hello(json!([])).await).remove(0);
    assert_eq!(first.read(), "Hello world");

    // both type before seeing the other
    let from_one = first.type_at(11, " 😀");
    let from_two = second.type_at(0, "Oh. ");
    one.typed(&id, &from_one).await;
    two.typed(&id, &from_two).await;
    // each gets only the other's update, never its own
    first.apply(&one.update().await.1);
    second.apply(&two.update().await.1);
    assert_eq!(first.read(), "Oh. Hello world 😀");
    assert_eq!(second.read(), first.read());
    one.settle().await;
    two.settle().await;
    assert_eq!(s.markdown(&doc).await, "Oh. Hello world 😀\n");

    let mut late = open(s.address, &s.olive, &doc).await;
    let snapshot = late.hello(json!([])).await;
    let (_, meta, third) = loaded(&snapshot).remove(0);
    assert_eq!(third.read(), first.read());
    // an editor that already holds it all is sent nothing again
    let again = late
        .hello(json!([{"id": id, "version": meta["version"], "sv": third.vector()}]))
        .await;
    assert_eq!(again["blocks"], json!([]));
    assert_eq!(again["states"], json!({}));
    assert_eq!(again["svs"][&id], snapshot["svs"][&id]);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn structure_changes_are_versioned_and_reach_the_others(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("First second\n").await;
    let mut one = open(s.address, &s.mina, &doc).await;
    let mut two = open(s.address, &s.olive, &doc).await;
    let (id, meta, text) = loaded(&one.hello(json!([])).await).remove(0);

    // Enter in the middle
    let tail = Uuid::new_v4().to_string();
    let split = one
        .change(json!({"type": "split", "id": id, "version": meta["version"], "newId": tail, "at": text.position(6)}))
        .await;
    assert_eq!(split["op"], "split");
    assert_eq!(two.json("op").await["effect"], split);
    assert_eq!(s.markdown(&doc).await, "First \n\nsecond\n");
    text.apply(&unb64(&split["updates"][0]["update"]));
    assert_eq!(text.read(), "First ");
    let second = Held::of(&split["states"][&tail]);
    // the same message again after a lost answer changes nothing
    let repeat = one
        .change(json!({"type": "split", "id": id, "version": meta["version"], "newId": tail, "at": ""}))
        .await;
    assert_eq!(repeat["blocks"][0]["id"], tail.as_str());

    // an old version is refused, with the block as it is
    let refused = two
        .refused(json!({"type": "attrs", "id": id, "version": meta["version"], "patch": {"type": "heading"}}))
        .await;
    assert_eq!(refused["code"], "version.conflict");
    assert_eq!(refused["cid"], "c2");
    let current = refused["current"][0]["version"].clone();
    let patched = two
        .change(json!({"type": "attrs", "id": id, "version": current, "patch": {"type": "heading", "level": 2}}))
        .await;
    assert_eq!(patched["blocks"][0]["attrs"]["level"], 2);
    one.json("op").await;
    assert_eq!(s.markdown(&doc).await, "## First \n\nsecond\n");

    // Backspace at the start, and typing that was still on its way into the block that went
    let late = second.type_at(6, " thoughts");
    let joined = one
        .change(json!({"type": "join", "id": tail, "version": 0, "intoId": id,
            "intoVersion": patched["blocks"][0]["version"]}))
        .await;
    two.json("op").await;
    assert_eq!(joined["blocks"][1]["mergedInto"], id.as_str());
    two.typed(&tail, &late).await;
    let gone = two.json("gone").await;
    assert_eq!(gone["mergedInto"], id.as_str());
    // the words reach everyone in the block that took them, their own writer included
    assert_eq!(one.update().await.0, id);
    assert_eq!(two.update().await.0, id);
    assert_eq!(s.markdown(&doc).await, "## First second thoughts\n");

    // a delete does not take text its sender has not seen
    let new = Uuid::new_v4().to_string();
    let theirs = Held::new();
    theirs.type_at(0, "Draft");
    let inserted = one
        .change(json!({"type": "insert", "id": new, "afterId": id, "blockType": "bullet", "text": theirs.state()}))
        .await;
    two.json("op").await;
    let seen = theirs.vector();
    two.typed(&new, &theirs.type_at(5, " two")).await;
    one.update().await;
    let stale = one
        .refused(json!({"type": "delete", "id": new, "version": 0, "sv": seen}))
        .await;
    assert_eq!(stale["code"], "version.conflict");
    one.change(json!({"type": "delete", "id": new, "version": 0, "sv": theirs.vector()}))
        .await;
    two.json("op").await;
    assert!(!s.markdown(&doc).await.contains("Draft"));
    let back = one.change(json!({"type": "restore", "id": new})).await;
    two.json("op").await;
    assert_eq!(Held::of(&back["states"][&new]).read(), "Draft two");
    assert_eq!(inserted["blocks"][0]["type"], "bullet");
    assert_eq!(s.markdown(&doc).await, "## First second thoughts\n\n- Draft two\n");

    // a block cannot go under itself, and junk is refused
    let cycle = one
        .refused(json!({"type": "move", "id": new, "parentId": new, "version": 2}))
        .await;
    assert_eq!(cycle["code"], "cycle");
    let kind = one
        .refused(json!({"type": "insert", "id": Uuid::new_v4(), "blockType": "script"}))
        .await;
    assert_eq!(kind["code"], "invalid");
    one.typed(&new, &[9, 9, 9]).await;
    assert_eq!(one.json("reject").await["code"], "invalid");
    one.send(json!({"type": "shout", "cid": "c3"})).await;
    assert_eq!(one.json("reject").await["code"], "unknown");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn cursors_are_passed_on_and_leave_with_their_editor(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("Here\n").await;
    let mut one = open(s.address, &s.mina, &doc).await;
    let mut two = open(s.address, &s.olive, &doc).await;
    one.send(json!({"type": "presence", "at": {"anchor": 1}, "handle": "someone else"}))
        .await;
    let seen = two.json("presence").await;
    assert_eq!(seen["handle"], "mina");
    assert_eq!(seen["at"], json!({"anchor": 1}));
    // never echoed to its sender
    one.settle().await;
    one.socket.close(None).await.unwrap();
    let left = two.json("presence").await;
    assert_eq!(
        (left["gone"].clone(), left["origin"].clone()),
        (json!(true), seen["origin"].clone())
    );
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn editors_on_two_instances_see_each_other(pool: PgPool) {
    let s = scene(&pool).await;
    let (_second, address) = instance(&pool).await;
    let doc = s.doc("Shared\n").await;
    let mut one = open(s.address, &s.mina, &doc).await;
    let mut two = open(address, &s.olive, &doc).await;
    let (id, _, text) = loaded(&one.hello(json!([])).await).remove(0);
    one.typed(&id, &text.type_at(6, " text")).await;
    assert_eq!(two.update().await.0, id);
    two.send(json!({"type": "presence"})).await;
    assert_eq!(one.json("presence").await["handle"], "olive");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn only_those_who_may_edit_change_a_doc(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("Read me\n").await;

    let nobody = connect(s.address, &Caller::default(), &doc, None).await;
    assert!(matches!(nobody, Err(Error::Http(r)) if r.status() == 401));
    let elsewhere = connect(s.address, &s.mina, &doc, Some("https://elsewhere.test")).await;
    assert!(matches!(elsewhere, Err(Error::Http(r)) if r.status() == 403));
    let outsider = s.w.user("oscar", false).await;
    let outsider = s.w.browser(outsider).await;
    let mut refused = connect(s.address, &outsider, &doc, None).await.unwrap();
    assert_eq!(refused.json("error").await["code"], "owner.gone");
    assert!(matches!(refused.next().await, Message::Close(_)));

    let mut guest = connect(s.address, &s.gus, &doc, None).await.unwrap();
    assert_eq!(guest.json("ready").await["canEdit"], false);
    let (id, _, text) = loaded(&guest.hello(json!([])).await).remove(0);
    guest.typed(&id, &text.type_at(0, "x")).await;
    assert_eq!(guest.json("error").await["code"], "role.forbidden");
    let insert = guest.refused(json!({"type": "insert", "id": Uuid::new_v4()})).await;
    assert_eq!(insert["code"], "role.forbidden");
    assert_eq!(s.markdown(&doc).await, "Read me\n");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn typing_returns_a_ratified_doc_to_draft_and_is_folded_later(pool: PgPool) {
    let s = scene(&pool).await;
    let gate = sqlx::query_scalar::<_, Uuid>("select id from users where handle = 'olive'")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    let set =
        s.w.call(
            &s.olive,
            Method::PUT,
            "/api/v1/projects/alpha/gates/0",
            json!({"ownerUserId": gate}),
        )
        .await;
    assert_eq!(set.status, 200, "{}", set.body);
    let body = json!({"root": "chain", "title": "Reliability", "markdown": "Why\n"});
    let made = s.w.call(&s.mina, Method::POST, "/api/v1/projects/alpha/docs", body).await;
    let doc = made.body["id"].as_str().unwrap().to_string();
    let path = format!("/api/v1/projects/alpha/docs/{doc}");
    let ratified = s.w.call(&s.olive, Method::POST, &format!("{path}/ratify"), Value::Null).await;
    assert_eq!(ratified.body["status"], "ratified", "{}", ratified.body);

    let mut one = open(s.address, &s.mina, &doc).await;
    let (id, _, text) = loaded(&one.hello(json!([])).await).remove(0);
    one.typed(&id, &text.type_at(3, " not")).await;
    one.settle().await;
    let after = s.w.get(&s.mina, &path).await.body;
    assert_eq!(after["status"], "draft");
    assert_eq!(after["draftedBy"]["handle"], "mina");
    assert_eq!(after["lastEditor"]["handle"], "mina");

    // not folded while it is being typed in, folded once quiet
    assert_eq!(blocks::compaction::run(s.w.state.clone()).await.unwrap(), 0);
    sqlx::query("update block_updates set at = at - interval '1 minute'")
        .execute(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(blocks::compaction::run(s.w.state.clone()).await.unwrap(), 1);
    let left: i64 = sqlx::query_scalar("select count(*) from block_updates")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let plain: String = sqlx::query_scalar("select plain_text from blocks where id = $1")
        .bind(Uuid::parse_str(&id).unwrap())
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(plain, "Why not");
    assert_eq!(s.markdown(&doc).await, "Why not\n");

    // block changes stay out of the project's event stream
    let streamed = hub::replay_project(
        &s.w.state.pool,
        sqlx::query_scalar("select project_id from docs where id = $1")
            .bind(Uuid::parse_str(&doc).unwrap())
            .fetch_one(&s.w.state.pool)
            .await
            .unwrap(),
        0,
    )
    .await
    .unwrap();
    assert!(streamed.iter().all(|e| e.topic != "blocks"));
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn erasing_a_doc_erases_its_blocks(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("Gone soon\n\n- and this\n").await;
    let path = format!("/api/v1/projects/alpha/docs/{doc}");
    assert_eq!(s.w.call(&s.olive, Method::DELETE, &path, Value::Null).await.status, 204);
    let emptied =
        s.w.call(&s.olive, Method::DELETE, "/api/v1/projects/alpha/trash", Value::Null)
            .await;
    assert_eq!(emptied.status, 204, "{}", emptied.body);
    let left: i64 = sqlx::query_scalar("select count(*) from blocks")
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_restore_tells_open_editors_to_load_again(pool: PgPool) {
    let s = scene(&pool).await;
    let doc = s.doc("As it was\n").await;
    let versions = format!("/api/v1/projects/alpha/docs/{doc}/versions");
    let saved = s.w.call(&s.mina, Method::POST, &versions, json!({"name": "Then"})).await;
    assert_eq!(saved.status, 201, "{}", saved.body);
    let mut one = open(s.address, &s.olive, &doc).await;
    let (id, _, text) = loaded(&one.hello(json!([])).await).remove(0);
    one.typed(&id, &text.type_at(9, " before")).await;
    one.settle().await;

    let restore = format!("{versions}/{}/restore", saved.body["id"].as_str().unwrap());
    let done = s.w.call(&s.mina, Method::POST, &restore, Value::Null).await;
    assert_eq!(done.status, 200, "{}", done.body);
    one.json("reset").await;
    let blocks = loaded(&one.hello(json!([])).await);
    let live: Vec<_> = blocks.iter().filter(|(_, meta, _)| meta["deleted"] != true).collect();
    assert_eq!(live.len(), 1);
    assert_ne!(live[0].0, id);
    assert_eq!(live[0].2.read(), "As it was");
}

#[sqlx::test]
#[ignore = "needs Postgres"]
async fn a_storys_description_is_co_edited_and_stamps_the_story(pool: PgPool) {
    let s = scene(&pool).await;
    let made =
        s.w.call(
            &s.mina,
            Method::POST,
            "/api/v1/projects/alpha/stories",
            json!({"title": "Shared", "description": "Draft it\n"}),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let story = Uuid::parse_str(made.body["id"].as_str().unwrap()).unwrap();

    let mut guest = connect(s.address, &s.gus, "story=ALPHA-1", None).await.unwrap();
    let ready = guest.json("ready").await;
    assert_eq!(
        (ready["canEdit"].as_bool(), ready["title"].as_str()),
        (Some(false), Some("ALPHA-1: Shared"))
    );
    let mut one = open(s.address, &s.mina, "story=ALPHA-1").await;
    let (id, _, text) = loaded(&one.hello(json!([])).await).remove(0);
    assert_eq!(text.read(), "Draft it");
    one.typed(&id, &text.type_at(8, " together")).await;
    one.settle().await;
    let project: Uuid = sqlx::query_scalar("select project_id from stories where id = $1")
        .bind(story)
        .fetch_one(&s.w.state.pool)
        .await
        .unwrap();
    let owner = Owner::story(project, "alpha", story);
    let mut db = s.w.state.pool.acquire().await.unwrap();
    assert_eq!(blocks::markdown_of(&mut db, &owner).await.unwrap(), "Draft it together\n");
    // typing stamps the story but leaves the version that field edits quote
    let (version, by): (i64, Option<String>) = sqlx::query_as(
        "select s.version, u.handle::text from stories s left join users u on u.id = s.updated_by where s.id = $1",
    )
    .bind(story)
    .fetch_one(&s.w.state.pool)
    .await
    .unwrap();
    assert_eq!((version, by.as_deref()), (0, Some("mina")));

    let mut nothing = connect(s.address, &s.mina, "story=ALPHA-9", None).await.unwrap();
    assert_eq!(nothing.json("error").await["code"], "owner.gone");
}
