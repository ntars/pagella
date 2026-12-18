//! Quick CFF wrapper check: parse a raw CFF file via ttf-parser.
use ttf_parser::{Face, GlyphId};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(path).unwrap();
    let Some(wrapped) = pagella_render::text::wrap_cff(&data) else {
        println!("wrap failed");
        return;
    };
    println!("wrapped head: {:02x?}", &wrapped[..wrapped.len().min(160)]);
    println!("wrapped len {}", wrapped.len());
    match Face::parse(&wrapped, 0) {
        Ok(face) => {
            println!(
                "glyphs={} units={}",
                face.number_of_glyphs(),
                face.units_per_em()
            );
            for name in ["g3", "g486", "A", "space", "g149"] {
                println!("name {name} -> {:?}", face.glyph_index_by_name(name));
            }
            for gid in 0..5u16 {
                println!("gid {gid} name={:?}", face.glyph_name(GlyphId(gid)));
            }
            struct B;
            impl ttf_parser::OutlineBuilder for B {
                fn move_to(&mut self, x: f32, y: f32) {
                    println!("move {x} {y}");
                }
                fn line_to(&mut self, x: f32, y: f32) {
                    println!("line {x} {y}");
                }
                fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
                    println!("quad {x1} {y1} {x} {y}");
                }
                fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
                    println!("curve {x1} {y1} {x2} {y2} {x} {y}");
                }
                fn close(&mut self) {
                    println!("close");
                }
            }
            println!("outline g3 = {:?}", face.outline_glyph(GlyphId(3), &mut B));
        }
        Err(error) => println!("parse error: {error:?}"),
    }
}
