//! Geometric baseline assertions for clreq typesetting primitives.

use pagella_typeset::{
    BreakMode, BreakUnit, DocGrid, KinsokuConfig, LineBreakConfig, PunctuationCompression,
    WidowOrphanConfig, adjust_page_break, break_units, compress_punctuation,
    insert_cjk_latin_spacing, insert_digit_unit_spacing, snap_char_advance, snap_line_height,
};

fn config(max_width: f64, mode: BreakMode) -> LineBreakConfig {
    LineBreakConfig {
        max_width,
        first_indent: 0.0,
        mode,
        kinsoku: KinsokuConfig::default(),
    }
}

fn units(text: &str) -> Vec<BreakUnit> {
    text.chars()
        .map(|ch| BreakUnit { ch, width: 1.0 })
        .collect()
}

fn line_texts(lines: &[pagella_typeset::BrokenLine], units: &[BreakUnit]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            units[line.start..line.end]
                .iter()
                .map(|unit| unit.ch)
                .collect()
        })
        .collect()
}

#[test]
fn clreq_punctuation_compression_feeds_kinsoku_line_breaking() {
    let mut measured = units("天地，玄黄。");
    compress_punctuation(&mut measured, PunctuationCompression::default());
    let widths: Vec<f64> = measured.iter().map(|unit| unit.width).collect();
    assert_eq!(widths, vec![1.0, 1.0, 0.5, 1.0, 1.0, 0.5]);
    for mode in [BreakMode::Greedy, BreakMode::KnuthPlass] {
        let lines = break_units(&measured, &config(3.0, mode));
        assert_eq!(line_texts(&lines, &measured), vec!["天地，", "玄黄。"]);
        assert!((lines[0].width - 2.5).abs() < 1e-9);
        assert!((lines[1].width - 2.5).abs() < 1e-9);
    }
}

#[test]
fn clreq_mixed_script_and_digit_unit_spacing_geometry() {
    let mut measured = units("中文12kg");
    measured = insert_cjk_latin_spacing(&measured, 0.25);
    measured = insert_digit_unit_spacing(&measured, 0.125);
    let chars: Vec<char> = measured.iter().map(|unit| unit.ch).collect();
    assert_eq!(chars, vec!['中', '文', ' ', '1', '2', ' ', 'k', 'g']);
    assert_eq!(measured[2].width, 0.25);
    assert_eq!(measured[5].width, 0.125);
    let lines = break_units(&measured, &config(10.0, BreakMode::Greedy));
    assert_eq!(lines.len(), 1);
    let total: f64 = measured.iter().map(|unit| unit.width).sum();
    assert!((lines[0].width - total).abs() < 1e-9);
}

#[test]
fn clreq_document_grid_and_widow_orphan_geometry() {
    let grid = DocGrid {
        char_pitch: Some(10.0),
        line_pitch: Some(18.0),
    };
    assert_eq!(snap_char_advance(24.0, &grid), 20.0);
    assert_eq!(snap_line_height(19.0, &grid), 18.0);
    let widow_config = WidowOrphanConfig::default();
    assert_eq!(adjust_page_break(10, 1, &widow_config), 2);
    assert_eq!(adjust_page_break(5, 4, &widow_config), 3);
    let paragraph = units("天地玄黄宇宙洪荒日月盈昃辰宿列张");
    let lines = break_units(&paragraph, &config(4.0, BreakMode::KnuthPlass));
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines
            .iter()
            .map(|line| line.end - line.start)
            .collect::<Vec<_>>(),
        vec![4, 4, 4, 4]
    );
}
