//! Parse every `.pdf` under a directory and report success statistics.
//!
//! Usage: `cargo run -p pagella-pdf --example parse_corpus -- <dir> [--verbose]`

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pagella_pdf::Document;

fn collect_pdfs(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_pdfs(&path, out);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            out.push(path);
        }
    }
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(root) = args.next() else {
        eprintln!("usage: parse_corpus <dir> [--verbose]");
        return ExitCode::from(2);
    };
    let verbose = args.any(|arg| arg == "--verbose");
    let mut pdfs = Vec::new();
    collect_pdfs(Path::new(&root), &mut pdfs);
    pdfs.sort();

    let mut opened = 0usize;
    let mut page_ok = 0usize;
    let mut total_pages = 0usize;
    let mut encrypted = 0usize;
    let mut failures: Vec<(PathBuf, String)> = Vec::new();
    for path in &pdfs {
        let Ok(data) = std::fs::read(path) else {
            failures.push((path.clone(), "read error".to_owned()));
            continue;
        };
        match Document::open(data) {
            Ok(document) => {
                opened += 1;
                match document.pages() {
                    Ok(pages) => {
                        page_ok += 1;
                        total_pages += pages.len();
                    }
                    Err(error) => {
                        if verbose {
                            failures.push((path.clone(), format!("pages: {error}")));
                        }
                    }
                }
            }
            Err(pagella_pdf::PdfError::Encrypted) => {
                encrypted += 1;
            }
            Err(error) => {
                if verbose {
                    failures.push((path.clone(), format!("open: {error}")));
                }
            }
        }
    }
    let total = pdfs.len();
    let rate = if total == 0 {
        0.0
    } else {
        page_ok as f64 / total as f64 * 100.0
    };
    println!(
        "pdfs={total} opened={opened} pages_ok={page_ok} ({rate:.1}%) encrypted={encrypted} pages={total_pages}"
    );
    for (path, error) in failures.iter().take(20) {
        println!("FAIL {}: {error}", path.display());
    }
    if page_ok == 0 && total > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
