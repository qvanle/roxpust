//! Repeats roxpro's server-side Yjs operations (helper/src/yops.ts) with yrs. Reads cases, writes answers.
use std::{cell::RefCell, collections::HashMap, io::Read, rc::Rc, sync::Arc};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use yrs::types::{text::YChange, Attrs, Delta};
use yrs::updates::{decoder::Decode, encoder::Encode};
use yrs::{Any, Assoc, Doc, In, IndexedSequence, Observable, OffsetKind, Options, Out, ReadTxn, StateVector, StickyIndex, Text, TextRef, Transact, Update};

fn b64(b: &[u8]) -> String { STANDARD.encode(b) }
fn unb64(v: &Value) -> Vec<u8> { STANDARD.decode(v.as_str().expect("base64")).expect("base64") }

fn new_doc() -> (Doc, TextRef) {
    // UTF-16 offsets, as in the browser; the yrs default counts bytes
    let doc = Doc::with_options(Options { offset_kind: OffsetKind::Utf16, ..Options::default() });
    let t = doc.get_or_insert_text("t");
    (doc, t)
}
fn apply(doc: &Doc, u: &Value) {
    doc.transact_mut().apply_update(Update::decode_v1(&unb64(u)).expect("update")).expect("apply");
}
fn load(s: &Value) -> (Doc, TextRef) {
    let (doc, t) = new_doc();
    if !s["state"].is_null() { apply(&doc, &s["state"]); }
    for u in s["updates"].as_array().into_iter().flatten() { apply(&doc, u); }
    (doc, t)
}
fn state(doc: &Doc) -> String { b64(&doc.transact().encode_state_as_update_v1(&StateVector::default())) }
fn sv(doc: &Doc) -> StateVector { doc.transact().state_vector() }
fn since(doc: &Doc, v: &StateVector) -> String { b64(&doc.transact().encode_state_as_update_v1(v)) }

fn to_any(v: &Value) -> Any { Any::from_json(&v.to_string()).expect("any") }
fn from_any(a: &Any) -> Value { let mut s = String::new(); a.to_json(&mut s); serde_json::from_str(&s).expect("json") }
fn attrs(v: &Value) -> Attrs { v.as_object().into_iter().flatten().map(|(k, v)| (Arc::from(k.as_str()), to_any(v))).collect() }

