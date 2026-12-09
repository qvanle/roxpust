//! Markdown to PDF through Typst, in process (card #225, P0 #177). User text goes into the Typst source only as string
//! literals, so none of it is evaluated; the world serves the main source and that export's own checked images, and
//! nothing else (no file system, packages or network). The DejaVu fonts are built into the binary so Vietnamese is
//! drawn the same everywhere.
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration, Smart};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::visualize::{ExchangeFormat, RasterImage};
use typst::{Library, LibraryExt, World};

/// Typst refuses deeply nested content; lists and quotes past this depth are drawn flat instead of failing.
const MAX_NEST: usize = 12;

static FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/DejaVuSans.ttf"),
    include_bytes!("../assets/fonts/DejaVuSans-Bold.ttf"),
    include_bytes!("../assets/fonts/DejaVuSans-Oblique.ttf"),
    include_bytes!("../assets/fonts/DejaVuSans-BoldOblique.ttf"),
    include_bytes!("../assets/fonts/DejaVuSansMono.ttf"),
];

struct Typst {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

static TYPST: LazyLock<Typst> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONTS.iter().flat_map(|b| Font::iter(Bytes::new(*b))).collect();
    Typst {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

/// One doc of an export: its title, its Markdown, and the bytes of the files it names, by attachment id.
pub struct Part {
    pub title: String,
    pub markdown: String,
    pub images: HashMap<String, (Vec<u8>, String)>,
}

/// The image's format, when its type is one Typst draws and its bytes decode.
fn checked(bytes: &[u8], mime: &str) -> Option<ExchangeFormat> {
    let format = match mime {
        "image/png" => ExchangeFormat::Png,
        "image/jpeg" => ExchangeFormat::Jpg,
        "image/gif" => ExchangeFormat::Gif,
        "image/webp" => ExchangeFormat::Webp,
        _ => return None,
    };
    RasterImage::new(Bytes::new(bytes.to_vec()), format, Smart::Auto)
        .ok()
        .map(|_| format)
}

fn extension(f: ExchangeFormat) -> &'static str {
    match f {
        ExchangeFormat::Png => "png",
        ExchangeFormat::Jpg => "jpg",
        ExchangeFormat::Gif => "gif",
        ExchangeFormat::Webp => "webp",
    }
}

/// The PDF, or why Typst could not make it.
pub fn render(parts: &[Part]) -> Result<Vec<u8>, String> {
    let mut files = Vec::new();
    let mut source = PREAMBLE.to_string();
    for (i, part) in parts.iter().enumerate() {
        let good: HashMap<&str, (ExchangeFormat, &Vec<u8>)> = part
            .images
            .iter()
            .filter_map(|(id, (bytes, mime))| checked(bytes, mime).map(|f| (id.as_str(), (f, bytes))))
            .collect();
        if i > 0 {
            source.push_str("#pagebreak()\n");
        }
        let prepared = prepare(&part.markdown, &|id| good.contains_key(id));
        markup(&mut source, &part.title, &prepared, &mut |id: &str| {
            let (format, bytes) = good.get(id)?;
            let path = format!("/img{}.{}", files.len(), extension(*format));
            files.push((file_id(&path), Bytes::new((*bytes).clone())));
            Some(path)
        });
    }
    let world = Job {
        main: Source::new(file_id("/main.typ"), source),
        files,
    };
    let compiled = typst::compile::<typst_layout::PagedDocument>(&world).output;
    let out = compiled
        .map_err(|errors| errors.iter().map(|e| e.message.to_string()).collect::<Vec<_>>().join("; "))
        .and_then(|document| {
            typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
                .map_err(|errors| errors.iter().map(|e| e.message.to_string()).collect::<Vec<_>>().join("; "))
        });
    // a long-lived server must not keep every export cached
    comemo::evict(0);
    out
}

fn file_id(path: &str) -> FileId {
    FileId::new(RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new(path).expect("a virtual path"),
    ))
}

struct Job {
    main: Source,
    files: Vec<(FileId, Bytes)>,
}

impl World for Job {
    fn library(&self) -> &LazyHash<Library> {
        &TYPST.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &TYPST.book
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, b)| b.clone())
            .ok_or(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<Font> {
        TYPST.fonts.get(index).cloned()
    }
    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

/// A Typst string literal: the only way user text enters the source.
fn lit(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Raw HTML is shown as text and only safe link schemes survive.
fn events(markdown: &str) -> impl Iterator<Item = Event<'_>> {
    Parser::new_ext(markdown, Options::ENABLE_TABLES).map(|e| match e {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        Event::Start(Tag::HtmlBlock) => Event::Start(Tag::Paragraph),
        Event::End(TagEnd::HtmlBlock) => Event::End(TagEnd::Paragraph),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let safe = ["http://", "https://", "mailto:", "/"]
                .iter()
                .any(|p| dest_url.starts_with(p));
            Event::Start(Tag::Link {
                link_type,
                dest_url: if safe { dest_url } else { CowStr::from("") },
                title,
                id,
            })
        }
        e => e,
    })
}

