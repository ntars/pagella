#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Feed arbitrary bytes as an IR JSON-like op stream: exercise the IR
    // skeleton decoder and the PDF writer's error paths on random input.
    let _ = pagella_ir::decode_skeleton(data);
    if data.len() > 8 {
        let text = String::from_utf8_lossy(data);
        let document = pagella_ir::Document {
            pages: vec![pagella_ir::Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![pagella_ir::Block {
                    bbox: pagella_ir::Rect::new(72.0, 72.0, 400.0, 20.0),
                    kind: pagella_ir::BlockKind::Text(text.chars().take(200).collect()),
                    lines: Vec::new(),
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let _ = pagella_write::ir_to_pdf(&document);
    }
});
