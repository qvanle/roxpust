//! #178: can Meilisearch do what roxpro's OpenSearch index does? `load` fills an index, `check` asks it.
use meilisearch_sdk::{client::Client, indexes::Index, search::Selectors, settings::Settings, settings::TypoToleranceSettings};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const PRE: &str = "\u{1}";
const POST: &str = "\u{2}";

/// The fields of roxpro's SearchSource.Entry that the index holds.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    kind: String,
    project_id: String,
    r#type: String,
    title: String,
    body: String,
    status: Option<String>,
    author: String,
    archived: bool,
    r#ref: Option<String>,
    number: Option<u32>,
    updated_at: i64,
}

fn entry(id: &str, project: &str, r#type: &str, title: &str, body: &str) -> Entry {
    Entry { id: id.into(), kind: "doc".into(), project_id: project.into(), r#type: r#type.into(), title: title.into(), body: body.into(), author: "member1".into(), ..Entry::default() }
}

// ------------------------------------------------------------------ data

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
}
const VI: &str = "đội vận hành kiểm tra đường truyền hồ sơ khách hàng báo cáo tuần kế hoạch triển khai máy chủ sao lưu dữ liệu quy trình phê duyệt ngân sách dự án tiến độ sản phẩm người dùng hệ thống bảo mật mật khẩu tài khoản đăng nhập lỗi sửa chữa nâng cấp phiên bản thử nghiệm đánh giá rủi ro hợp đồng nhà cung cấp thanh toán hoá đơn lịch họp biên bản mục tiêu quý chiến lược thị trường doanh thu chi phí nhân sự tuyển dụng đào tạo";
const EN: &str = "the team checks disks and network links before each release deploy server backup restore database migration review budget project sprint story task owner member admin report weekly plan roadmap risk vendor invoice meeting notes goal quarter strategy market revenue cost hiring training incident alert dashboard latency error retry queue cache token session password login upgrade version test";

fn prose(r: &mut Rng, words: usize) -> String {
    let (vi, en): (Vec<&str>, Vec<&str>) = (VI.split(' ').collect(), EN.split(' ').collect());
    let mut out = String::new();
    let mut vietnamese = r.below(2) == 0;
    for i in 0..words {
        if i % 12 == 0 { vietnamese = r.below(2) == 0; }
        let list = if vietnamese { &vi } else { &en };
        let w = list[r.below(list.len())];
        out.push_str(w);
        out.push_str(if i % 12 == 11 { ".\n" } else { " " });
    }
    out
}

