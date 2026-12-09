//! A line-by-line port of helper/src/markdown.ts, which the browser runs. The parser is the app's own, not CommonMark,
//! so no Markdown library can give the same output.
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub type Attrs = Map<String, Value>;
#[derive(Clone, Debug)]
pub struct Op {
    pub insert: Value,
    pub attributes: Attrs,
}
pub type Delta = Vec<Op>;
#[derive(Clone, Debug)]
pub struct Block {
    pub kind: String,
    pub attrs: Attrs,
    pub text: Delta,
}

pub fn has_text(kind: &str) -> bool {
    [
        "heading",
        "paragraph",
        "bullet",
        "numbered",
        "check",
        "quote",
        "code",
        "callout",
        "toggle",
    ]
    .contains(&kind)
}

// JavaScript's idea of white space (\s and trim) and of "." differ from the regex crate's
const WS: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
const DOT: &str = r"[^\n\r\u{2028}\u{2029}]";
pub fn js_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}
fn trim(s: &str) -> &str {
    s.trim_matches(js_space)
}
fn trim_start(s: &str) -> &str {
    s.trim_start_matches(js_space)
}

/// \s and "." as JavaScript means them.
fn re(pattern: &str) -> Regex {
    Regex::new(
        &pattern
            .replace(r"\S", &format!("[^{WS}]"))
            .replace(r"\s", &format!("[{WS}]"))
            .replace("<.>", DOT),
    )
    .expect("pattern")
}
macro_rules! rx {
    ($name:ident, $p:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re($p));
    };
}
rx!(
    MENTION,
    r"^@\[((?:\\<.>|[^\]\\])*)\]\((user|doc|story):([0-9a-fA-F-]{36}|[0-9]+)\)"
);
rx!(UNESCAPE, r"\\(<.>)");
rx!(FRONT, r"^---\n(?s:.)*?\n---\n");
rx!(FRONT_KEY, r"(?i)^---\n[a-z]+:");
rx!(DIRECTIVE, r"^:::([A-Za-z0-9_]+)\s*(<.>*)$");
rx!(FENCE, r"^(`{3,}|~{3,})(<.>*)$");
rx!(DIVIDER, r"^(-{3,}|\*{3,}|_{3,})$");
rx!(HEADING, r"^(#{1,6})\s+(<.>*)$");
rx!(HEADING_END, r"\s+#+\s*$");
rx!(CHECK, r"^[-*+]\s+\[([ xX])\](?:\s(<.>*))?$");
rx!(BULLET, r"^[-*+](?:\s+(<.>*))?$");
rx!(NUMBERED, r"^[0-9]+[.)](?:\s+(<.>*))?$");
rx!(QUOTE, r"^>\s?");
rx!(IMAGE, r"^!\[((?:\\<.>|[^\]])*)\]\(([^)\s]*)\)$");
rx!(TABLE_RULE, r"^\|?\s*:?-{3,}");
rx!(HARD_BREAK, r"(^|[^\\])(\\\\)*\\$");
rx!(STARTS_BLOCK, r"^(#{1,6} |[-+*] |[0-9]+[.)] |> |```|~~~|---$|:::|\||!\[)");
rx!(LINE_START, r"^(#{1,6} |[-+*] |[0-9]+\. |> |```|---\s*$|:::|\||!\[|<br>)");

// ------------------------------------------------------------- JavaScript helpers

