//! The three-way Markdown merge (the prototype's helper/src/plan.ts). `base` is the blocks as the reader got them,
//! `theirs` the Markdown they send back, `live` the text as it is now. The result is the editor's own changes that turn
//! base into theirs, so what people typed since the read stays. Text is compared by word and placed on the live text
//! through a character comparison, so a delete only removes characters the reader saw.
use super::markdown::{
    Attrs, Delta, Op as Run, has_text, js_json, js_space, parse_inline, parse_markdown, render_inline, same_marks,
};
use super::yjs::{Body, Change};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use uuid::Uuid;

/// The most edits one comparison may take; its memory grows with their square.
const MAX_EDITS: i64 = 4_000;

/// A change too large to compare.
#[derive(Debug)]
pub struct TooLarge;

/// A block as a Markdown read gave it out.
#[derive(Serialize, Deserialize)]
pub struct Base {
    pub id: Uuid,
    pub version: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub attrs: Attrs,
    pub inline: String,
    /// The text's state vector, base64; none for a block without text.
    pub sv: Option<String>,
}

/// What a block goes after: one that exists, or the n-th one this plan inserts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    Block(Uuid),
    New(usize),
}

#[derive(Debug)]
pub enum Step {
    Insert {
        new: usize,
        after: Option<After>,
        kind: String,
        attrs: Attrs,
        state: Option<Vec<u8>>,
    },
    Move {
        id: Uuid,
        version: i64,
        after: Option<After>,
    },
    Attrs {
        id: Uuid,
        version: i64,
        kind: String,
        attrs: Attrs,
    },
    Text {
        id: Uuid,
        update: Vec<u8>,
    },
    Delete {
        id: Uuid,
        version: i64,
        sv: Option<String>,
    },
}

#[derive(Debug)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Blocks the writer changed that someone else removed since the read.
    pub gone: Vec<Uuid>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Keep,
    Del,
    Ins,
}

struct Edit {
    kind: Kind,
    a: usize,
    b: usize,
}

/// Myers, tie for tie the same as the helper's.
fn diff<T>(a: &[T], b: &[T], eq: impl Fn(&T, &T) -> bool) -> Result<Vec<Edit>, TooLarge> {
    let (n, m) = (a.len() as i64, b.len() as i64);
    // one side empty: nothing to search for
    if n == 0 {
        return Ok((0..b.len())
            .map(|j| Edit {
                kind: Kind::Ins,
                a: 0,
                b: j,
            })
            .collect());
    }
    if m == 0 {
        return Ok((0..a.len())
            .map(|i| Edit {
                kind: Kind::Del,
                a: i,
                b: 0,
            })
            .collect());
    }
    let mut found = false;
    let mut v: HashMap<i64, i64> = HashMap::from([(1, 0)]);
    let mut trace = Vec::new();
    let get = |v: &HashMap<i64, i64>, k: i64| v.get(&k).copied().unwrap_or(0);
    'outer: for d in 0..=(n + m).min(MAX_EDITS) {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && get(&v, k - 1) < get(&v, k + 1)) {
                get(&v, k + 1)
            } else {
                get(&v, k - 1) + 1
            };
            let mut y = x - k;
            while x < n && y < m && eq(&a[x as usize], &b[y as usize]) {
                x += 1;
                y += 1;
            }
            v.insert(k, x);
            if x >= n && y >= m {
                found = true;
                break 'outer;
            }
            k += 2;
        }
    }
    if !found {
        return Err(TooLarge);
    }
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    let mut d = trace.len() as i64 - 1;
    while d >= 0 && (x > 0 || y > 0) {
        let vv = &trace[d as usize];
        let k = x - y;
        let prev = if k == -d || (k != d && get(vv, k - 1) < get(vv, k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let (px, py) = (get(vv, prev), get(vv, prev) - prev);
        while x > px && y > py {
            x -= 1;
            y -= 1;
            out.push(Edit {
                kind: Kind::Keep,
                a: x as usize,
                b: y as usize,
            });
        }
        if d > 0 {
            if x == px {
                y -= 1;
                out.push(Edit {
                    kind: Kind::Ins,
                    a: x as usize,
                    b: y as usize,
                });
            } else {
                x -= 1;
                out.push(Edit {
                    kind: Kind::Del,
                    a: x as usize,
                    b: y as usize,
                });
            }
        }
        d -= 1;
    }
    out.reverse();
    Ok(out)
}

/// One item per character; `len` is its length in UTF-16 units, as Yjs counts. (The helper makes one item per
/// unit, which splits an emoji in two and can corrupt it; this does not copy that.)
#[derive(Clone)]
struct Item {
    key: String,
    insert: Value,
    marks: Attrs,
    len: u32,
}

fn items(delta: &Delta) -> Vec<Item> {
    let mut out = Vec::new();
    for op in delta {
        match op.insert.as_str() {
            Some(s) => out.extend(s.chars().map(|c| Item {
                key: c.into(),
                insert: c.to_string().into(),
                marks: op.attributes.clone(),
                len: c.len_utf16() as u32,
            })),
            None => {
                let m = &op.insert["mention"];
                let key = format!("\0{}", json!([m["kind"], m["id"], m["label"]]));
                out.push(Item {
                    key,
                    insert: op.insert.clone(),
                    marks: op.attributes.clone(),
                    len: 1,
                });
            }
        }
    }
    out
}

struct Token {
    key: String,
    from: usize,
    to: usize,
}
fn tokens(list: &[Item]) -> Vec<Token> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_]$").unwrap());
    let kind = |it: &Item| {
        let mut c = it.key.chars();
        match (c.next(), c.next()) {
            (Some(ch), None) if it.len == 1 => {
                if WORD.is_match(&it.key) {
                    'w'
                } else if js_space(ch) {
                    's'
                } else {
                    'p'
                }
            }
            (Some(_), None) => 'p', // outside the BMP: the helper sees two punctuation halves
            _ => 'e',
        }
    };
    let (mut out, mut i) = (Vec::new(), 0);
    while i < list.len() {
        let k = kind(&list[i]);
        let mut j = i + 1;
        if k == 'w' || k == 's' {
            while j < list.len() && kind(&list[j]) == k {
                j += 1;
            }
        }
        out.push(Token {
            key: list[i..j].iter().map(|x| x.key.as_str()).collect(),
            from: i,
            to: j,
        });
        i = j;
    }
    out
}

