//! Markdown to Typst markup to PDF, in process. All user text goes in as string literals, so none of it is evaluated,
//! and the world serves only the main source and the doc's own images: no file system, packages or network.
use crate::doc::{events, Fixture};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::fmt::Write;
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

// Typst refuses deeply nested content; lists and quotes past this depth are drawn flat instead of failing the export.
const MAX_NEST: usize = 12;
const FONTS: &str = "/usr/share/fonts/truetype/dejavu/";

pub struct Typst {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

impl Typst {
    pub fn new() -> Self {
        let fonts: Vec<Font> = ["DejaVuSans", "DejaVuSans-Bold", "DejaVuSans-Oblique", "DejaVuSans-BoldOblique", "DejaVuSansMono"]
            .iter()
            .flat_map(|n| Font::iter(Bytes::new(std::fs::read(format!("{FONTS}{n}.ttf")).unwrap())))
            .collect();
        Typst { library: LazyHash::new(Library::default()), book: LazyHash::new(FontBook::from_fonts(&fonts)), fonts }
    }

    pub fn pdf(&self, fx: &Fixture) -> Vec<u8> {
        let main = file_id("/main.typ");
        let mut images = Vec::new();
        let source = markup(fx, &mut images);
        let world = Job { t: self, main: Source::new(main, source), images: images.iter().map(|(p, id)| (file_id(p), Bytes::new(fx.images[id].clone()))).collect() };
        let document = typst::compile::<typst_layout::PagedDocument>(&world).output.expect("typst compile");
        let pdf = typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default()).expect("typst pdf");
        comemo::evict(0); // a long-lived server must not keep every export cached
        pdf
    }
}

fn file_id(path: &str) -> FileId {
    FileId::new(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).unwrap()))
}

struct Job<'a> {
    t: &'a Typst,
    main: Source,
    images: Vec<(FileId, Bytes)>,
}

impl World for Job<'_> {
    fn library(&self) -> &LazyHash<Library> { &self.t.library }
    fn book(&self) -> &LazyHash<FontBook> { &self.t.book }
    fn main(&self) -> FileId { self.main.id() }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() { Ok(self.main.clone()) } else { Err(FileError::AccessDenied) }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.images.iter().find(|(i, _)| *i == id).map(|(_, b)| b.clone()).ok_or(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<Font> { self.t.fonts.get(index).cloned() }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> { None }
}

fn lit(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => { o.push('\\'); o.push(c) }
            '\n' => o.push_str("\\n"),
            '\r' => {}
            '\t' => o.push_str("\\t"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn markup(fx: &Fixture, images: &mut Vec<(String, String)>) -> String {
    // the same sizes and colours as the CSS in DocExport
    let mut s = String::from(r##"#set page(paper: "a4", margin: (x: 16mm, y: 18mm))
#set text(font: "DejaVu Sans", size: 10.5pt, fill: rgb("#1c1917"), fallback: false)
#set par(leading: 0.65em)
#show heading.where(level: 1): set text(16pt)
#show heading.where(level: 2): set text(13.5pt)
#show heading.where(level: 3): set text(12pt)
#show raw: set text(font: "DejaVu Sans Mono", size: 9pt)
#show raw.where(block: true): block.with(fill: rgb("#f5f5f4"), inset: 6pt, width: 100%)
#set table(stroke: 0.75pt + rgb("#d6d3d1"), inset: (x: 5pt, y: 3pt))
"##);
    for (i, part) in fx.parts.iter().enumerate() {
        if i > 0 { s.push_str("#pagebreak()\n"); }
        writeln!(s, "#block(below: 10pt, text(20pt, weight: \"bold\", {}))", lit(&part.title)).unwrap();
        let (mut image, mut code): (u32, Option<String>) = (0, None);
        let mut nest: Vec<bool> = Vec::new(); // open lists and quotes; false = past the limit
        for e in events(&part.markdown) {
            if image > 0 {
                if matches!(e, Event::End(TagEnd::Image)) { image = 0; }
                continue;
            }
            match &e {
                Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => {
                    nest.push(nest.len() < MAX_NEST);
                    if nest.last() == Some(&false) { continue; }
                }
                Event::End(TagEnd::List(_) | TagEnd::BlockQuote(_)) => {
                    if nest.pop() == Some(false) { s.push_str("#parbreak();"); continue; }
                }
                Event::Start(Tag::Item) if nest.last() == Some(&false) => { s.push_str("#linebreak();#\"• \";"); continue; }
                Event::End(TagEnd::Item) if nest.last() == Some(&false) => continue,
                _ => {}
            }
            match e {
                Event::Start(Tag::Paragraph) => {}
                Event::End(TagEnd::Paragraph) => s.push_str("#parbreak();"),
                Event::Start(Tag::Heading { level, .. }) => write!(s, "#heading(level: {})[", level as u8).unwrap(),
                Event::Start(Tag::Emphasis) => s.push_str("#emph["),
                Event::Start(Tag::Strong) => s.push_str("#strong["),
                Event::Start(Tag::Link { dest_url, .. }) if !dest_url.is_empty() => write!(s, "#link({})[", lit(&dest_url)).unwrap(),
                Event::Start(Tag::Link { .. }) => s.push_str("#["),
                Event::Start(Tag::BlockQuote(_)) => s.push_str("#block(stroke: (left: 3pt + rgb(\"#d6d3d1\")), inset: (left: 8pt), text(fill: rgb(\"#57534e\"))["),
                Event::End(TagEnd::BlockQuote(_)) => s.push_str("]);\n"),
                Event::Start(Tag::List(None)) => s.push_str("#list("),
                Event::Start(Tag::List(Some(n))) => write!(s, "#enum(start: {n}, ").unwrap(),
                Event::End(TagEnd::List(_)) => s.push_str(");\n"),
                Event::Start(Tag::Item) => s.push('['),
                Event::End(TagEnd::Item) => s.push_str("],"),
                Event::Start(Tag::Table(cols)) => write!(s, "#table(columns: {}, ", cols.len()).unwrap(),
                Event::End(TagEnd::Table) => s.push_str(");\n"),
                Event::Start(Tag::TableHead) | Event::End(TagEnd::TableHead) | Event::Start(Tag::TableRow) | Event::End(TagEnd::TableRow) => {}
                Event::Start(Tag::TableCell) => s.push('['),
                Event::End(TagEnd::TableCell) => s.push_str("],"),
                Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
                Event::End(TagEnd::CodeBlock) => write!(s, "#raw(block: true, {});\n", lit(code.take().unwrap().trim_end())).unwrap(),
                Event::Start(Tag::Image { dest_url, .. }) => {
                    let path = format!("/img{}.png", images.len());
                    write!(s, "#image({});", lit(&path)).unwrap();
                    images.push((path, dest_url.trim_start_matches("attachment:").to_string()));
                    image = 1;
                }
                Event::End(TagEnd::Heading(_) | TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link) => s.push_str("];"),
                Event::Text(t) => match &mut code {
                    Some(c) => c.push_str(&t),
                    None => write!(s, "#{};", lit(&t)).unwrap(),
                },
                Event::Code(t) => write!(s, "#raw({});", lit(&t)).unwrap(),
                Event::SoftBreak => s.push_str("#\" \";"),
                Event::HardBreak => s.push_str("#linebreak();"),
                Event::Rule => s.push_str("#line(length: 100%);\n"),
                _ => {}
            }
        }
        s.push('\n');
    }
    s
}