/// String(value ?? fallback)
fn js_string(v: Option<&Value>, fallback: &str) -> String {
    match v {
        None | Some(Value::Null) => fallback.into(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        _ => true,
    }
}
/// JSON.stringify: whole floats print without ".0"
pub fn js_json(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::Array(a) => format!("[{}]", a.iter().map(js_json).collect::<Vec<_>>().join(",")),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}:{}", Value::from(k.as_str()), js_json(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => other.to_string(),
    }
}
fn encode_uri(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b";,/?:@&=+$-_.!~*'()#".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
/// None where JavaScript's decodeURI throws.
fn decode_uri(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let hex = |i: usize| -> Option<u8> {
        if b.get(i) != Some(&b'%') {
            return None;
        }
        let d = |c: &u8| (*c as char).to_digit(16);
        Some((d(b.get(i + 1)?)? * 16 + d(b.get(i + 2)?)?) as u8)
    };
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if b[i] != b'%' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let first = hex(i)?;
        if first < 0x80 {
            if b";/?:@&=+$,#".contains(&first) {
                out.extend_from_slice(&b[i..i + 3])
            } else {
                out.push(first)
            }
            i += 3;
            continue;
        }
        let n = match first {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return None,
        };
        let mut seq = vec![first];
        for k in 1..n {
            seq.push(hex(i + 3 * k)?);
        }
        std::str::from_utf8(&seq).ok()?;
        out.extend(seq);
        i += 3 * n;
    }
    String::from_utf8(out).ok()
}

// ------------------------------------------------------------- inline

const MARK_ORDER: [&str; 6] = ["link", "bold", "italic", "strike", "highlight", "code"];
fn open_mark(k: &str) -> &'static str {
    match k {
        "bold" => "**",
        "italic" => "*",
        "strike" => "~~",
        "highlight" => "==",
        _ => "`",
    }
}

fn escape_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\*_`~[]".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out.replace("==", "\\=\\=").replace("@[", "\\@[")
}

pub fn render_inline(delta: &[Op]) -> String {
    let mut out = String::new();
    for op in delta {
        let a = &op.attributes;
        let mut s = match op.insert.as_str() {
            Some(text) if truthy(a.get("code")) => {
                let mut fence = String::from("`");
                while text.contains(&fence) {
                    fence.push('`');
                }
                let pad = if text.starts_with('`') || text.ends_with('`') {
                    " "
                } else {
                    ""
                };
                format!("{fence}{pad}{text}{pad}{fence}")
            }
            Some(text) => escape_text(text),
            None => {
                let m = &op.insert["mention"];
                format!(
                    "@[{}]({}:{})",
                    escape_text(m["label"].as_str().unwrap_or("")),
                    js_string(m.get("kind"), ""),
                    js_string(m.get("id"), "")
                )
            }
        };
        for k in MARK_ORDER.iter().rev() {
            if !truthy(a.get(*k)) || *k == "code" {
                continue;
            }
            s = if *k == "link" {
                format!("[{s}]({})", encode_uri(&js_string(a.get("link"), "")).replace(')', "%29"))
            } else {
                format!("{0}{s}{0}", open_mark(k))
            };
        }
        out.push_str(&s);
    }
    out
}

/// JSON.stringify equality: the order of the keys counts.
pub fn same_marks(a: &Attrs, b: &Attrs) -> bool {
    a.iter().eq(b.iter())
}

fn push(delta: &mut Delta, insert: String, marks: &Attrs) {
    if insert.is_empty() {
        return;
    }
    if let Some(last) = delta.last_mut()
        && let Value::String(s) = &mut last.insert
        && same_marks(&last.attributes, marks)
    {
        s.push_str(&insert);
        return;
    }
    delta.push(Op {
        insert: insert.into(),
        attributes: marks.clone(),
    });
}

pub fn parse_inline(src: &str) -> Delta {
    let mut out = Vec::new();
    parse_into(&src.chars().collect::<Vec<_>>(), &Attrs::new(), &mut out);
    out
}

fn with(marks: &Attrs, add: &[(&str, Value)]) -> Attrs {
    let mut m = marks.clone();
    for (k, v) in add {
        m.insert((*k).into(), v.clone());
    }
    m
}
fn find(src: &[char], d: &[char], from: usize) -> Option<usize> {
    (from..src.len()).find(|&i| src[i..].starts_with(d))
}
fn text_of(c: &[char]) -> String {
    c.iter().collect()
}

