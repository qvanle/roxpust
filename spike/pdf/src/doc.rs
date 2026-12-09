//! The fixture, and the preparation roxpro's DocExport does before rendering.
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use regex::{Captures, Regex};
use std::collections::HashMap;

#[derive(serde::Deserialize)]
struct Raw {
    parts: Vec<Part>,
    #[serde(default)]
    images: HashMap<String, String>, // attachment id -> file beside the fixture
}

#[derive(serde::Deserialize)]
pub struct Part {
    pub title: String,
    pub markdown: String,
}

pub struct Fixture {
    pub parts: Vec<Part>,
    pub images: HashMap<String, Vec<u8>>, // attachment id -> PNG
}

impl Fixture {
    pub fn load(path: &str) -> Self {
        let raw: Raw = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let dir = std::path::Path::new(path).parent().unwrap();
        let images: HashMap<_, _> = raw.images.into_iter().map(|(id, f)| (id, std::fs::read(dir.join(f)).unwrap())).collect();
        let mut parts = raw.parts;
        for p in &mut parts {
            p.markdown = prepare(&p.markdown, &images);
        }
        Fixture { parts, images }
    }

    /// The visible text of the export, one entry per block (per line for code).
    pub fn expected(&self) -> Vec<String> {
        let mut out = Vec::new();
        for part in &self.parts {
            out.push(part.title.clone());
            let mut buf = String::new();
            let (mut code, mut image) = (false, false);
            let flush = |buf: &mut String, out: &mut Vec<String>| out.push(std::mem::take(buf));
            for e in events(&part.markdown) {
                match e {
                    Event::Start(Tag::Image { .. }) => image = true,
                    Event::End(TagEnd::Image) => image = false,
                    Event::Start(Tag::CodeBlock(_)) => { flush(&mut buf, &mut out); code = true }
                    Event::End(TagEnd::CodeBlock) => code = false,
                    Event::Text(t) if code => out.extend(t.lines().map(str::to_owned)),
                    Event::Text(t) | Event::Code(t) if !image => buf.push_str(&t),
                    Event::SoftBreak | Event::HardBreak => buf.push(' '),
                    Event::Start(Tag::Emphasis | Tag::Strong | Tag::Link { .. }) => {}
                    Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link) => {}
                    Event::Start(_) | Event::End(_) | Event::Rule => flush(&mut buf, &mut out),
                    _ => {}
                }
            }
            flush(&mut buf, &mut out);
        }
        out
    }
}

/// Raw HTML is shown as text (DocExport uses escapeHtml) and only safe link schemes survive.
pub fn events(markdown: &str) -> impl Iterator<Item = Event<'_>> {
    Parser::new_ext(markdown, Options::ENABLE_TABLES).map(|e| match e {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        Event::Start(Tag::HtmlBlock) => Event::Start(Tag::Paragraph),
        Event::End(TagEnd::HtmlBlock) => Event::End(TagEnd::Paragraph),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            let safe = ["http://", "https://", "mailto:", "/"].iter().any(|p| dest_url.starts_with(p));
            Event::Start(Tag::Link { link_type, dest_url: if safe { dest_url } else { CowStr::from("") }, title, id })
        }
        e => e,
    })
}

fn prepare(md: &str, images: &HashMap<String, Vec<u8>>) -> String {
    let re = |s: &str| Regex::new(s).unwrap();
    let name = re(r#""name"\s*:\s*"((?:[^"\\]|\\.)*)""#);
    let md = re(r"(?m)^(\s*):::file (\{.*\})\s*\n\s*:::\s*$").replace_all(md, |c: &Captures| {
        format!("{}📎 {}", &c[1], name.captures(&c[2]).map_or("file".into(), |n| n[1].to_string()))
    });
    // only the doc's own files are drawn; every other image becomes its alt text, so nothing is fetched
    let md = re(r"!\[([^\]]*)\]\(([^)\s]+)\)").replace_all(&md, |c: &Captures| match c[2].strip_prefix("attachment:") {
        Some(id) if images.contains_key(id) => c[0].to_string(),
        _ => c[1].to_string(),
    });
    let md = re(r"@\[([^\]]*)\]\((?:user|story|doc):[^)]*\)").replace_all(&md, "@$1");
    re(r"(?m)^\s*:::[a-z_]*.*$\n?").replace_all(&md, "").into_owned()
}