enum Edited {
    Fmt { at: u32, len: u32, attrs: Attrs },
    Del { at: u32, len: u32 },
    Ins { at: u32, items: Vec<Item> },
}
impl Edited {
    fn at(&self) -> u32 {
        match self {
            Edited::Fmt { at, .. } | Edited::Del { at, .. } | Edited::Ins { at, .. } => *at,
        }
    }
    fn rank(&self) -> u8 {
        match self {
            Edited::Fmt { .. } => 0,
            Edited::Del { .. } => 1,
            Edited::Ins { .. } => 2,
        }
    }
}

fn runs(list: &[Item]) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for it in list {
        if let Some(last) = out.last_mut()
            && let (Value::String(a), Value::String(b)) = (&mut last.insert, &it.insert)
            && same_marks(&last.marks, &it.marks)
        {
            a.push_str(b);
            last.len += it.len;
            continue;
        }
        out.push(it.clone());
    }
    out
}

/// The update that makes on the live text what the writer made of the text they read; none when that is nothing.
fn text_update(live: &Body, base: &Delta, theirs: &Delta) -> Result<Option<Vec<u8>>, TooLarge> {
    let cur = items(&live.delta());
    let (bi, ti) = (items(base), items(theirs));
    if bi.len() == ti.len()
        && bi
            .iter()
            .zip(&ti)
            .all(|(x, y)| x.key == y.key && same_marks(&x.marks, &y.marks))
    {
        return Ok(None);
    }

    // where each item of the live text starts, in UTF-16 units
    let mut offset = Vec::with_capacity(cur.len() + 1);
    let mut n = 0u32;
    for it in &cur {
        offset.push(n);
        n += it.len;
    }
    offset.push(n);
    let mut map: Vec<Option<usize>> = vec![None; bi.len()];
    for e in diff(&bi, &cur, |x, y| x.key == y.key)? {
        if e.kind == Kind::Keep {
            map[e.a] = Some(e.b);
        }
    }
    // the end of the last base item before `p` that is still there, else the start of the first one after it
    let cur_at = |p: usize| -> u32 {
        let before = map[..p].iter().rev().find_map(|c| c.map(|c| offset[c + 1]));
        before
            .or_else(|| map[p..].iter().find_map(|c| c.map(|c| offset[c])))
            .unwrap_or(n)
    };

    let (bt, tt) = (tokens(&bi), tokens(&ti));
    let mut changes = Vec::new();
    let mut pending: Vec<Item> = Vec::new();
    let mut ins_at = 0;
    for e in diff(&bt, &tt, |x, y| x.key == y.key)? {
        if e.kind == Kind::Ins {
            if pending.is_empty() {
                ins_at = cur_at(bt.get(e.a).map_or(bi.len(), |t| t.from));
            }
            pending.extend_from_slice(&ti[tt[e.b].from..tt[e.b].to]);
            continue;
        }
        if !pending.is_empty() {
            changes.push(Edited::Ins {
                at: ins_at,
                items: std::mem::take(&mut pending),
            });
        }
        let tok = &bt[e.a];
        if e.kind == Kind::Del {
            for &c in map[tok.from..tok.to].iter().flatten() {
                changes.push(Edited::Del {
                    at: offset[c],
                    len: cur[c].len,
                });
            }
        } else {
            let theirs_tok = &tt[e.b];
            for i in tok.from..tok.to {
                let want = &ti[theirs_tok.from + (i - tok.from)].marks;
                let Some(c) = map[i] else { continue };
                if same_marks(&bi[i].marks, want) {
                    continue;
                }
                let mut attrs = Map::new();
                for k in bi[i].marks.keys().chain(want.keys()) {
                    attrs.insert(k.clone(), want.get(k).cloned().unwrap_or(Value::Null));
                }
                changes.push(Edited::Fmt {
                    at: offset[c],
                    len: cur[c].len,
                    attrs,
                });
            }
        }
    }
    if !pending.is_empty() {
        changes.push(Edited::Ins {
            at: ins_at,
            items: pending,
        });
    }
    if changes.is_empty() {
        return Ok(None);
    }

    changes.sort_by_key(Edited::at);
    let mut merged: Vec<Edited> = Vec::new();
    for c in changes {
        if let (Some(Edited::Del { at, len }), Edited::Del { at: next, len: more }) = (merged.last_mut(), &c)
            && *at + *len == *next
        {
            *len += more;
            continue;
        }
        merged.push(c);
    }
    // from the end, so that earlier positions stay true
    merged.sort_by(|x, y| y.at().cmp(&x.at()).then(x.rank().cmp(&y.rank())));
    let changes: Vec<Change> = merged
        .into_iter()
        .map(|c| match c {
            Edited::Fmt { at, len, attrs } => Change::Format { at, len, marks: attrs },
            Edited::Del { at, len } => Change::Delete { at, len },
            Edited::Ins { at, items } => Change::Insert {
                at,
                ops: runs(&items).into_iter().map(placed).collect(),
            },
        })
        .collect();
    Ok(Some(live.change(&changes)))
}