fn delta_of(doc: &Doc, t: &TextRef) -> Vec<Value> {
    let txn = doc.transact();
    t.diff(&txn, YChange::identity).into_iter().map(|d| {
        let insert = match d.insert { Out::Any(a) => from_any(&a), other => panic!("unexpected content {other:?}") };
        let mut op = Map::from_iter([("insert".into(), insert)]);
        if let Some(a) = d.attributes {
            let m: Map<String, Value> = a.iter().map(|(k, v)| (k.to_string(), from_any(v))).collect();
            if !m.is_empty() { op.insert("attributes".into(), Value::Object(m)); }
        }
        Value::Object(op)
    }).collect()
}
fn plain(delta: &[Value]) -> String {
    delta.iter().map(|op| match op["insert"].as_str() { Some(s) => s.into(), None => format!("@{}", op["insert"]["mention"]["label"].as_str().unwrap_or("")) }).collect()
}
fn ops(delta: &Value) -> Vec<Delta<In>> {
    delta.as_array().expect("delta").iter().map(|op| {
        let a = op.get("attributes").filter(|a| !a.is_null()).map(|a| Box::new(attrs(a)));
        if let Some(i) = op.get("insert") { Delta::Inserted(In::Any(to_any(i)), a) }
        else if let Some(n) = op.get("retain") { Delta::Retain(n.as_u64().unwrap() as u32, a) }
        else { Delta::Deleted(op["delete"].as_u64().unwrap() as u32) }
    }).collect()
}
fn from_delta(delta: &Value) -> (Doc, TextRef) {
    let (doc, t) = new_doc();
    if !delta.as_array().unwrap().is_empty() { t.apply_delta(&mut doc.transact_mut(), ops(delta)); }
    (doc, t)
}
fn len(doc: &Doc, t: &TextRef) -> u32 { t.len(&doc.transact()) }
fn absolute(doc: &Doc, t: &TextRef, rel: &Value, fallback: Option<u32>) -> Option<u32> {
    if rel.is_null() { return fallback; }
    let pos = StickyIndex::decode_v1(&unb64(rel)).expect("relative position");
    let txn = doc.transact();
    let branch: &yrs::branch::Branch = t.as_ref();
    match pos.get_offset(&txn) { Some(o) if std::ptr::eq(&*o.branch, branch) => Some(o.index), _ => fallback }
}
fn rel(doc: &Doc, t: &TextRef, i: u32, assoc: Assoc) -> String {
    let txn = doc.transact();
    b64(&t.sticky_index(&txn, i, assoc).expect("position").encode_v1())
}
fn insert(doc_txn: &mut yrs::TransactionMut, t: &TextRef, i: u32, op: &Value) -> u32 {
    let a = attrs(op.get("attributes").unwrap_or(&Value::Null));
    match op["insert"].as_str() {
        Some(s) => { t.insert_with_attributes(doc_txn, i, s, a); s.encode_utf16().count() as u32 }
        None => { t.insert_embed_with_attributes(doc_txn, i, to_any(&op["insert"]), a); 1 }
    }
}
fn slice(delta: &[Value], from: u32, to: u32) -> Vec<Value> {
    let (mut out, mut i) = (Vec::new(), 0u32);
    for op in delta {
        let units: Option<Vec<u16>> = op["insert"].as_str().map(|s| s.encode_utf16().collect());
        let n = units.as_ref().map_or(1, |u| u.len() as u32);
        let (a, b) = (from.max(i), to.min(i + n));
        if a < b {
            let mut op = op.clone();
            if let Some(u) = units { op["insert"] = json!(String::from_utf16_lossy(&u[(a - i) as usize..(b - i) as usize])); }
            out.push(op);
        }
        i += n;
    }
    out
}

