//! What the server does with a block's text: each block is a small Yjs document with one text, `t`. Offsets count
//! UTF-16 units, as in the browser. Updates and state vectors are Yjs v1 bytes.
use super::markdown::{Attrs, Delta, Op, plain_text};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use yrs::types::Delta as YDelta;
use yrs::types::text::{TextEvent, YChange};
use yrs::updates::{decoder::Decode, encoder::Encode};
use yrs::{
    Any, Assoc, Doc, In, IndexedSequence, Observable, OffsetKind, Options, Out, ReadTxn, StateVector, StickyIndex, Text, TextRef,
    Transact, TransactionMut, Update,
};

/// Bytes a client sent that are not what they claim to be.
#[derive(Debug)]
pub struct Bad;

/// A block's text as stored: the compacted state, then the updates not yet folded into it.
#[derive(Clone, Debug, Default)]
pub struct Stored {
    pub state: Option<Vec<u8>>,
    pub updates: Vec<Vec<u8>>,
}

impl Stored {
    pub fn is_empty(&self) -> bool {
        self.state.is_none() && self.updates.is_empty()
    }
}

pub struct Body {
    doc: Doc,
    text: TextRef,
}

/// One change to a text, at a position in UTF-16 units. A mark set to null is taken off.
pub enum Change {
    Format { at: u32, len: u32, marks: Attrs },
    Delete { at: u32, len: u32 },
    Insert { at: u32, ops: Delta },
}

/// Whether the bytes parse as an update; anything else is refused before it is stored.
pub fn check(update: &[u8]) -> Result<(), Bad> {
    Update::decode_v1(update).map(drop).map_err(|_| Bad)
}

