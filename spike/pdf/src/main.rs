//! Spike #177: the same export fixtures rendered to PDF by Typst (as a library) and by headless Chromium.
mod chrome;
mod doc;
mod typ;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A value from the container's cgroup, in MiB (0 outside Linux).
fn cgroup(file: &str, key: Option<&str>) -> u64 {
    let text = std::fs::read_to_string(format!("/sys/fs/cgroup/{file}")).unwrap_or_default();
    let n = match key {
        Some(k) => text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(' ')).unwrap_or("0"),
        None => text.trim(),
    };
    n.parse::<u64>().unwrap_or(0) / 1_048_576
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["render", engine, fixture, out, repeat, parallel] => {
            render(engine, fixture, out, repeat.parse().unwrap(), parallel.parse().unwrap()).await
        }
        ["verify", fixture, text] => std::process::exit(verify(fixture, text)),
        _ => panic!("render <typst|chrome> <fixture> <out.pdf> <repeat> <parallel> | verify <fixture> <pdftotext output>"),
    }
}

async fn render(engine: &str, fixture: &str, out: &str, repeat: usize, parallel: usize) {
    // anonymous memory sampled every 2 ms: memory.peak also counts file cache
    let peak_anon = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (p, s) = (peak_anon.clone(), stop.clone());
    let sampler = std::thread::spawn(move || {
        while !s.load(Ordering::Relaxed) {
            p.fetch_max(cgroup("memory.stat", Some("anon")), Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(2));
        }
    });

    let fx = Arc::new(doc::Fixture::load(fixture));
    let started = Instant::now();
    let engine = match engine {
        "typst" => Engine::Typst(Arc::new(typ::Typst::new())),
        "chrome" => Engine::Chrome(Arc::new(chrome::Chrome::launch().await)),
        e => panic!("unknown engine {e}"),
    };
    let pdf = engine.pdf(fx.clone()).await;
    let cold = started.elapsed();
    std::fs::write(out, &pdf).unwrap();

    let mut times = Vec::new();
    for _ in 0..repeat {
        let t = Instant::now();
        let jobs: Vec<_> = (0..parallel).map(|_| { let (e, f) = (engine.clone(), fx.clone()); tokio::spawn(async move { e.pdf(f).await }) }).collect();
        for j in jobs { j.await.unwrap(); }
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let idle = cgroup("memory.stat", Some("anon"));
    stop.store(true, Ordering::Relaxed);
    sampler.join().unwrap();
    println!(
        "  first export {:.0} ms; then median {:.0} ms for {parallel} at once ({repeat} rounds); pdf {} KB",
        cold.as_secs_f64() * 1000.0, times.get(times.len() / 2).copied().unwrap_or(0.0), pdf.len() / 1024
    );
    println!(
        "  memory: peak {} MiB (cgroup), peak anonymous {} MiB, anonymous when idle after {} MiB",
        cgroup("memory.peak", None), peak_anon.load(Ordering::Relaxed), idle
    );
}

#[derive(Clone)]
enum Engine {
    Typst(Arc<typ::Typst>),
    Chrome(Arc<chrome::Chrome>),
}

impl Engine {
    async fn pdf(&self, fx: Arc<doc::Fixture>) -> Vec<u8> {
        match self {
            Engine::Typst(t) => { let t = t.clone(); tokio::task::spawn_blocking(move || t.pdf(&fx)).await.unwrap() }
            Engine::Chrome(c) => c.pdf(&fx).await,
        }
    }
}

/// Every block of source text must be found, whole, in the extracted text. Whitespace is ignored because lines wrap.
fn verify(fixture: &str, text: &str) -> i32 {
    use unicode_normalization::UnicodeNormalization;
    // DejaVu has no paperclip (roxpro's file marker), so no engine can draw it; it is reported, not counted as a loss
    let squash = |s: &str| s.nfc().filter(|c| !c.is_whitespace() && !['\u{ad}', '📎', '•'].contains(c)).collect::<String>();
    let fx = doc::Fixture::load(fixture);
    let got = squash(&std::fs::read_to_string(text).unwrap());
    let want: Vec<String> = fx.expected().iter().map(|s| squash(s)).filter(|s| !s.is_empty()).collect();
    let missing: Vec<&String> = want.iter().filter(|s| !got.contains(s.as_str())).collect();
    let letters = want.iter().flat_map(|s| s.chars()).filter(|c| !c.is_ascii() && c.is_alphabetic()).count();
    println!("  text: {} of {} blocks found whole ({letters} non-ASCII letters expected)", want.len() - missing.len(), want.len());
    if fx.parts.iter().any(|p| p.markdown.contains('📎')) {
        println!("  note: 📎 before a file name has no glyph in DejaVu Sans");
    }
    for m in missing.iter().take(6) {
        println!("    missing: {}", m.chars().take(90).collect::<String>());
    }
    i32::from(!missing.is_empty())
}