fn run(op: &str, x: &Value) -> Value {
    match op {
        "compact" => { let (d, t) = load(&x["stored"]); let delta = delta_of(&d, &t); json!({"state": state(&d), "plain": plain(&delta), "delta": delta}) }
        "sync" => {
            let (d, _) = load(&x["stored"]);
            let v = if x["sv"].is_null() { StateVector::default() } else { StateVector::decode_v1(&unb64(&x["sv"])).unwrap() };
            json!({"diff": since(&d, &v), "sv": b64(&sv(&d).encode_v1())})
        }
        "stale" => {
            let (d, _) = load(&x["stored"]);
            let seen = StateVector::decode_v1(&unb64(&x["sv"])).unwrap();
            json!({"stale": sv(&d).iter().any(|(c, k)| seen.get(c) < *k)})
        }
        "apply" => {
            let (d, t) = load(&x["stored"]);
            let before = sv(&d);
            apply(&d, &x["update"]);
            json!({"changed": before != sv(&d), "plain": plain(&delta_of(&d, &t))})
        }
        "init" => { let (d, _) = from_delta(&x["delta"]); json!({"state": state(&d), "plain": plain(x["delta"].as_array().unwrap())}) }
        "relpos" => { let (d, t) = load(&x["stored"]); json!({"rel": rel(&d, &t, x["index"].as_u64().unwrap() as u32, Assoc::After)}) }
        "edit" => {
            let (d, t) = load(&x["stored"]);
            let before = sv(&d);
            t.apply_delta(&mut d.transact_mut(), ops(&x["delta"]));
            json!({"update": since(&d, &before), "plain": plain(&delta_of(&d, &t)), "sv": b64(&sv(&d).encode_v1())})
        }
        "spans" => {
            let docs: HashMap<&str, (Doc, TextRef)> = x["blocks"].as_array().unwrap().iter().map(|b| (b["id"].as_str().unwrap(), load(b))).collect();
            let spans: Vec<Value> = x["anchors"].as_array().unwrap().iter().map(|a| {
                let (d, t) = &docs[a["blockId"].as_str().unwrap()];
                match (absolute(d, t, &a["start"], None), absolute(d, t, &a["end"], None)) {
                    (Some(s), Some(e)) if e > s => json!({"id": a["id"], "start": s, "end": e, "text": plain(&slice(&delta_of(d, t), s, e))}),
                    _ => json!({"id": a["id"], "start": null, "end": null, "text": null}),
                }
            }).collect();
            json!({"spans": spans})
        }
        "split" => {
            let (d, t) = load(&x["stored"]);
            let n = len(&d, &t);
            let pos = absolute(&d, &t, &x["at"], Some(n)).unwrap().min(n);
            let tail = Value::Array(slice(&delta_of(&d, &t), pos, n));
            let before = sv(&d);
            t.remove_range(&mut d.transact_mut(), pos, n - pos);
            let (fresh, _) = from_delta(&tail);
            json!({"update": since(&d, &before), "state": state(&fresh), "plain": plain(&delta_of(&d, &t)), "newPlain": plain(tail.as_array().unwrap())})
        }
        "join" => {
            let (d, t) = load(&x["into"]);
            let start = len(&d, &t);
            let (fd, ft) = load(&x["from"]);
            let moved = delta_of(&fd, &ft);
            let before = sv(&d);
            { let mut txn = d.transact_mut(); let mut i = start; for op in &moved { i += insert(&mut txn, &t, i, op); } }
            let merged = rel(&d, &t, start, if moved.is_empty() { Assoc::Before } else { Assoc::After });
            json!({"update": since(&d, &before), "mergedPos": merged, "plain": plain(&delta_of(&d, &t))})
        }
        "lateJoin" => {
            let (fd, ft) = load(&x["from"]);
            let seen: Rc<RefCell<Vec<Delta<Out>>>> = Rc::default();
            let sink = seen.clone();
            ft.observe("late", move |txn: &yrs::TransactionMut, e: &yrs::types::text::TextEvent| *sink.borrow_mut() = e.delta(txn).to_vec());
            apply(&fd, &x["late"]);
            let (d, t) = load(&x["into"]);
            let n = len(&d, &t);
            let base = absolute(&d, &t, &x["mergedPos"], Some(n)).unwrap();
            let before = sv(&d);
            {
                let mut txn = d.transact_mut();
                let mut i = base;
                for op in seen.borrow().iter() {
                    match op {
                        Delta::Retain(k, _) => i += k,
                        Delta::Inserted(Out::Any(v), a) => {
                            let mut o = json!({"insert": from_any(v)});
                            if let Some(a) = a { o["attributes"] = Value::Object(a.iter().map(|(k, v)| (k.to_string(), from_any(v))).collect()); }
                            let at = i.min(t.len(&txn));
                            i += insert(&mut txn, &t, at, &o);
                        }
                        Delta::Inserted(other, _) => panic!("unexpected content {other:?}"),
                        Delta::Deleted(k) => { let l = t.len(&txn); let at = i.min(l); t.remove_range(&mut txn, at, (*k).min(l.saturating_sub(i))); }
                    }
                }
            }
            json!({"update": since(&d, &before), "plain": plain(&delta_of(&d, &t))})
        }
        other => panic!("unknown op {other}"),
    }
}

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&input).unwrap();
    std::panic::set_hook(Box::new(|_| {}));
    let out: Vec<Value> = cases.iter().map(|c| {
        std::panic::catch_unwind(|| run(c["op"].as_str().unwrap(), &c["input"])).unwrap_or_else(|e| {
            let m = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            json!({"panic": m})
        })
    }).collect();
    println!("{}", serde_json::to_string(&out).unwrap());
}