/// The app's own syntax made plain, as the prototype's DocExport does: file blocks become their names, images other
/// than the doc's own good files become their alt text (so nothing is fetched), mentions their names.
pub fn prepare(md: &str, own: &dyn Fn(&str) -> bool) -> String {
    use regex::{Captures, Regex};
    static FILE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^(\s*):::file (\{.*\})[ \t]*\n[ \t]*:::[ \t]*$").expect("a pattern"));
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""name"\s*:\s*"((?:[^"\\]|\\.)*)""#).expect("a pattern"));
    static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\(([^)\s]+)\)").expect("a pattern"));
    static MENTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"@\[([^\]]*)\]\((?:user|story|doc):[^)]*\)").expect("a pattern"));
    static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*:::[a-z_]*.*$\n?").expect("a pattern"));
    let md = FILE.replace_all(md, |c: &Captures| {
        let name = NAME
            .captures(&c[2])
            .map_or("file".to_string(), |n| n[1].replace("\\\"", "\""));
        format!("{}📎 {name}", &c[1])
    });
    let md = IMAGE.replace_all(&md, |c: &Captures| match c[2].strip_prefix("attachment:") {
        Some(id) if own(id) => c[0].to_string(),
        _ => c[1].to_string(),
    });
    let md = MENTION.replace_all(&md, "@$1");
    DIRECTIVE.replace_all(&md, "").into_owned()
}

// the same sizes and colours as the prototype's export CSS
const PREAMBLE: &str = r##"#set page(paper: "a4", margin: (x: 16mm, y: 18mm))
#set text(font: "DejaVu Sans", size: 10.5pt, fill: rgb("#1c1917"), fallback: false)
#set par(leading: 0.65em)
#show heading.where(level: 1): set text(16pt)
#show heading.where(level: 2): set text(13.5pt)
#show heading.where(level: 3): set text(12pt)
#show raw: set text(font: "DejaVu Sans Mono", size: 9pt)
#show raw.where(block: true): block.with(fill: rgb("#f5f5f4"), inset: 6pt, width: 100%)
#set table(stroke: 0.75pt + rgb("#d6d3d1"), inset: (x: 5pt, y: 3pt))
#set image(width: auto)
"##;

