//! Renders a corpus directory and reports timing and failure statistics.
//!
//! Usage: render_corpus <dir> [max-files] [pages-per-file] [dpi]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Instant;

use pagella_pdf::Document;
use pagella_render::render_page;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let directory = args
        .first()
        .cloned()
        .unwrap_or_else(|| "corpus/files/pdfjs".to_owned());
    let max_files: usize = args
        .get(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let pages_per_file: usize = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(1);
    let dpi: u32 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(72);
    if std::env::var("PAGELLA_RENDER_DEBUG").is_err() {
        std::panic::set_hook(Box::new(|_| {}));
    }

    let mut files: Vec<PathBuf> = Vec::new();
    collect_pdfs(Path::new(&directory), &mut files);
    files.sort();
    files.truncate(max_files);

    let mut opened = 0usize;
    let mut failed_open = 0usize;
    let mut rendered_pages = 0usize;
    let mut render_failures = 0usize;
    let mut panics = 0usize;
    let mut empty_pages = 0usize;
    let mut durations: Vec<f64> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    let mut empty_list: Vec<String> = Vec::new();
    let mut slow_list: Vec<(f64, String)> = Vec::new();

    for path in &files {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                failed_open += 1;
                failures.push(format!("{}: read error: {error}", path.display()));
                continue;
            }
        };
        let document = match catch_unwind(AssertUnwindSafe(|| Document::open(data))) {
            Ok(Ok(document)) => document,
            Ok(Err(error)) => {
                failed_open += 1;
                failures.push(format!("{}: open: {error}", path.display()));
                continue;
            }
            Err(_) => {
                panics += 1;
                failures.push(format!("{}: panic in open", path.display()));
                continue;
            }
        };
        opened += 1;
        let pages = match catch_unwind(AssertUnwindSafe(|| document.pages())) {
            Ok(Ok(pages)) => pages,
            Ok(Err(error)) => {
                failures.push(format!("{}: pages: {error}", path.display()));
                continue;
            }
            Err(_) => {
                panics += 1;
                failures.push(format!("{}: panic in pages", path.display()));
                continue;
            }
        };
        for page in pages.iter().take(pages_per_file) {
            let started = Instant::now();
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                render_page(&document, page, f64::from(dpi))
            }));
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            durations.push(elapsed);
            if elapsed > 500.0 {
                slow_list.push((elapsed, format!("{} p{}", path.display(), page.index + 1)));
            }
            match outcome {
                Ok(Ok(image)) => {
                    rendered_pages += 1;
                    if image
                        .rgb
                        .chunks_exact(3)
                        .all(|pixel| pixel[0] == 255 && pixel[1] == 255 && pixel[2] == 255)
                    {
                        empty_pages += 1;
                        if empty_list.len() < 30 {
                            empty_list.push(format!("{} p{}", path.display(), page.index + 1));
                        }
                    }
                }
                Ok(Err(error)) => {
                    render_failures += 1;
                    failures.push(format!("{} p{}: {error}", path.display(), page.index + 1));
                }
                Err(_) => {
                    panics += 1;
                    failures.push(format!(
                        "{} p{}: panic in render",
                        path.display(),
                        page.index + 1
                    ));
                }
            }
        }
    }

    durations.sort_by(|a, b| a.total_cmp(b));
    let percentile = |p: f64| -> f64 {
        if durations.is_empty() {
            0.0
        } else {
            durations[((durations.len() - 1) as f64 * p).round() as usize]
        }
    };
    println!(
        "files={} opened={} failed_open={} rendered_pages={} render_failures={} panics={} empty_pages={}",
        files.len(),
        opened,
        failed_open,
        rendered_pages,
        render_failures,
        panics,
        empty_pages
    );
    println!(
        "page_ms: p50={:.2} p95={:.2} max={:.2}",
        percentile(0.5),
        percentile(0.95),
        durations.last().copied().unwrap_or(0.0)
    );
    for failure in failures.iter().take(30) {
        println!("FAIL {failure}");
    }
    if failures.len() > 30 {
        println!("... and {} more failures", failures.len() - 30);
    }
    if std::env::var("PAGELLA_RENDER_DETAIL").is_ok() {
        for item in &empty_list {
            println!("EMPTY {item}");
        }
        slow_list.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (elapsed, item) in slow_list.iter().take(20) {
            println!("SLOW {elapsed:.1}ms {item}");
        }
    }
}

fn collect_pdfs(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_pdfs(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "pdf") {
            files.push(path);
        }
    }
}
