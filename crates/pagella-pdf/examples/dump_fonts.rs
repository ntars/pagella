//! Print a concise font inventory for one page.
use pagella_pdf::{Document, Object};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap();
    let page_number: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let doc = Document::open(std::fs::read(path).unwrap()).unwrap();
    let pages = doc.pages().unwrap();
    let page = &pages[page_number - 1];
    let Some(Object::Dict(fonts)) = page.resources.get("Font").map(|v| doc.resolve(v)) else {
        return;
    };
    for (name, value) in fonts.entries() {
        let Object::Dict(dict) = doc.resolve(value) else {
            continue;
        };
        let subtype = dict.get_name("Subtype").unwrap_or("?");
        let base = dict.get_name("BaseFont").unwrap_or("?");
        let mut desc = if subtype == "Type0" {
            dict.get("DescendantFonts")
                .map(|v| doc.resolve(v))
                .and_then(|v| match v {
                    Object::Array(items) => items.first().cloned(),
                    _ => None,
                })
                .map(|v| doc.resolve(&v))
                .and_then(|v| match v {
                    Object::Dict(cid) => cid.get("FontDescriptor").map(|d| doc.resolve(d)),
                    _ => None,
                })
                .and_then(|v| match v {
                    Object::Dict(d) => Some(d),
                    _ => None,
                })
        } else {
            dict.get("FontDescriptor")
                .map(|v| doc.resolve(v))
                .and_then(|v| match v {
                    Object::Dict(d) => Some(d),
                    _ => None,
                })
        };
        let program = match desc.as_mut() {
            Some(d) if d.get("FontFile2").is_some() => "FontFile2",
            Some(d) if d.get("FontFile3").is_some() => "FontFile3",
            Some(d) if d.get("FontFile").is_some() => "FontFile",
            _ => "none",
        };
        let enc = dict.get("Encoding").map(|v| doc.resolve(v));
        let enc_desc = match enc {
            Some(Object::Name(n)) => format!("name:{n}"),
            Some(Object::Dict(d)) => {
                let base = d.get_name("BaseEncoding").unwrap_or("-").to_owned();
                let diffs = d
                    .get("Differences")
                    .map(|v| match doc.resolve(v) {
                        Object::Array(items) => items.len(),
                        _ => 0,
                    })
                    .unwrap_or(0);
                format!("dict:base={base}:diffs={diffs}")
            }
            _ => "none".to_owned(),
        };
        let to_uni = dict.get("ToUnicode").is_some();
        println!(
            "{name} sub={subtype} base={base} prog={program} enc={enc_desc} tounicode={to_uni} widths={} first={:?}",
            dict.get("Widths").is_some(),
            dict.get_int("FirstChar")
        );
    }
}