/// One doc's title and body as Typst markup; `image` gives the virtual path of a good image, by attachment id.
fn markup(s: &mut String, title: &str, md: &str, image: &mut dyn FnMut(&str) -> Option<String>) {
    let _ = writeln!(s, "#block(below: 10pt, text(20pt, weight: \"bold\", {}))", lit(title));
    let mut skipping = false; // inside an image: its alt text is not drawn
    let mut code: Option<String> = None;
    let mut nest: Vec<bool> = Vec::new(); // open lists and quotes; false = past the limit
    for e in events(md) {
        if skipping {
            if matches!(e, Event::End(TagEnd::Image)) {
                skipping = false;
            }
            continue;
        }
        match &e {
            Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => {
                nest.push(nest.len() < MAX_NEST);
                if nest.last() == Some(&false) {
                    continue;
                }
            }
            // the guard pops either way; only a level past the limit closes as a plain break
            Event::End(TagEnd::List(_) | TagEnd::BlockQuote(_)) if nest.pop() == Some(false) => {
                s.push_str("#parbreak();");
                continue;
            }
            Event::Start(Tag::Item) if nest.last() == Some(&false) => {
                s.push_str("#linebreak();#\"• \";");
                continue;
            }
            Event::End(TagEnd::Item) if nest.last() == Some(&false) => continue,
            _ => {}
        }
        match e {
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => s.push_str("#parbreak();"),
            Event::Start(Tag::Heading { level, .. }) => {
                let _ = write!(s, "#heading(level: {})[", level as u8);
            }
            Event::Start(Tag::Emphasis) => s.push_str("#emph["),
            Event::Start(Tag::Strong) => s.push_str("#strong["),
            Event::Start(Tag::Strikethrough) => s.push_str("#strike["),
            Event::Start(Tag::Link { dest_url, .. }) if !dest_url.is_empty() => {
                let _ = write!(s, "#link({})[", lit(&dest_url));
            }
            Event::Start(Tag::Link { .. }) => s.push_str("#["),
            Event::Start(Tag::BlockQuote(_)) => {
                s.push_str("#block(stroke: (left: 3pt + rgb(\"#d6d3d1\")), inset: (left: 8pt), text(fill: rgb(\"#57534e\"))[")
            }
            Event::End(TagEnd::BlockQuote(_)) => s.push_str("]);\n"),
            Event::Start(Tag::List(None)) => s.push_str("#list("),
            Event::Start(Tag::List(Some(n))) => {
                let _ = write!(s, "#enum(start: {n}, ");
            }
            Event::End(TagEnd::List(_)) => s.push_str(");\n"),
            Event::Start(Tag::Item) => s.push('['),
            Event::End(TagEnd::Item) => s.push_str("],"),
            Event::Start(Tag::Table(cols)) => {
                let _ = write!(s, "#table(columns: {}, ", cols.len().max(1));
            }
            Event::End(TagEnd::Table) => s.push_str(");\n"),
            Event::Start(Tag::TableCell) => s.push('['),
            Event::End(TagEnd::TableCell) => s.push_str("],"),
            Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
            Event::End(TagEnd::CodeBlock) => {
                let text = code.take().unwrap_or_default();
                let _ = writeln!(s, "#raw(block: true, {});", lit(text.trim_end()));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                if let Some(path) = dest_url.strip_prefix("attachment:").and_then(&mut *image) {
                    let _ = write!(s, "#block(image({}, width: 100%, fit: \"contain\"));", lit(&path));
                    skipping = true;
                }
                // otherwise the alt text that follows is drawn as text
            }
            Event::End(TagEnd::Heading(_) | TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link) => {
                s.push_str("];")
            }
            Event::Text(t) => match &mut code {
                Some(c) => c.push_str(&t),
                None => {
                    let _ = write!(s, "#{};", lit(&t));
                }
            },
            Event::Code(t) => {
                let _ = write!(s, "#raw({});", lit(&t));
            }
            Event::SoftBreak => s.push_str("#\" \";"),
            Event::HardBreak => s.push_str("#linebreak();"),
            Event::Rule => s.push_str("#line(length: 100%);\n"),
            _ => {}
        }
    }
    s.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41,
        0x54, 0x78, 0xda, 0x63, 0xfc, 0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn part(md: &str, images: &[(&str, &[u8], &str)]) -> Part {
        Part {
            title: "Sổ tay vận hành".into(),
            markdown: md.into(),
            images: images
                .iter()
                .map(|(id, b, m)| (id.to_string(), (b.to_vec(), m.to_string())))
                .collect(),
        }
    }

    fn text_of(pdf: &[u8]) -> String {
        String::from_utf8_lossy(pdf).into_owned()
    }

    #[test]
    fn vietnamese_text_and_an_image_make_a_pdf_with_embedded_dejavu() {
        let md = "# Đường ống\n\nThay van ở **tầng hầm**, _ngày_ mai.\n\n- một\n- hai\n\n| a | b |\n| --- | --- |\n| ế | ộ |\n\n![sơ đồ](attachment:img1)\n\n`code` and\n\n```\nlet x = 1;\n```\n";
        let pdf = render(&[part(md, &[("img1", PNG, "image/png")])]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let text = text_of(&pdf);
        assert!(text.contains("DejaVuSans"), "fonts are embedded");
        assert!(text.contains("/Image"), "the image is drawn");
    }

    #[test]
    fn user_text_is_never_evaluated() {
        let md = "#read(\"/etc/passwd\") and <script>alert(1)</script> and #pagebreak() \\ \" ]";
        assert!(render(&[part(md, &[])]).is_ok());
        let mut s = String::new();
        markup(&mut s, "#title", md, &mut |_| None);
        assert!(!s.contains("#read(\"/etc"), "{s}");
    }

    #[test]
    fn deep_nesting_is_drawn_flat_rather_than_failing() {
        let mut md = String::new();
        for depth in 0..60 {
            md.push_str(&format!("{}- level {depth}\n", "  ".repeat(depth)));
        }
        let mut quotes = String::new();
        for depth in 1..60 {
            quotes.push_str(&format!("{} quote {depth}\n", ">".repeat(depth)));
        }
        assert!(render(&[part(&md, &[]), part(&quotes, &[])]).is_ok());
    }

    #[test]
    fn a_bad_image_falls_back_to_its_alt_text() {
        let md = "![the diagram](attachment:bad) ![svg](attachment:svg) ![gone](attachment:nothing) ![web](https://x.test/a.png)";
        let pdf = render(&[part(
            md,
            &[("bad", b"not a png", "image/png"), ("svg", b"<svg/>", "image/svg+xml")],
        )])
        .unwrap();
        assert!(!text_of(&pdf).contains("/Subtype /Image"));
        let prepared = prepare(md, &|id| id == "good");
        assert_eq!(prepared, "the diagram svg gone web");
    }

    #[test]
    fn app_syntax_is_made_plain() {
        let md =
            ":::file {\"attachmentId\":\"a\",\"name\":\"plan.pdf\",\"size\":3}\n:::\n@[Mai](user:1) ok\n:::callout 💡\nhi\n:::\n";
        assert_eq!(prepare(md, &|_| false), "📎 plan.pdf\n@Mai ok\nhi\n");
    }
}
