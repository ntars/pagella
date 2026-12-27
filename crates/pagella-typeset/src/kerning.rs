//! Self-developed CJK pair kerning / punctuation squeeze table (W-09).
//!
//! Em-relative pair adjustments follow clreq / GB/T 15834 punctuation
//! compression conventions: opening/closing punctuation squeezes half an em,
//! CJK–Latin/digit boundaries tighten slightly, and plain ideograph pairs
//! have zero kerning. All values are self-authored heuristic constants.

#![forbid(unsafe_code)]

/// Full-width opening punctuation participating in half-em compression.
pub const OPEN_PUNCT: &[char] = &['（', '《', '「', '『', '【', '〔', '〖'];

/// Full-width closing punctuation participating in half-em compression.
pub const CLOSE_PUNCT: &[char] = &['）', '》', '」', '』', '】', '〕', '〗'];

/// Mid-line full-width punctuation that squeezes after CJK.
pub const MID_PUNCT: &[char] = &['，', '。', '、', '；', '：', '！', '？'];

fn is_cjk(ch: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&ch)
        || ('\u{3000}'..='\u{303F}').contains(&ch)
        || ('\u{FF00}'..='\u{FFEF}').contains(&ch)
}

fn is_latin_or_digit(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

/// Pair kerning adjustment in em units (negative = tightening).
///
/// `squeeze` in `0.0..=1.0` scales punctuation compression (typical CJK
/// document value is `0.5` for half-em squeeze).
#[must_use]
pub fn cjk_pair_kerning(left: char, right: char, squeeze: f64) -> f64 {
    let squeeze = squeeze.clamp(0.0, 1.0);
    if OPEN_PUNCT.contains(&left) {
        return -0.5 * squeeze;
    }
    if CLOSE_PUNCT.contains(&right) {
        return -0.5 * squeeze;
    }
    if MID_PUNCT.contains(&left) && (is_cjk(right) || MID_PUNCT.contains(&right)) {
        return -0.5 * squeeze;
    }
    if (is_cjk(left) && is_latin_or_digit(right)) || (is_latin_or_digit(left) && is_cjk(right)) {
        return -0.125;
    }
    0.0
}

/// Sums pair kerning adjustments across a text run in em units.
#[must_use]
pub fn cjk_run_kerning(text: &str, squeeze: f64) -> f64 {
    let mut total = 0.0;
    for pair in text.chars().collect::<Vec<_>>().windows(2) {
        total += cjk_pair_kerning(pair[0], pair[1], squeeze);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_cjk_pairs_have_zero_kerning() {
        assert_eq!(cjk_pair_kerning('中', '文', 0.5), 0.0);
        assert_eq!(cjk_run_kerning("中文排版", 0.5), 0.0);
    }

    #[test]
    fn opening_and_closing_punctuation_squeeze_half_em() {
        assert_eq!(cjk_pair_kerning('（', '中', 0.5), -0.25);
        assert_eq!(cjk_pair_kerning('中', '）', 0.5), -0.25);
        assert_eq!(cjk_pair_kerning('，', '中', 0.5), -0.25);
        assert_eq!(cjk_pair_kerning('（', '中', 0.0), 0.0);
    }

    #[test]
    fn cjk_latin_boundary_tightens() {
        assert_eq!(cjk_pair_kerning('中', 'A', 0.5), -0.125);
        assert_eq!(cjk_pair_kerning('1', '中', 0.5), -0.125);
        assert_eq!(cjk_pair_kerning('A', 'B', 0.5), 0.0);
    }

    #[test]
    fn run_kerning_is_additive() {
        let k = cjk_run_kerning("（中文，测试）", 0.5);
        assert!(k < -0.5, "kerning {k}");
    }
}