impl Body {
    fn empty() -> Body {
        let doc = Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        });
        let text = doc.get_or_insert_text("t");
        Body { doc, text }
    }

    pub fn load(stored: &Stored) -> Result<Body, Bad> {
        let body = Body::empty();
        for update in stored.state.iter().chain(&stored.updates) {
            body.apply(update)?;
        }
        Ok(body)
    }

    pub fn from_delta(delta: &[Op]) -> Body {
        let body = Body::empty();
        if !delta.is_empty() {
            let ops: Vec<YDelta<In>> = delta
                .iter()
                .map(|op| {
                    let marks = (!op.attributes.is_empty()).then(|| Box::new(marks(&op.attributes)));
                    YDelta::Inserted(In::Any(to_any(&op.insert)), marks)
                })
                .collect();
            body.text.apply_delta(&mut body.doc.transact_mut(), ops);
        }
        body
    }

    pub fn apply(&self, update: &[u8]) -> Result<(), Bad> {
        let update = Update::decode_v1(update).map_err(|_| Bad)?;
        self.doc.transact_mut().apply_update(update).map_err(|_| Bad)
    }

    /// The whole document as one update.
    pub fn state(&self) -> Vec<u8> {
        self.since(&StateVector::default())
    }

    fn since(&self, seen: &StateVector) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(seen)
    }

    pub fn vector(&self) -> Vec<u8> {
        self.seen().encode_v1()
    }

    fn seen(&self) -> StateVector {
        self.doc.transact().state_vector()
    }

    /// What a holder of this state vector is missing; everything for an empty one.
    pub fn diff(&self, vector: &[u8]) -> Result<Vec<u8>, Bad> {
        if vector.is_empty() {
            return Ok(self.state());
        }
        Ok(self.since(&StateVector::decode_v1(vector).map_err(|_| Bad)?))
    }

    /// Whether the text holds something the holder of this state vector has not seen; none seen for an empty one.
    pub fn newer_than(&self, vector: &[u8]) -> Result<bool, Bad> {
        let theirs = if vector.is_empty() {
            StateVector::default()
        } else {
            StateVector::decode_v1(vector).map_err(|_| Bad)?
        };
        Ok(self.seen().iter().any(|(client, clock)| theirs.get(client) < *clock))
    }

    /// Makes the changes in the order given, and returns the update that carries them.
    pub fn change(&self, changes: &[Change]) -> Vec<u8> {
        let before = self.seen();
        {
            let mut txn = self.doc.transact_mut();
            for change in changes {
                match change {
                    Change::Format { at, len, marks: wanted } => self.text.format(&mut txn, *at, *len, marks(wanted)),
                    Change::Delete { at, len } => self.text.remove_range(&mut txn, *at, *len),
                    Change::Insert { at, ops } => {
                        let mut at = *at;
                        for op in ops {
                            at += insert(&mut txn, &self.text, at, op);
                        }
                    }
                }
            }
        }
        self.since(&before)
    }

    /// Anything that is not text or an inline value (nothing the editor writes) is left out.
    pub fn delta(&self) -> Delta {
        let txn = self.doc.transact();
        self.text
            .diff(&txn, YChange::identity)
            .into_iter()
            .filter_map(|d| {
                let Out::Any(value) = d.insert else { return None };
                Some(Op {
                    insert: from_any(&value),
                    attributes: d.attributes.map(|a| unmarks(&a)).unwrap_or_default(),
                })
            })
            .collect()
    }

    pub fn plain(&self) -> String {
        plain_text(&self.delta())
    }

    fn len(&self) -> u32 {
        self.text.len(&self.doc.transact())
    }

    /// Where a relative position is now, if it is still in this text.
    fn absolute(&self, relative: &[u8]) -> Option<u32> {
        let position = StickyIndex::decode_v1(relative).ok()?;
        let txn = self.doc.transact();
        let branch: &yrs::branch::Branch = self.text.as_ref();
        position
            .get_offset(&txn)
            .filter(|o| std::ptr::eq(&*o.branch, branch))
            .map(|o| o.index)
    }

    /// Whether some text is still between two relative positions.
    pub fn holds(&self, start: &[u8], end: &[u8]) -> bool {
        matches!((self.absolute(start), self.absolute(end)), (Some(start), Some(end)) if end > start)
    }

    fn relative(&self, index: u32, assoc: Assoc) -> Result<Vec<u8>, Bad> {
        let txn = self.doc.transact();
        Ok(self.text.sticky_index(&txn, index, assoc).ok_or(Bad)?.encode_v1())
    }

    /// Cuts the text at a relative position (none, or one that is gone, is the end). Returns the update that shortens
    /// this text and the text that was cut off.
    pub fn split(&self, at: Option<&[u8]>) -> (Vec<u8>, Delta) {
        let length = self.len();
        let position = at.and_then(|at| self.absolute(at)).unwrap_or(length).min(length);
        let tail = slice(&self.delta(), position, length);
        let before = self.seen();
        self.text
            .remove_range(&mut self.doc.transact_mut(), position, length - position);
        (self.since(&before), tail)
    }

    /// Adds another block's text at the end. Returns the update and the relative position where that text starts.
    pub fn join(&self, from: &Body) -> Result<(Vec<u8>, Vec<u8>), Bad> {
        let start = self.len();
        let moved = from.delta();
        let before = self.seen();
        {
            let mut txn = self.doc.transact_mut();
            let mut at = start;
            for op in &moved {
                at += insert(&mut txn, &self.text, at, op);
            }
        }
        let assoc = if moved.is_empty() { Assoc::Before } else { Assoc::After };
        Ok((self.since(&before), self.relative(start, assoc)?))
    }

    /// An edit that reached a block after it was joined into this one: it is replayed where that block's text went.
    pub fn late_join(&self, from: &Body, late: &[u8], merged_at: &[u8]) -> Result<Vec<u8>, Bad> {
        let seen: Rc<RefCell<Option<Vec<YDelta<Out>>>>> = Rc::default();
        let sink = seen.clone();
        from.text.observe("late", move |txn: &TransactionMut, event: &TextEvent| {
            // the first event is the change; a later one is Yjs tidying up formatting
            sink.borrow_mut().get_or_insert_with(|| event.delta(txn).to_vec());
        });
        from.apply(late)?;
        from.text.unobserve("late");
        let length = self.len();
        let base = self.absolute(merged_at).unwrap_or(length);
        let before = self.seen();
        {
            let mut txn = self.doc.transact_mut();
            let mut at = base;
            for change in seen.borrow().iter().flatten() {
                match change {
                    YDelta::Retain(n, _) => at += n,
                    YDelta::Inserted(Out::Any(value), attributes) => {
                        let op = Op {
                            insert: from_any(value),
                            attributes: attributes.as_deref().map(unmarks).unwrap_or_default(),
                        };
                        let place = at.min(self.text.len(&txn));
                        at += insert(&mut txn, &self.text, place, &op);
                    }
                    YDelta::Inserted(..) => {}
                    YDelta::Deleted(n) => {
                        let length = self.text.len(&txn);
                        let count = (*n).min(length.saturating_sub(at));
                        if count > 0 {
                            self.text.remove_range(&mut txn, at, count);
                        }
                    }
                }
            }
        }
        Ok(self.since(&before))
    }
}