/// Text next to formatted text would take its marks, so every mark it does not have is taken off.
fn placed(run: Item) -> Run {
    let mut attributes: Attrs = Map::new();
    if run.insert.is_string() {
        for mark in ["bold", "italic", "strike", "code", "highlight", "link"] {
            attributes.insert(mark.into(), Value::Null);
        }
    }
    attributes.extend(run.marks);
    Run {
        insert: run.insert,
        attributes,
    }
}

fn sorted(m: &Attrs) -> Value {
    let mut keys: Vec<&String> = m.keys().collect();
    keys.sort();
    Value::Object(keys.into_iter().map(|k| (k.clone(), m[k].clone())).collect())
}
fn key_of(kind: &str, attrs: &Attrs, inline: &str) -> String {
    format!("{kind}\u{1}{}\u{1}{inline}", js_json(&sorted(attrs)))
}

fn words(s: &str) -> HashSet<String> {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
    SPLIT
        .split(&s.to_lowercase())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}
fn similar(a: &str, b: &str) -> f64 {
    let (x, y) = (words(a), words(b));
    if x.is_empty() && y.is_empty() {
        return 1.0;
    }
    let both = x.intersection(&y).count();
    both as f64 / (x.len() + y.len() - both) as f64
}

fn lis(xs: &[i64]) -> HashSet<usize> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![None; xs.len()];
    for (i, &x) in xs.iter().enumerate() {
        let lo = tails.partition_point(|&t| xs[t] < x);
        if lo > 0 {
            prev[i] = Some(tails[lo - 1]);
        }
        if lo == tails.len() { tails.push(i) } else { tails[lo] = i }
    }
    let mut out = HashSet::new();
    let mut i = tails.last().copied();
    while let Some(k) = i {
        out.insert(k);
        i = prev[k];
    }
    out
}

