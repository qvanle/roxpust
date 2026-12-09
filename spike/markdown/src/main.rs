//! The helper's parse, init, render, renderMany and plan, in Rust. Reads requests (a JSON array), writes replies.
mod markdown;
mod plan;
mod yjs;
use markdown::*;
use serde_json::{Map, Value, json};
use std::io::Read;

fn delta_of_stored(b: &Value) -> Delta {
    let kind = b["type"].as_str().unwrap_or("");
    if has_text(kind) && (!b["state"].is_null() || b["updates"].as_array().is_some_and(|u| !u.is_empty())) {
        let (d, t) = yjs::load(b);
        yjs::delta_of(&d, &t)
    } else { vec![] }
}
fn block(b: &Value, text: Delta) -> Block { Block { kind: b["type"].as_str().unwrap().into(), attrs: b["attrs"].as_object().cloned().unwrap_or_default(), text } }
fn init(delta: &Delta) -> Value { json!({"state": yjs::state(&yjs::from_delta(delta).0), "plain": plain_text(delta)}) }

fn handle(r: &Value) -> Value {
    match r["op"].as_str().expect("op") {
        "parse" => {
            let blocks: Vec<Value> = parse_markdown(r["markdown"].as_str().unwrap_or("")).iter().map(|b| {
                let state = if has_text(&b.kind) { init(&b.text)["state"].clone() } else { Value::Null };
                json!({"type": b.kind, "attrs": b.attrs, "state": state, "plain": plain_text(&b.text), "inline": render_inline(&b.text)})
            }).collect();
            json!({"blocks": blocks})
        }
        "init" => init(&parse_inline(r["markdown"].as_str().unwrap_or(""))),
        "render" => {
            let stored = r["blocks"].as_array().expect("blocks");
            let deltas: Vec<Delta> = stored.iter().map(delta_of_stored).collect();
            let blocks: Vec<Block> = stored.iter().zip(&deltas).map(|(b, d)| block(b, d.clone())).collect();
            let out: Vec<Value> = stored.iter().zip(&deltas).map(|(b, d)| {
                let sv = if has_text(b["type"].as_str().unwrap()) { Value::from(yjs::sv(&yjs::load(b).0)) } else { Value::Null };
                json!({"plain": plain_text(d), "inline": render_inline(d), "sv": sv})
            }).collect();
            let mentions: Vec<Value> = deltas.iter().flatten().filter(|op| !op.insert.is_string())
                .map(|op| json!({"kind": op.insert["mention"]["kind"], "id": op.insert["mention"]["id"]})).collect();
            json!({"markdown": render_markdown(&blocks), "blocks": out, "mentions": mentions})
        }
        "renderMany" => {
            let mut out = Map::new();
            for body in r["bodies"].as_array().expect("bodies") {
                let blocks: Vec<Block> = body["blocks"].as_array().unwrap().iter().map(|b| block(b, delta_of_stored(b))).collect();
                out.insert(body["key"].as_str().unwrap().into(), render_markdown(&blocks).into());
            }
            json!({"markdown": out})
        }
        "plan" => plan::plan(r),
        other => panic!("unknown op {other}"),
    }
}

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let requests: Vec<Value> = serde_json::from_str(&input).unwrap();
    std::panic::set_hook(Box::new(|_| {}));
    let out: Vec<Value> = requests.iter().map(|r| {
        std::panic::catch_unwind(|| handle(r)).unwrap_or_else(|e| {
            let m = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            json!({"panic": m})
        })
    }).collect();
    println!("{}", serde_json::to_string(&out).unwrap());
}