fn to_any(value: &Value) -> Any {
    // JSON text always parses back; a value that somehow did not is shown as nothing
    Any::from_json(&value.to_string()).unwrap_or(Any::Null)
}

fn from_any(any: &Any) -> Value {
    let mut text = String::new();
    any.to_json(&mut text);
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

fn marks(attributes: &Attrs) -> yrs::types::Attrs {
    attributes.iter().map(|(k, v)| (Arc::from(k.as_str()), to_any(v))).collect()
}

fn unmarks(attributes: &yrs::types::Attrs) -> Attrs {
    attributes.iter().map(|(k, v)| (k.to_string(), from_any(v))).collect()
}

/// Inserts one op and returns the length it took.
fn insert(txn: &mut TransactionMut, text: &TextRef, at: u32, op: &Op) -> u32 {
    match op.insert.as_str() {
        Some(s) => {
            text.insert_with_attributes(txn, at, s, marks(&op.attributes));
            s.encode_utf16().count() as u32
        }
        None => {
            text.insert_embed_with_attributes(txn, at, to_any(&op.insert), marks(&op.attributes));
            1
        }
    }
}

/// The ops between two positions.
fn slice(delta: &[Op], from: u32, to: u32) -> Delta {
    let mut out = Vec::new();
    let mut at = 0u32;
    for op in delta {
        let units: Option<Vec<u16>> = op.insert.as_str().map(|s| s.encode_utf16().collect());
        let length = units.as_ref().map_or(1, |u| u.len() as u32);
        let (a, b) = (from.max(at), to.min(at + length));
        if a < b {
            let mut op = op.clone();
            if let Some(units) = units {
                op.insert = String::from_utf16_lossy(&units[(a - at) as usize..(b - at) as usize]).into();
            }
            out.push(op);
        }
        at += length;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::markdown::{parse_inline, render_inline};

    fn body(markdown: &str) -> Body {
        Body::from_delta(&parse_inline(markdown))
    }

    fn stored(body: &Body) -> Stored {
        Stored {
            state: Some(body.state()),
            updates: vec![],
        }
    }

    fn copy(of: &Body) -> Body {
        Body::load(&stored(of)).unwrap()
    }

    /// What a client sends after typing `text` at `at`.
    fn typing(on: &Body, at: u32, text: &str) -> Vec<u8> {
        let client = copy(on);
        let before = client.seen();
        client.text.insert(&mut client.doc.transact_mut(), at, text);
        client.since(&before)
    }

    #[test]
    fn marks_and_emoji_survive_the_round_trip() {
        let text = "a **bold** 😀 `code` [link](https://x.test)";
        assert_eq!(render_inline(&copy(&body(text)).delta()), text);
    }

    #[test]
    fn a_split_cuts_at_the_position_counted_in_utf16() {
        let whole = body("😀 head **tail**");
        let at = whole.relative(8, Assoc::After).unwrap();
        let (update, tail) = whole.split(Some(&at));
        assert_eq!((whole.plain(), render_inline(&tail)), ("😀 head ".into(), "**tail**".into()));
        let other = body("😀 head **tail**");
        assert!(other.apply(&update).is_ok());
        let (_, nothing) = whole.split(None);
        assert!(nothing.is_empty());
    }

    #[test]
    fn a_join_remembers_where_the_text_went_and_replays_a_late_edit_there() {
        let into = body("first ");
        let from = body("second");
        let late = typing(&from, 6, " words");
        let (_, merged_at) = into.join(&from).unwrap();
        assert_eq!(into.plain(), "first second");
        into.late_join(&from, &late, &merged_at).unwrap();
        assert_eq!(into.plain(), "first second words");
    }

    #[test]
    fn a_state_vector_says_what_is_missing() {
        let server = body("one");
        let held = server.vector();
        assert!(!server.newer_than(&held).unwrap());
        server.apply(&typing(&server, 3, " two")).unwrap();
        assert!(server.newer_than(&held).unwrap());
        let client = body("");
        client.apply(&server.diff(&[]).unwrap()).unwrap();
        assert_eq!(client.plain(), "one two");
    }

    #[test]
    fn junk_is_refused() {
        assert!(check(&[9, 9, 9]).is_err());
        assert!(check(&body("x").state()).is_ok());
        assert!(body("x").diff(&[0xff]).is_err());
    }
}
