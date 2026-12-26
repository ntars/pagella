//! GB/T 15834 / clreq kinsoku and number-rule assertions (K-02).

use pagella_typeset::{BreakMode, KinsokuConfig};

fn build(max_width: f64, mode: BreakMode) -> pagella_typeset::LineBreakConfig {
    pagella_typeset::LineBreakConfig {
        max_width,
        first_indent: 0.0,
        mode,
        kinsoku: KinsokuConfig::clreq(),
    }
}

#[test]
fn line_start_punctuation_never_starts_a_line() {
    let kinsoku = KinsokuConfig::clreq();
    let forbidden = "，。、；：？！）》」』】〉〕〗〙〛…—–﹏〰·";
    let mut count = 0;
    for ch in forbidden.chars() {
        assert!(
            kinsoku.forbids_line_start(ch),
            "punctuation {ch:?} must not start a line"
        );
        count += 1;
    }
    assert!(count >= 20, "expected full clreq set, got {count}");
}

#[test]
fn line_end_opening_punctuation_never_ends_a_line() {
    let kinsoku = KinsokuConfig::clreq();
    let forbidden = "（《「『【〈〔〖〘〚‘“";
    for ch in forbidden.chars() {
        assert!(
            kinsoku.forbids_line_end(ch),
            "opening punctuation {ch:?} must not end a line"
        );
    }
}

#[test]
fn break_decision_matrix() {
    let kinsoku = KinsokuConfig::clreq();
    // Punctuation pairs.
    assert!(!kinsoku.allows_break('甲', '，'));
    assert!(kinsoku.allows_break('，', '乙'));
    assert!(!kinsoku.allows_break('甲', '。'));
    assert!(!kinsoku.allows_break('（', '乙'));
    assert!(kinsoku.allows_break('甲', '乙'));
    // Numeric runs.
    for pair in [('1', '2'), ('1', '0'), (',', '0'), ('.', '5')] {
        assert!(!kinsoku.allows_break(pair.0, pair.1), "{pair:?}");
    }
    assert!(!kinsoku.allows_break('5', '%'));
    assert!(!kinsoku.allows_break('5', 'k'));
    // Digits followed by CJK may break.
    assert!(kinsoku.allows_break('5', '个'));
}

#[test]
fn greedy_break_respects_number_and_unit_kering() {
    let text = "12kg，3.14米";
    let units: Vec<pagella_typeset::BreakUnit> = text
        .chars()
        .map(|ch| pagella_typeset::BreakUnit { ch, width: 1.0 })
        .collect();
    // A hard width that falls inside "12kg" should not split the number/unit.
    let lines = pagella_typeset::break_units(&units, &build(4.0, BreakMode::Greedy));
    let texts: Vec<String> = lines
        .iter()
        .map(|line| units[line.start..line.end].iter().map(|u| u.ch).collect())
        .collect();
    for line in &texts {
        assert!(
            !line.starts_with('，'),
            "pause mark must not start a line: {texts:?}"
        );
    }
    assert!(texts.iter().any(|l| l.contains("12")), "{texts:?}");
    assert!(texts.iter().all(|l| !l.ends_with('k')), "{texts:?}");
}

#[test]
fn knuth_plass_respects_kinsoku() {
    let text = "天地，玄黄。（宇宙）洪荒";
    let units: Vec<pagella_typeset::BreakUnit> = text
        .chars()
        .map(|ch| pagella_typeset::BreakUnit { ch, width: 1.0 })
        .collect();
    for mode in [BreakMode::Greedy, BreakMode::KnuthPlass] {
        let lines = pagella_typeset::break_units(&units, &build(4.0, mode));
        let texts: Vec<String> = lines
            .iter()
            .map(|line| units[line.start..line.end].iter().map(|u| u.ch).collect())
            .collect();
        let kinsoku = KinsokuConfig::clreq();
        for window in texts.windows(2) {
            let before = window[0].chars().last().unwrap();
            let after = window[1].chars().next().unwrap();
            assert!(
                kinsoku.allows_break(before, after),
                "illegal break between {before:?} and {after:?} in {texts:?} ({mode:?})"
            );
        }
    }
}