fn parse_into(src: &[char], marks: &Attrs, out: &mut Delta) {
    let (mut i, mut text) = (0usize, String::new());
    macro_rules! flush {
        () => {
            push(out, std::mem::take(&mut text), marks)
        };
    }
    while i < src.len() {
        let c = src[i];
        if c == '\\' && i + 1 < src.len() && "\\*_`~[]=@#>+-.!|:".contains(src[i + 1]) {
            text.push(src[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            let n = src[i..].iter().take_while(|&&x| x == '`').count();
            if let Some(end) = find(src, &vec!['`'; n], i + n)
                && end > 0
                && src.get(end + n) != Some(&'`')
            {
                flush!();
                let mut body = &src[i + n..end];
                if body.first() == Some(&' ') && body.last() == Some(&' ') && !trim(&text_of(body)).is_empty() {
                    body = &body[1..body.len() - 1];
                }
                push(out, text_of(body), &with(marks, &[("code", true.into())]));
                i = end + n;
                continue;
            }
        }
        if c == '@' && src.get(i + 1) == Some(&'[') {
            let rest = text_of(&src[i..]);
            if let Some(m) = MENTION.captures(&rest) {
                flush!();
                let label = UNESCAPE.replace_all(&m[1], "$1").into_owned();
                out.push(Op {
                    insert: json!({"mention": {"kind": &m[2], "id": &m[3], "label": label}}),
                    attributes: marks.clone(),
                });
                i += m[0].chars().count();
                continue;
            }
        }
        if c == '['
            && let Some(close) = find_close(src, i)
            && close > 0
            && src.get(close + 1) == Some(&'(')
            && let Some(end) = find(src, &[')'], close + 2)
        {
            flush!();
            let raw = text_of(&src[close + 2..end]);
            let href = trim(&raw);
            let href = decode_uri(href).unwrap_or_else(|| href.into());
            parse_into(&src[i + 1..close], &with(marks, &[("link", href.into())]), out);
            i = end + 1;
            continue;
        }
        if src[i..].starts_with(&['*', '*', '*'])
            && let Some(end) = find(src, &['*', '*', '*'], i + 3)
            && end > i + 3
        {
            flush!();
            parse_into(
                &src[i + 3..end],
                &with(marks, &[("bold", true.into()), ("italic", true.into())]),
                out,
            );
            i = end + 3;
            continue;
        }
        let pair = [['*', '*'], ['~', '~'], ['=', '='], ['_', '_']]
            .into_iter()
            .find(|d| src[i..].starts_with(d));
        if let Some(pair) = pair
            && let Some(end) = find_delim(src, &pair, i + 2)
            && end > i + 2
        {
            flush!();
            let k = match pair[0] {
                '*' | '_' => "bold",
                '~' => "strike",
                _ => "highlight",
            };
            parse_into(&src[i + 2..end], &with(marks, &[(k, true.into())]), out);
            i = end + 2;
            continue;
        }
        if (c == '*' || c == '_')
            && src.get(i + 1) != Some(&' ')
            && src.get(i + 1) != Some(&c)
            && let Some(end) = find_delim(src, &[c], i + 1)
            && end > i + 1
            && src[end - 1] != ' '
        {
            flush!();
            parse_into(&src[i + 1..end], &with(marks, &[("italic", true.into())]), out);
            i = end + 1;
            continue;
        }
        text.push(c);
        i += 1;
    }
    flush!();
}

fn find_close(src: &[char], open: usize) -> Option<usize> {
    let (mut depth, mut i) = (0i32, open);
    while i < src.len() {
        if src[i] == '\\' {
            i += 2;
            continue;
        }
        if src[i] == '[' {
            depth += 1;
        }
        if src[i] == ']' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}
fn find_delim(src: &[char], d: &[char], from: usize) -> Option<usize> {
    let mut i = from;
    while i < src.len() {
        if src[i] == '\\' {
            i += 2;
            continue;
        }
        if src[i] == '`'
            && let Some(end) = find(src, &['`'], i + 1)
        {
            i = end + 1;
            continue;
        }
        if src[i..].starts_with(d) {
            if d.len() == 1 && src.get(i + 1) == Some(&d[0]) {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn plain_text(delta: &[Op]) -> String {
    delta
        .iter()
        .map(|op| match op.insert.as_str() {
            Some(s) => s.into(),
            None => {
                let m = &op.insert["mention"];
                format!(
                    "{}{}",
                    if m["kind"] == "user" { "@" } else { "" },
                    m["label"].as_str().unwrap_or("")
                )
            }
        })
        .collect()
}

// ------------------------------------------------------------- blocks

fn indent_of(b: &Block) -> usize {
    b.attrs.get("indent").and_then(Value::as_f64).unwrap_or(0.0) as usize
}
fn inline_lines(delta: &[Op]) -> String {
    render_inline(delta).replace('\n', "\\\n")
}
fn table_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}
fn listy(kind: &str) -> bool {
    ["bullet", "numbered", "check"].contains(&kind)
}

pub fn render_markdown(blocks: &[Block]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut numbered = 0;
    let mut open: Vec<usize> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let ind = indent_of(b);
        while open.last().is_some_and(|&l| l >= ind) {
            let level = open.pop().unwrap();
            out.push(format!("{}:::", "  ".repeat(level)));
            out.push(String::new());
        }
        let pad = "  ".repeat(ind);
        let prev = if i > 0 { Some(&blocks[i - 1]) } else { None };
        numbered = if b.kind == "numbered" {
            if prev.is_some_and(|p| p.kind == "numbered" && indent_of(p) == ind) {
                numbered + 1
            } else {
                1
            }
        } else {
            0
        };
        let tight = listy(&b.kind) && blocks.get(i + 1).is_some_and(|n| listy(&n.kind));
        let a = |k: &str| b.attrs.get(k).filter(|v| !v.is_null());
        match b.kind.as_str() {
            "heading" => {
                let level = a("level")
                    .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()))
                    .unwrap_or(1.0)
                    .clamp(1.0, 3.0) as usize;
                out.push(format!("{pad}{} {}", "#".repeat(level), inline_lines(&b.text)));
            }
            "paragraph" => {
                let body = if b.text.is_empty() {
                    "<br>".to_string()
                } else {
                    let s = inline_lines(&b.text);
                    if LINE_START.is_match(&s) { format!("\\{s}") } else { s }
                };
                out.push(format!("{pad}{body}"));
            }
            "bullet" => out.push(format!("{pad}- {}", inline_lines(&b.text))),
            "numbered" => out.push(format!("{pad}{numbered}. {}", inline_lines(&b.text))),
            "check" => out.push(format!(
                "{pad}{}{}",
                if truthy(a("checked")) { "- [x] " } else { "- [ ] " },
                inline_lines(&b.text)
            )),
            "quote" => out.extend(inline_lines(&b.text).split('\n').map(|l| format!("{pad}> {l}"))),
            "code" => {
                let body: String = b.text.iter().filter_map(|o| o.insert.as_str()).collect();
                let mut fence = String::from("```");
                while body.contains(&fence) {
                    fence.push('`');
                }
                out.push(format!("{pad}{fence}{}", js_string(a("language"), "")));
                out.extend(body.split('\n').map(|l| format!("{pad}{l}")));
                out.push(format!("{pad}{fence}"));
            }
            "divider" => out.push(format!("{pad}---")),
            "table" => {
                let fallback = vec![json!([""])];
                let rows: Vec<Vec<String>> = a("rows")
                    .and_then(Value::as_array)
                    .unwrap_or(&fallback)
                    .iter()
                    .map(|r| {
                        r.as_array()
                            .map(|r| r.iter().map(|c| js_string(Some(c), "")).collect())
                            .unwrap_or_default()
                    })
                    .collect();
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                let row = |r: &[String]| {
                    format!(
                        "{pad}| {} |",
                        (0..cols)
                            .map(|c| table_cell(r.get(c).map_or("", String::as_str)))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                };
                out.push(row(&rows[0]));
                out.push(format!("{pad}|{}", " --- |".repeat(cols)));
                out.extend(rows[1..].iter().map(|r| row(r)));
            }
            "image" => {
                let src = match a("src") {
                    Some(v) => js_string(Some(v), ""),
                    None => format!("attachment:{}", js_string(a("attachmentId"), "")),
                };
                out.push(format!("{pad}![{}]({src})", escape_text(&js_string(a("alt"), ""))));
            }
            "callout" => {
                out.push(format!("{pad}:::callout {}", js_string(a("icon"), "💡")));
                out.push(format!("{pad}{}", inline_lines(&b.text)));
                out.push(format!("{pad}:::"));
            }
            "toggle" => {
                out.push(format!("{pad}:::toggle {}", inline_lines(&b.text)));
                open.push(ind);
            }
            "file" | "doc_link" | "task_list" => {
                let or = |k: &str, d: Value| a(k).cloned().unwrap_or(d);
                let (name, v) = match b.kind.as_str() {
                    "file" => (
                        "file",
                        json!({"attachmentId": or("attachmentId", Value::Null), "name": or("name", "".into()), "size": or("size", Value::Null)}),
                    ),
                    "doc_link" => (
                        "doc",
                        json!({"project": or("project", Value::Null), "doc": or("doc", Value::Null)}),
                    ),
                    _ => (
                        "tasks",
                        if truthy(a("sprint")) {
                            json!({"sprint": or("sprint", Value::Null)})
                        } else {
                            json!({"filter": or("filter", Value::Null)})
                        },
                    ),
                };
                out.push(format!("{pad}:::{name} {}", js_json(&v)));
                out.push(format!("{pad}:::"));
            }
            _ => {}
        }
        if b.kind != "toggle" && !tight {
            out.push(String::new());
        }
    }
    while let Some(level) = open.pop() {
        out.push(format!("{}:::", "  ".repeat(level)));
        out.push(String::new());
    }
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    format!("{}\n", trim(&BLANKS.replace_all(&out.join("\n"), "\n\n")))
}

fn table_cells(line: &str) -> Vec<String> {
    let l = trim(line);
    let l = l.strip_prefix('|').unwrap_or(l);
    let l = l.strip_suffix('|').unwrap_or(l);
    let (mut cells, mut cell, mut prev) = (Vec::new(), String::new(), ' ');
    for c in l.chars() {
        if c == '|' && prev != '\\' {
            cells.push(std::mem::take(&mut cell));
        } else {
            cell.push(c);
        }
        prev = c;
    }
    cells.push(cell);
    cells.iter().map(|c| trim(c).replace("\\|", "|")).collect()
}

fn join_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (k, l) in lines.iter().enumerate() {
        if k == 0 {
            out = l.clone();
            continue;
        }
        if HARD_BREAK.is_match(&out) {
            out.pop();
            out.push('\n');
        } else {
            out.push(' ');
        }
        out.push_str(l);
    }
    out
}

pub fn parse_markdown(md: &str) -> Vec<Block> {
    let mut md = md.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(m) = FRONT.find(&md)
        && FRONT_KEY.is_match(m.as_str())
    {
        md = md[m.end()..].to_string();
    }
    let lines: Vec<&str> = md.split('\n').collect();
    let mut blocks: Vec<Block> = Vec::new();
    let mut toggles: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i];
        if trim(raw).is_empty() {
            i += 1;
            continue;
        }
        let ind = raw.chars().take_while(|&c| c == ' ').count() / 2;
        let line = trim(raw);
        let base = toggles.last().map_or(0, |t| t + 1);
        let indent = ind.max(base);
        let mut at = |kind: &str, attrs: Value, text: Delta| {
            let mut attrs = attrs.as_object().cloned().unwrap_or_default();
            if indent > 0 {
                attrs.insert("indent".into(), indent.into());
            }
            blocks.push(Block {
                kind: kind.into(),
                attrs,
                text,
            });
        };
        if line == ":::" && !toggles.is_empty() {
            toggles.pop();
            i += 1;
            continue;
        }
        if let Some(m) = DIRECTIVE
            .captures(line)
            .filter(|m| ["callout", "toggle", "file", "doc", "tasks", "image"].contains(&&m[1]))
        {
            let (kind, arg) = (&m[1], &m[2]);
            if kind == "toggle" {
                at("toggle", json!({}), parse_inline(arg));
                toggles.push(indent);
                i += 1;
                continue;
            }
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && trim(lines[i]) != ":::" {
                body.push(trim(lines[i]).to_string());
                i += 1;
            }
            i += 1;
            let parsed = || serde_json::from_str::<Value>(arg).unwrap_or(json!({}));
            match kind {
                "callout" => at(
                    "callout",
                    json!({"icon": if arg.is_empty() { "💡" } else { arg }}),
                    parse_inline(&join_lines(&body)),
                ),
                "file" => at("file", parsed(), vec![]),
                "doc" => at("doc_link", parsed(), vec![]),
                "tasks" => at("task_list", parsed(), vec![]),
                _ => {}
            }
            continue;
        }
        if let Some(m) = FENCE.captures(line) {
            let fence = &m[1];
            let mut body: Vec<&str> = Vec::new();
            i += 1;
            let pad = "  ".repeat(ind);
            while i < lines.len() && trim(lines[i]) != fence {
                body.push(lines[i].strip_prefix(pad.as_str()).unwrap_or_else(|| trim_start(lines[i])));
                i += 1;
            }
            i += 1;
            let lang = trim(&m[2]);
            let text = if body.is_empty() {
                vec![]
            } else {
                vec![Op {
                    insert: body.join("\n").into(),
                    attributes: Attrs::new(),
                }]
            };
            at(
                "code",
                if lang.is_empty() {
                    json!({})
                } else {
                    json!({"language": lang})
                },
                text,
            );
            continue;
        }
        if DIVIDER.is_match(line) {
            at("divider", json!({}), vec![]);
            i += 1;
            continue;
        }
        if let Some(m) = HEADING.captures(line) {
            at(
                "heading",
                json!({"level": m[1].len().min(3)}),
                parse_inline(&HEADING_END.replace(&m[2], "")),
            );
            i += 1;
            continue;
        }
        let group = |m: &regex::Captures, n: usize| m.get(n).map_or(String::new(), |g| g.as_str().to_string());
        if let Some(m) = CHECK.captures(line) {
            at("check", json!({"checked": &m[1] != " "}), parse_inline(&group(&m, 2)));
            i += 1;
            continue;
        }
        if let Some(m) = BULLET.captures(line) {
            at("bullet", json!({}), parse_inline(&group(&m, 1)));
            i += 1;
            continue;
        }
        if let Some(m) = NUMBERED.captures(line) {
            at("numbered", json!({}), parse_inline(&group(&m, 1)));
            i += 1;
            continue;
        }
        if line.starts_with('>') {
            let mut body = Vec::new();
            while i < lines.len() && trim(lines[i]).starts_with('>') {
                body.push(QUOTE.replace(trim(lines[i]), "").into_owned());
                i += 1;
            }
            at("quote", json!({}), parse_inline(&join_lines(&body)));
            continue;
        }
        if let Some(m) = IMAGE.captures(line) {
            let src = &m[2];
            let alt = UNESCAPE.replace_all(&m[1], "$1").into_owned();
            let attrs = match src.strip_prefix("attachment:") {
                Some(id) => json!({"attachmentId": if id.is_empty() { Value::Null } else { id.into() }, "alt": alt}),
                None => json!({"src": src, "alt": alt}),
            };
            at("image", attrs, vec![]);
            i += 1;
            continue;
        }
        if line.starts_with('|') && i + 1 < lines.len() && TABLE_RULE.is_match(trim(lines[i + 1])) {
            let mut rows = vec![table_cells(line)];
            i += 2;
            while i < lines.len() && trim(lines[i]).starts_with('|') {
                rows.push(table_cells(lines[i]));
                i += 1;
            }
            at("table", json!({"rows": rows}), vec![]);
            continue;
        }
        if line == "<br>" || line == "\\<br>" {
            at(
                "paragraph",
                json!({}),
                if line == "<br>" { vec![] } else { parse_inline("<br>") },
            );
            i += 1;
            continue;
        }
        let mut body = vec![line.to_string()];
        i += 1;
        while i < lines.len() && !trim(lines[i]).is_empty() && !STARTS_BLOCK.is_match(trim(lines[i])) {
            body.push(trim(lines[i]).to_string());
            i += 1;
        }
        at("paragraph", json!({}), parse_inline(&join_lines(&body)));
    }
    blocks
}