/// What AC-2.7 and the card's requirements look for.
fn fixtures() -> Vec<Entry> {
    let mut f = vec![
        Entry { status: Some("ratified".into()), ..entry("runbooks", "alpha", "tactic", "Runbooks", "How the team runs the platform.") },
        entry("notes", "alpha", "free", "Notes", "Meeting notes.\n\nKeep the runbook for disks close."),
        entry("beta-rb", "beta", "free", "Beta runbook", "runbook"),
        Entry { status: Some("draft".into()), ..entry("cycle15", "alpha", "cycle", "Cycle 15", "Follow the runbooks.") },
        Entry { status: Some("draft".into()), ..entry("mine", "alpha", "free", "Mine narrowlz3k9a1x", "narrowlz3k9a1x runbooks") },
        Entry { archived: true, ..entry("old", "alpha", "free", "Old narrowlz3k9a1x", "narrowlz3k9a1x") },
        // words from earlier test runs, one character apart
        entry("earlier1", "alpha", "free", "Mine narrowlz3k9a2x", "narrowlz3k9a2x"),
        entry("earlier2", "alpha", "free", "Mine narrowlz3k8a1x", "narrowlz3k8a1x"),
        entry("zebra", "alpha", "free", "Zoo", "typed here: zebrafishlz3kq7"),
        entry("zebra2", "alpha", "free", "Zoo before", "typed here: zebrafishlz3kq9"),
        entry("vi-marks", "alpha", "free", "Sổ tay mạng", "Kiểm tra đường truyền Đà Nẵng mỗi sáng. Xylophone một."),
        entry("vi-plain", "alpha", "free", "Network log", "Kiem tra duong truyen Da Nang moi sang. Xylophone hai."),
        entry("title-hit", "alpha", "free", "Quy trình khôi phục quokka", "Một trang ngắn."),
        entry("body-hit", "alpha", "free", "Ghi chú linh tinh", "quokka quokka quokka. khôi phục quokka, quy trình khôi phục quokka."),
        entry("half-title", "alpha", "free", "Platypus", "Unrelated."),
        entry("both-body", "alpha", "free", "Misc", "The platypus migration happens on Friday."),
    ];
    let mut story = |n: u32, title: &str| {
        f.push(Entry { kind: "story".into(), r#ref: Some(format!("ALP-{n}")), number: Some(n), ..entry(&format!("story-{n}"), "alpha", "story", title, "Short story.") });
    };
    story(90001, "Rotate the certificates");
    story(9000, "Another story");
    f
}

fn corpus(docs: usize, stories: usize) -> Vec<Entry> {
    let mut r = Rng(178);
    let mut out = fixtures();
    let types = ["free", "free", "free", "tactic", "plan", "cycle", "strategy"];
    let authors = ["member1", "owner1", "admin1", "member2"];
    for i in 0..docs {
        // the n1 load test's titles: 100 roots of 99 children
        let title = if i % 100 == 0 { format!("Root {}", i / 100 + 1) } else { format!("Root {}.{}", i / 100 + 1, i % 100) };
        let words = 40 + r.below(500);
        out.push(Entry {
            status: Some(["draft", "ratified"][r.below(2)].into()), author: authors[r.below(4)].into(), archived: r.below(20) == 0 && i != 4107, updated_at: i as i64,
            ..entry(&format!("doc-{i}"), "alpha", types[r.below(types.len())], &title, &format!("# Heading\n\n{}", prose(&mut r, words)))
        });
    }
    for i in 0..stories {
        let (t, b) = (4 + r.below(8), 20 + r.below(120));
        let title = prose(&mut r, t).trim().to_string();
        out.push(Entry {
            kind: "story".into(), r#ref: Some(format!("ALP-{}", i + 1)), number: Some(i as u32 + 1), status: Some(["todo", "doing", "done"][r.below(3)].into()),
            author: authors[r.below(4)].into(), updated_at: i as i64,
            ..entry(&format!("st-{i}"), "alpha", "story", &title, &prose(&mut r, b))
        });
    }
    out
}

// ------------------------------------------------------------------ index

/// `tuned` is what roxpust would set. `default`: Meilisearch's own rules. `notypo`: tuned, with typo tolerance off.
fn settings(variant: &str) -> Settings {
    let tuned = variant != "default";
    let s = Settings::new()
        .with_searchable_attributes(["ref", "title", "body"])
        .with_filterable_attributes(["projectId", "type", "status", "author", "archived", "kind", "number"])
        .with_sortable_attributes(["updatedAt"]);
    let rules: &[&str] = if tuned { &["words", "typo", "proximity", "attributeRank", "sort", "wordPosition", "exactness"] }
        else { &["words", "typo", "proximity", "attribute", "sort", "exactness"] };
    s.with_ranking_rules(rules.iter().copied()).with_typo_tolerance(TypoToleranceSettings {
        enabled: Some(variant != "notypo"), disable_on_attributes: Some(vec![]), disable_on_words: Some(vec![]), min_word_size_for_typos: None,
        disable_on_numbers: Some(tuned),
    })
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

async fn done(client: &Client, task: meilisearch_sdk::task_info::TaskInfo) -> Res<()> {
    let t = task.wait_for_completion(client, Some(Duration::from_millis(20)), Some(Duration::from_secs(900))).await?;
    if t.is_failure() { return Err(format!("task failed: {t:?}").into()); }
    Ok(())
}

async fn load(client: &Client, docs: usize, stories: usize) -> Res<()> {
    // built beside the live index and swapped in, as the alias switch does today
    let next = client.index("entries_next");
    let _ = done(client, next.delete().await?).await;
    done(client, client.create_index("entries_next", Some("id")).await?).await?;
    let next = client.index("entries_next");
    done(client, next.set_settings(&settings("tuned")).await?).await?;
    let all = corpus(docs, stories);
    let bytes: usize = all.iter().map(|e| e.title.len() + e.body.len()).sum();
    let start = Instant::now();
    for chunk in all.chunks(2000) { done(client, next.add_documents(chunk, Some("id")).await?).await?; }
    println!("indexed {} entries ({:.1} MB of title and body) in {:.1} s", all.len(), bytes as f64 / 1e6, start.elapsed().as_secs_f64());
    if client.get_index("entries").await.is_err() { done(client, client.create_index("entries", Some("id")).await?).await?; }
    let swap = meilisearch_sdk::client::SwapIndexes { indexes: ("entries".into(), "entries_next".into()), rename: None };
    done(client, client.swap_indexes([&swap]).await?).await?;
    done(client, client.index("entries_next").delete().await?).await?;
    println!("swapped in as `entries`");
    Ok(())
}

// ------------------------------------------------------------------ queries

struct Hit { id: String, snippet: Vec<(String, bool)>, body: String }

/// The backend's SnippetPart list: plain parts and highlighted parts.
fn parts(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(s) = rest.find(PRE) {
        out.push((rest[..s].to_string(), false));
        let after = &rest[s + 1..];
        let e = after.find(POST).unwrap_or(after.len());
        out.push((after[..e].to_string(), true));
        rest = after.get(e + 1..).unwrap_or("");
    }
    out.push((rest.to_string(), false));
    out.retain(|(t, _)| !t.is_empty());
    out
}

async fn search(index: &Index, q: &str, filter: &str) -> Res<Vec<Hit>> {
    let r = index.search().with_query(q).with_filter(filter).with_limit(40)
        .with_attributes_to_crop(Selectors::Some(&[("body", None)])).with_crop_length(30).with_crop_marker("…")
        .with_attributes_to_highlight(Selectors::Some(&["body"])).with_highlight_pre_tag(PRE).with_highlight_post_tag(POST)
        .execute::<Entry>().await?;
    Ok(r.hits.into_iter().map(|h| {
        let body = h.formatted_result.as_ref().and_then(|f| f.get("body")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        Hit { id: h.result.id, snippet: parts(&body), body: h.result.body }
    }).collect())
}

const ALPHA: &str = "projectId = alpha AND archived = false";
fn ids(h: &[Hit]) -> Vec<&str> { h.iter().map(|h| h.id.as_str()).collect() }
fn marked(h: &Hit) -> Vec<&str> { h.snippet.iter().filter(|p| p.1).map(|p| p.0.as_str()).collect() }

struct Report { failed: usize }
impl Report {
    fn check(&mut self, ok: bool, name: &str, detail: impl std::fmt::Debug) {
        if ok { println!("PASS {name}"); } else { self.failed += 1; println!("FAIL {name}: {detail:?}"); }
    }
}

async fn queries(index: &Index) -> Res<usize> {
    let mut r = Report { failed: 0 };
    let a = |q: &'static str| search(index, q, ALPHA);

    // R1: with and without marks, both ways
    for (q, name) in [("duong truyen", "no marks"), ("đường truyền", "marks"), ("ĐƯỜNG TRUYỀN", "upper case"), ("da nang", "d finds Đ"), ("Đà Nẵng", "Đ finds D"),
        ("đường truyền xylophone", "marks, narrowed"), ("du\u{31b}o\u{31b}\u{300}ng truye\u{302}\u{300}n", "decomposed (NFD)")] {
        let h = search(index, &format!("{q} xylophone"), ALPHA).await?;
        let top: Vec<&str> = ids(&h).into_iter().take(2).collect();
        r.check(top.contains(&"vi-marks") && top.contains(&"vi-plain"), &format!("R1 {name} ({q}) finds the marked and the unmarked doc"), top);
    }
    let h = a("duong truyen xylophone").await?;
    let m = h.iter().find(|h| h.id == "vi-marks").map(marked).unwrap_or_default();
    r.check(m.iter().any(|w| w.contains("đường")), "R1 an unmarked query highlights the marked word", &m);

    // R2: the title wins
    for q in ["quokka", "khoi phuc quokka", "quy trinh quokka"] {
        let h = search(index, q, ALPHA).await?;
        r.check(ids(&h).first() == Some(&"title-hit") && ids(&h).contains(&"body-hit"), &format!("R2 title match above a body that repeats the words ({q})"), &ids(&h)[..h.len().min(3)]);
    }
    let h = a("platypus migration").await?;
    println!("note R2 `platypus migration`: title with one word, body with both, order {:?}", &ids(&h)[..h.len().min(2)]);

    // AC-2.7.1
    let h = a("runbook").await?;
    r.check(ids(&h).first() == Some(&"runbooks"), "AC-2.7.1 `runbook`: Runbooks first", &ids(&h)[..h.len().min(3)]);
    r.check(!ids(&h).contains(&"beta-rb"), "AC-2.7.1 nothing from beta", ids(&h));
    let h = a("runbooks").await?;
    r.check(ids(&h).first() == Some(&"runbooks"), "AC-2.7.1 `runbooks` (plural): Runbooks first", &ids(&h)[..h.len().min(3)]);
    r.check(ids(&h).contains(&"notes"), "AC-2.7.1 the plural finds the singular in Notes", &ids(&h)[..h.len().min(8)]);
    // Notes among 30,000 entries: it must be on the first page of 20
    let h = a("runbook disks").await?;
    let notes = h.iter().find(|h| h.id == "notes");
    r.check(notes.is_some_and(|n| marked(n).iter().any(|w| w.to_lowercase().starts_with("runbook"))), "R3 Notes has a highlighted snippet", notes.map(|n| &n.snippet));
    let joined: String = notes.map(|n| n.snippet.iter().map(|p| p.0.as_str()).collect()).unwrap_or_default();
    r.check(notes.is_some_and(|n| n.body.contains(joined.trim_matches('…'))), "R3 the snippet parts join back to the text", &joined);
    let long = a("sao luu du lieu").await?;
    let longest = long.iter().map(|h| h.snippet.iter().map(|p| p.0.chars().count()).sum::<usize>()).max().unwrap_or(0);
    println!("note R3 longest snippet for a long body, cropped to 30 words: {longest} characters (OpenSearch: about 160)");

    // AC-2.7.2: filters
    let h = search(index, "runbooks", &format!("{ALPHA} AND type = tactic AND status = ratified")).await?;
    r.check(ids(&h).first() == Some(&"runbooks"), "R3 filter type and status", &ids(&h)[..h.len().min(3)]);
    let h = search(index, "runbooks", &format!("{ALPHA} AND status = draft")).await?;
    r.check(!ids(&h).contains(&"runbooks") && !h.is_empty(), "R3 filter Draft leaves out the ratified doc", &ids(&h)[..h.len().min(3)]);
    let w = "narrowlz3k9a1x";
    let h = a(w).await?;
    r.check(ids(&h).first() == Some(&"mine"), "AC-2.7.2 a unique word: its doc first", ids(&h));
    if h.len() > 1 { println!("note the unique word also returns near spellings: {:?}", &ids(&h)[1..]); }
    let h = search(index, w, "projectId = alpha AND archived = true").await?;
    r.check(ids(&h) == ["old"], "R3 filter archived", ids(&h));
    let h = search(index, w, &format!("{ALPHA} AND author = member1")).await?;
    r.check(ids(&h).first() == Some(&"mine"), "R3 filter author", ids(&h));
    let h = search(index, w, &format!("{ALPHA} AND author = owner1")).await?;
    r.check(h.is_empty(), "AC-2.7.2 another author: nothing found", ids(&h));
    let h = search(index, "runbook", "projectId = beta AND archived = false").await?;
    r.check(ids(&h) == ["beta-rb"], "R3 filter project", ids(&h));
    // AC-2.7.3
    let h = a("zebrafishlz3kq7").await?;
    r.check(ids(&h).first() == Some(&"zebra"), "AC-2.7.3 a typed word: its doc first", ids(&h));
    if h.len() > 1 { println!("note the typed word also returns near spellings: {:?}", &ids(&h)[1..]); }

    // story references (the controller's ref boost)
    for q in ["ALP-90001", "alp-90001"] {
        let h = search(index, q, ALPHA).await?;
        r.check(ids(&h).first() == Some(&"story-90001"), &format!("ref {q}: that story first"), &ids(&h)[..h.len().min(3)]);
    }
    let h = a("ALP-9000").await?;
    r.check(ids(&h).first() == Some(&"story-9000"), "ref ALP-9000 beats ALP-90001 and other prefixes", &ids(&h)[..h.len().min(3)]);

    // the n1 queries
    let h = a("Root 42.7").await?;
    r.check(h.first().is_some_and(|h| h.id == "doc-4107"), "n1 `Root 42.7`: that doc first", &ids(&h)[..h.len().min(3)]);

    // no stemmer: a plural finds its singular only through typo tolerance, which needs 5 letters
    for (plural, id) in [("disks", "notes"), ("zoos", "zebra")] {
        let h = search(index, plural, ALPHA).await?;
        println!("note plural `{plural}` finds the singular: {}", ids(&h).contains(&id));
    }
    let h = a("runbok").await?;
    println!("note typo `runbok`: first hit {:?}", ids(&h).first());
    Ok(r.failed)
}

fn percentile(mut ms: Vec<f64>, p: f64) -> f64 {
    ms.sort_by(f64::total_cmp);
    ms[((p * ms.len() as f64) as usize).min(ms.len() - 1)]
}

async fn latency(client: &Client, index: &Index) -> Res<()> {
    let mix = |i: usize| match i % 8 {
        0 => format!("Root {}", 1 + i % 100), 1 => format!("{}.{}", 1 + i % 100, 1 + i % 99), 2 => "heading text".into(), 3 => "Body".into(),
        4 => "runbook".into(), 5 => "đường truyền".into(), 6 => "ke hoach trien khai may chu".into(), _ => "the team checks disks before release".into(),
    };
    for clients in [1usize, 10] {
        let mut tasks = Vec::new();
        for c in 0..clients {
            let index = index.clone();
            let queries: Vec<String> = (0..400 / clients).map(|i| mix(c * 400 + i)).collect();
            tasks.push(tokio::spawn(async move {
                let mut ms = Vec::new();
                for q in queries {
                    let t = Instant::now();
                    search(&index, &q, ALPHA).await.expect("search");
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                ms
            }));
        }
        let mut ms = Vec::new();
        for t in tasks { ms.extend(t.await?); }
        let p95 = percentile(ms.clone(), 0.95);
        println!("{} R4 latency, {clients} at a time, {} queries: p50 {:.0} ms, p95 {:.0} ms, max {:.0} ms (target p95 500 ms)",
            if p95 < 500.0 { "PASS" } else { "FAIL" }, ms.len(), percentile(ms.clone(), 0.5), p95, percentile(ms, 1.0));
    }
    // AC-2.7.3: searchable within 10 s of the write
    let mut waits = Vec::new();
    for i in 0..10 {
        let w = format!("freshword{i}qz{}", std::process::id());
        let t = Instant::now();
        done(client, index.add_or_replace(&[entry(&format!("fresh-{i}"), "alpha", "free", "Fresh", &w)], Some("id")).await?).await?;
        while search(index, &w, ALPHA).await?.is_empty() { tokio::time::sleep(Duration::from_millis(10)).await; }
        waits.push(t.elapsed().as_secs_f64() * 1000.0);
        done(client, index.delete_document(format!("fresh-{i}")).await?).await?;
    }
    println!("one entry written to searchable: median {:.0} ms, worst {:.0} ms", percentile(waits.clone(), 0.5), percentile(waits, 1.0));
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let url = std::env::var("MEILI_URL").unwrap_or_else(|_| "http://127.0.0.1:7701".into());
    let client = Client::new(url, Some(std::env::var("MEILI_KEY").unwrap_or_else(|_| "spike-key-not-secret".into())))?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let index = client.index("entries");
    match args.first().map(String::as_str) {
        Some("load") => load(&client, 10_000, 20_000).await?,
        Some("settings") => done(&client, index.set_settings(&settings(args.get(1).map_or("tuned", String::as_str))).await?).await?,
        Some("check") => println!("{} checks failed", queries(&index).await?),
        Some("latency") => latency(&client, &index).await?,
        _ => return Err("usage: search-spike load | settings [tuned|default|notypo] | check | latency".into()),
    }
    Ok(())
}
