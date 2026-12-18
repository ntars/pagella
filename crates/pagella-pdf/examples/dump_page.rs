//! Dump a page's content stream and font resources for debugging.
use pagella_pdf::{Document, Object};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap();
    let page_number: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let doc = Document::open(std::fs::read(path).unwrap()).unwrap();
    let pages = doc.pages().unwrap();
    let page = &pages[page_number - 1];
    println!(
        "page {} media={:?} crop={:?} rotate={}",
        page.index, page.media_box, page.crop_box, page.rotate
    );
    if let Some(fonts) = page.resources.get("Font") {
        if let Object::Dict(fonts) = doc.resolve(fonts) {
            for (name, value) in fonts.entries() {
                if let Object::Dict(dict) = doc.resolve(value) {
                    println!(
                        "font {name}: subtype={:?} base={:?} first={:?} last={:?} enc={:?}",
                        dict.get_name("Subtype"),
                        dict.get_name("BaseFont"),
                        dict.get_int("FirstChar"),
                        dict.get_int("LastChar"),
                        dict.get("Encoding").map(|e| doc.resolve(e))
                    );
                }
            }
        }
    }
    for content in &page.contents {
        println!("--- content len {} ---", content.len());
        println!(
            "{}",
            String::from_utf8_lossy(&content[..content.len().min(1500)])
        );
    }
}
