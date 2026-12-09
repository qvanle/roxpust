//! The block documents, on yrs (as proved in spike/yjs).
use crate::markdown::{Attrs, Delta, Op};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::Arc;
use yrs::types::{Delta as YDelta, text::YChange};
use yrs::updates::{decoder::Decode, encoder::Encode};
use yrs::{Any, Doc, In, OffsetKind, Options, Out, ReadTxn, StateVector, Text, TextRef, Transact, Update};

pub fn b64(b: &[u8]) -> String { STANDARD.encode(b) }
pub fn new_doc() -> (Doc, TextRef) {
    let doc = Doc::with_options(Options { offset_kind: OffsetKind::Utf16, ..Options::default() });
    let t = doc.get_or_insert_text("t");
    (doc, t)
}
pub fn apply(doc: &Doc, update: &Value) {
    let bytes = STANDARD.decode(update.as_str().expect("base64")).expect("base64");
    doc.transact_mut().apply_update(Update::decode_v1(&bytes).expect("update")).expect("apply");
}
pub fn load(stored: &Value) -> (Doc, TextRef) {
    let (doc, t) = new_doc();
    if !stored["state"].is_null() { apply(&doc, &stored["state"]); }
    for u in stored["updates"].as_array().into_iter().flatten() { apply(&doc, u); }
    (doc, t)
}
pub fn state(doc: &Doc) -> String { b64(&doc.transact().encode_state_as_update_v1(&StateVector::default())) }
pub fn sv(doc: &Doc) -> String { b64(&doc.transact().state_vector().encode_v1()) }

pub fn to_any(v: &Value) -> Any { Any::from_json(&v.to_string()).expect("any") }
fn from_any(a: &Any) -> Value { let mut s = String::new(); a.to_json(&mut s); serde_json::from_str(&s).expect("json") }
pub fn attrs(m: &Attrs) -> yrs::types::Attrs { m.iter().map(|(k, v)| (Arc::from(k.as_str()), to_any(v))).collect() }

pub fn delta_of(doc: &Doc, t: &TextRef) -> Delta {
    let txn = doc.transact();
    t.diff(&txn, YChange::identity).into_iter().map(|d| {
        let insert = match d.insert { Out::Any(a) => from_any(&a), other => panic!("unexpected content {other:?}") };
        let attributes = d.attributes.map(|a| a.iter().map(|(k, v)| (k.to_string(), from_any(v))).collect()).unwrap_or_default();
        Op { insert, attributes }
    }).collect()
}
pub fn from_delta(delta: &[Op]) -> (Doc, TextRef) {
    let (doc, t) = new_doc();
    if !delta.is_empty() {
        let ops: Vec<YDelta<In>> = delta.iter()
            .map(|op| YDelta::Inserted(In::Any(to_any(&op.insert)), (!op.attributes.is_empty()).then(|| Box::new(attrs(&op.attributes))))).collect();
        t.apply_delta(&mut doc.transact_mut(), ops);
    }
    (doc, t)
}
pub fn since(doc: &Doc, before: &StateVector) -> String { b64(&doc.transact().encode_state_as_update_v1(before)) }