/// The steps from what was read to what is sent. `live` holds the text of every block that is still there.
pub fn plan(base: &[Base], theirs: &str, live: &HashMap<Uuid, Body>) -> Result<Plan, TooLarge> {
    let want = parse_markdown(theirs);
    let inline: Vec<String> = want.iter().map(|b| render_inline(&b.text)).collect();
    let b_keys: Vec<String> = base.iter().map(|b| key_of(&b.kind, &b.attrs, &b.inline)).collect();
    let t_keys: Vec<String> = want.iter().zip(&inline).map(|(b, i)| key_of(&b.kind, &b.attrs, i)).collect();
    let mut pairs: Vec<Option<usize>> = vec![None; want.len()];
    let edits = diff(&b_keys, &t_keys, |x, y| x == y)?;
    for e in &edits {
        if e.kind == Kind::Keep {
            pairs[e.b] = Some(e.a);
        }
    }

    let mut paired: HashSet<usize> = pairs.iter().flatten().copied().collect();
    let (mut dels, mut inss): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    let kind_ok = |bi: usize, ti: usize| base[bi].kind == want[ti].kind || (has_text(&base[bi].kind) && has_text(&want[ti].kind));
    let close_gap =
        |dels: &mut Vec<usize>, inss: &mut Vec<usize>, pairs: &mut Vec<Option<usize>>, paired: &mut HashSet<usize>| {
            for (pos, &ti) in inss.iter().enumerate() {
                let (mut best, mut score) = (None, 0.25);
                for &bi in dels.iter() {
                    if paired.contains(&bi) {
                        continue;
                    }
                    let s = if kind_ok(bi, ti) {
                        similar(&base[bi].inline, &inline[ti]) + if base[bi].kind == want[ti].kind { 0.1 } else { 0.0 }
                    } else {
                        0.0
                    };
                    if s > score {
                        best = Some(bi);
                        score = s;
                    }
                }
                if best.is_none() && dels.len() == inss.len() {
                    best = Some(dels[pos]).filter(|&b| !paired.contains(&b) && kind_ok(b, ti));
                }
                if let Some(b) = best {
                    pairs[ti] = Some(b);
                    paired.insert(b);
                }
            }
            dels.clear();
            inss.clear();
        };
    for e in &edits {
        match e.kind {
            Kind::Keep => close_gap(&mut dels, &mut inss, &mut pairs, &mut paired),
            Kind::Del => dels.push(e.a),
            Kind::Ins => inss.push(e.b),
        }
    }
    close_gap(&mut dels, &mut inss, &mut pairs, &mut paired);

    let mut moved = HashSet::new();
    for ti in 0..want.len() {
        if pairs[ti].is_some() {
            continue;
        }
        if let Some(bi) = (0..b_keys.len()).find(|&i| !paired.contains(&i) && b_keys[i] == t_keys[ti]) {
            pairs[ti] = Some(bi);
            paired.insert(bi);
            moved.insert(ti);
        }
    }
    let order: Vec<usize> = (0..want.len()).filter(|&ti| pairs[ti].is_some()).collect();
    let keep = lis(&order.iter().map(|&ti| pairs[ti].unwrap() as i64).collect::<Vec<_>>());
    for (k, &ti) in order.iter().enumerate() {
        if !keep.contains(&k) {
            moved.insert(ti);
        }
    }

    let (mut steps, mut gone) = (Vec::new(), Vec::new());
    let mut after = None;
    let mut numbers = 0usize..;
    for (ti, w) in want.iter().enumerate() {
        let Some(bi) = pairs[ti] else {
            let state = has_text(&w.kind).then(|| Body::from_delta(&w.text).state());
            let new = numbers.next().unwrap_or_default();
            steps.push(Step::Insert {
                new,
                after,
                kind: w.kind.clone(),
                attrs: w.attrs.clone(),
                state,
            });
            after = Some(After::New(new));
            continue;
        };
        let b = &base[bi];
        let Some(text) = live.get(&b.id) else {
            gone.push(b.id);
            continue;
        };
        if moved.contains(&ti) {
            steps.push(Step::Move {
                id: b.id,
                version: b.version,
                after,
            });
        }
        if b.kind != w.kind || js_json(&sorted(&b.attrs)) != js_json(&sorted(&w.attrs)) {
            steps.push(Step::Attrs {
                id: b.id,
                version: b.version,
                kind: w.kind.clone(),
                attrs: w.attrs.clone(),
            });
        }
        if has_text(&w.kind)
            && b.inline != inline[ti]
            && let Some(update) = text_update(text, &parse_inline(&b.inline), &w.text)?
        {
            steps.push(Step::Text { id: b.id, update });
        }
        after = Some(After::Block(b.id));
    }
    for (bi, b) in base.iter().enumerate() {
        if !paired.contains(&bi) && live.contains_key(&b.id) {
            steps.push(Step::Delete {
                id: b.id,
                version: b.version,
                sv: b.sv.clone(),
            });
        }
    }
    Ok(Plan { steps, gone })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::yjs::Stored;

    /// A block as read, and its live text.
    fn block(md: &str) -> (Base, Body) {
        let body = Body::from_delta(&parse_inline(md));
        let base = Base {
            id: Uuid::new_v4(),
            version: 0,
            kind: "paragraph".into(),
            attrs: Map::new(),
            inline: render_inline(&parse_inline(md)),
            sv: Some("sv".into()),
        };
        (base, body)
    }

    fn copy(of: &Body) -> Body {
        Body::load(&Stored {
            state: Some(of.state()),
            updates: vec![],
        })
        .unwrap()
    }

    fn merged(live: &Body, base: &str, theirs: &str) -> String {
        let on = copy(live);
        let update = text_update(&on, &parse_inline(base), &parse_inline(theirs)).unwrap().unwrap();
        let result = copy(live);
        result.apply(&update).unwrap();
        render_inline(&result.delta())
    }

    fn planned(blocks: &[&(Base, Body)], theirs: &str) -> Plan {
        let base: Vec<Base> = blocks
            .iter()
            .map(|(b, _)| Base {
                id: b.id,
                version: b.version,
                kind: b.kind.clone(),
                attrs: b.attrs.clone(),
                inline: b.inline.clone(),
                sv: b.sv.clone(),
            })
            .collect();
        let live = blocks.iter().map(|(b, body)| (b.id, copy(body))).collect();
        plan(&base, theirs, &live).unwrap()
    }

    #[test]
    fn words_typed_after_the_read_stay() {
        let live = Body::from_delta(&parse_inline("The weekly sync is on Monday at 9"));
        let was = "The weekly sync is on Monday";
        assert_eq!(
            merged(&live, was, "The weekly sync is on Tuesday"),
            "The weekly sync is on Tuesday at 9"
        );
    }

    #[test]
    fn marks_change_without_retyping_the_words() {
        let live = Body::from_delta(&parse_inline("make this bold"));
        assert_eq!(merged(&live, "make this bold", "make **this** bold"), "make **this** bold");
    }

    #[test]
    fn emoji_are_never_cut_in_two() {
        let live = Body::from_delta(&parse_inline("deploy 😀 now"));
        assert_eq!(merged(&live, "deploy 😀 now", "deploy 😁 now"), "deploy 😁 now");
        let live = Body::from_delta(&parse_inline("😀 🔴 red 🟢 green"));
        assert_eq!(
            merged(&live, "🔴 red 🟢 green", "🔴 red **🟢** lime"),
            "😀 🔴 red **🟢** lime"
        );
    }

    #[test]
    fn blocks_are_added_moved_retyped_and_removed() {
        let (a, b, c) = (block("first"), block("second"), block("third"));
        assert!(planned(&[&a, &b, &c], "first\n\nsecond\n\nthird\n").steps.is_empty());

        let steps = planned(&[&a, &b], "first\n\nbetween\n\nsecond\n").steps;
        assert!(matches!(&steps[..], [Step::Insert { after: Some(After::Block(id)), .. }] if *id == a.0.id));

        let steps = planned(&[&a, &b, &c], "third\n\nfirst\n\nsecond\n").steps;
        assert!(matches!(&steps[..], [Step::Move { id, after: None, .. }] if *id == c.0.id));

        let steps = planned(&[&a, &b], "first\n\n## second\n").steps;
        assert!(matches!(&steps[..], [Step::Attrs { kind, .. }] if kind == "heading"));

        let steps = planned(&[&a, &b], "first\n").steps;
        assert!(matches!(&steps[..], [Step::Delete { id, sv: Some(_), .. }] if *id == b.0.id));
    }

    #[test]
    fn a_block_removed_since_the_read_is_reported_not_remade() {
        let (a, b) = (block("one"), block("two"));
        let live = HashMap::from([(a.0.id, copy(&a.1))]);
        let gone = b.0.id;
        let plan = plan(&[a.0, b.0], "one\n\ntwo changed\n", &live).unwrap();
        assert_eq!(plan.gone, [gone]);
        assert!(plan.steps.is_empty());
    }

    #[test]
    fn a_change_too_large_to_compare_is_refused() {
        let words = |w: &str| format!("{w} ").repeat(3_000);
        let live = Body::from_delta(&parse_inline(&words("one")));
        assert!(text_update(&live, &parse_inline(&words("one")), &parse_inline(&words("two"))).is_err());
    }
}
