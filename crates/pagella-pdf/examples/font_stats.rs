//! Tally font types and embedded font programs across a directory of PDFs.
//! Usage: `cargo run -p pagella-pdf --example font_stats -- <dir>`

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

use pagella_pdf::{Document, Object};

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

fn main() {
    let root = env::args()
        .nth(1)
        .unwrap_or_else(|| "corpus/files/pdfjs".to_owned());
    let mut pdfs = Vec::new();
    collect_pdfs(Path::new(&root), &mut pdfs);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in &pdfs {
        let Ok(data) = std::fs::read(path) else {
            continue;
        };
        let Ok(doc) = Document::open(data) else {
            continue;
        };
        let Ok(pages) = doc.pages() else { continue };
        for page in pages {
            let Some(fonts) = page.resources.get("Font") else {
                continue;
            };
            let Object::Dict(fonts) = doc.resolve(fonts) else {
                continue;
            };
            for (_, font_ref) in fonts.entries() {
                let Object::Dict(font) = doc.resolve(font_ref) else {
                    continue;
                };
                let subtype = font.get_name("Subtype").unwrap_or("?").to_owned();
                let descriptor = if subtype == "Type0" {
                    font.get("DescendantFonts")
                        .map(|v| doc.resolve(v))
                        .and_then(|v| match v {
                            Object::Array(items) => items.first().cloned(),
                            _ => None,
                        })
                        .map(|v| doc.resolve(&v))
                        .and_then(|v| match v {
                            Object::Dict(cid) => cid.get("FontDescriptor").map(|v| doc.resolve(v)),
                            _ => None,
                        })
                        .and_then(|v| match v {
                            Object::Dict(d) => Some(d),
                            _ => None,
                        })
                } else {
                    font.get("FontDescriptor")
                        .map(|v| doc.resolve(v))
                        .and_then(|v| match v {
                            Object::Dict(d) => Some(d),
                            _ => None,
                        })
                };
                let program = match descriptor {
                    None => "no-descriptor".to_owned(),
                    Some(desc) => {
                        if desc.get("FontFile2").is_some() {
                            "FontFile2".to_owned()
                        } else if let Some(ff3) = desc.get("FontFile3") {
                            let sub = match doc.resolve(ff3) {
                                Object::Stream(s) => {
                                    s.dict.get_name("Subtype").unwrap_or("?").to_owned()
                                }
                                _ => "?".to_owned(),
                            };
                            format!("FontFile3/{sub}")
                        } else if desc.get("FontFile").is_some() {
                            "FontFile".to_owned()
                        } else {
                            "embedded-none".to_owned()
                        }
                    }
                };
                *counts.entry(format!("{subtype} / {program}")).or_insert(0) += 1;
            }
        }
    }
    for (key, value) in counts {
        println!("{value:6}  {key}");
    }
}
