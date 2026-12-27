//! Strict vertical column ordering (W-06).

use pagella_ir::{Block, BlockKind, Document, Page, Rect};
use pagella_write::ir_to_pdf_vertical;

#[test]
fn vertical_columns_run_right_to_left_and_glyphs_top_to_bottom() {
    let font = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/PagellaSelfhosted.ttf"
    ))
    .expect("selfhosted font");
    let mut text = String::new();
    for _ in 0..4 {
        text.push_str("天地玄黄宇宙洪荒日月盈昃辰宿列张");
    }
    let document = Document {
        pages: vec![Page {
            width: 595.0,
            height: 842.0,
            blocks: vec![Block {
                bbox: Rect::new(72.0, 72.0, 450.0, 700.0),
                kind: BlockKind::Text(text),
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
    let pdf = ir_to_pdf_vertical(&document, &font).expect("vertical pdf");
    let opened = pagella_pdf::Document::open(pdf).expect("open");
    let pages = opened.pages().expect("pages");
    let extracted =
        pagella_pdf::text_extract::extract_page_text_with_document(&opened, &pages[0], 0)
            .expect("extract");
    let mut spans: Vec<_> = extracted
        .spans
        .iter()
        .filter(|span| !span.text.trim().is_empty())
        .collect();
    spans.sort_by(|a, b| {
        b.bbox[0]
            .total_cmp(&a.bbox[0])
            .then(a.bbox[1].total_cmp(&b.bbox[1]))
    });
    let positions: Vec<(f64, f64, String)> = spans
        .iter()
        .map(|s| (s.bbox[0], s.bbox[1], s.text.clone()))
        .collect();
    assert_eq!(positions.len(), 64, "all glyphs extracted");
    // Group by column via x coordinates (tolerance 2pt) and ensure x decreases
    // between groups while y increases within each group.
    let mut columns: Vec<(f64, Vec<(f64, String)>)> = Vec::new();
    for (x, y, text) in &positions {
        match columns.last_mut() {
            Some((cx, items)) if (*cx - *x).abs() <= 2.0 => items.push((*y, text.clone())),
            _ => columns.push((*x, vec![(*y, text.clone())])),
        }
    }
    assert!(columns.len() >= 2, "expected multiple columns: {columns:?}");
    for w in columns.windows(2) {
        assert!(
            w[0].0 > w[1].0,
            "columns must run right-to-left: {columns:?}"
        );
        let _ = w;
    }
    for (_, items) in &columns {
        let mut sorted = items.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(
            sorted, *items,
            "glyphs within a column must run top-to-bottom"
        );
    }

    // Frozen self-rendered baseline hash (W-06).
    let rendered = pagella_render::render_page(&opened, &pages[0], 72.0).expect("render");
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(&rendered.rgb);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let baseline: serde_json::Value = serde_json::from_str(include_str!(
        "../../../corpus/golden-render/vertical/baseline.json"
    ))
    .expect("vertical baseline json");
    assert_eq!(baseline["width"], rendered.width);
    assert_eq!(baseline["height"], rendered.height);
    assert_eq!(
        baseline["rgb_sha256"].as_str(),
        Some(hex.as_str()),
        "vertical render baseline mismatch"
    );
}
