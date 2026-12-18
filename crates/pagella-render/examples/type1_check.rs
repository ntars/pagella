//! Quick Type1 parser smoke check on a raw font file.
use pagella_pdf::geom::Path;
use pagella_render::type1;
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(path).unwrap();
    match type1::parse(&data) {
        Some(font) => {
            let mut names: Vec<_> = font.charstrings.keys().cloned().collect();
            names.sort();
            println!(
                "glyphs={} subrs={} sample={:?}",
                names.len(),
                font.subrs.len(),
                &names[..names.len().min(10)]
            );
            for idx in [210, 211, 212, 213, 214, 215] {
                println!(
                    "subr{idx}: len={} bytes={:?}",
                    font.subrs.get(idx).map_or(0, |c| c.len()),
                    font.subrs.get(idx).map(|c| &c[..c.len().min(24)])
                );
            }
            for name in [
                "A", "space", "e", "h", "T", "period", "comma", "colon", "zero", "g",
            ] {
                let mut p = Path::new();
                type1::outline_glyph(&font, name, &mut p);
                let segments: usize = p.subpaths.iter().map(|s| s.segments.len()).sum();
                let len: usize = font.charstrings.get(name).map_or(0, |c| c.len());
                println!(
                    "{name}: subpaths={} segments={} cs_len={} cs={:?}",
                    p.subpaths.len(),
                    segments,
                    len,
                    font.charstrings.get(name).map(|c| &c[..c.len().min(16)])
                );
            }
        }
        None => println!("parse failed"),
    }
}
