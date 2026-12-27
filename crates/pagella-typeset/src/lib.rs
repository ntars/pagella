//! Pagella typeset crate — line breaking and clreq-oriented layout primitives.
//!
//! Chinese typesetting, math typesetting, and richer layout land in M4; this
//! module currently provides greedy and simplified Knuth-Plass line breaking
//! with configurable kinsoku (line-start/line-end forbidden characters).

#![forbid(unsafe_code)]

pub mod fontmatch;
pub mod gongwen;
pub mod kerning;
pub mod math;
pub mod metrics;
pub mod ruby;

/// Human-readable status of the typeset crate.
pub const TYPESET_STATUS: &str =
    "M4 in progress: greedy and Knuth-Plass line breaking with kinsoku";

/// Line-breaking strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreakMode {
    /// Greedy fill: add units until the line would overflow.
    #[default]
    Greedy,
    /// Simplified Knuth-Plass dynamic programming over feasible breakpoints.
    KnuthPlass,
}

/// Breaks units into vertical columns by treating `column_height` as the
/// available advance, reusing horizontal line-break modes and kinsoku rules.
///
/// First-line indent is ignored for vertical columns. Invalid or non-positive
/// heights fall back to `1.0`; the returned `BrokenLine.width` values measure
/// consumed vertical advance. Glyph rotation and vertical baseline placement
/// remain a layout-backend concern.
#[must_use]
pub fn break_units_vertical(
    units: &[BreakUnit],
    column_height: f64,
    config: &LineBreakConfig,
) -> Vec<BrokenLine> {
    let mut vertical_config = config.clone();
    vertical_config.max_width = column_height;
    vertical_config.first_indent = 0.0;
    break_units(units, &vertical_config)
}

/// Geometry for one glyph placed in a vertical column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerticalGlyphPlacement {
    /// Character to paint.
    pub character: char,
    /// Zero-based column index, counting right to left.
    pub column: usize,
    /// Baseline origin `[x, y]` in page units.
    pub origin: [f64; 2],
    /// Clockwise rotation in degrees; `0` for upright CJK glyphs.
    pub rotation_degrees: f64,
    /// Vertical advance consumed after this glyph.
    pub advance: f64,
    /// Whether the glyph keeps its upright orientation.
    pub upright: bool,
}

/// Options for vertical glyph placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerticalLayoutOptions {
    /// Right edge of the first (rightmost) column.
    pub start_x: f64,
    /// Top edge where the first glyph baseline starts.
    pub top_y: f64,
    /// Font size used for the em box and baseline offset.
    pub font_size: f64,
    /// Gap between adjacent columns.
    pub column_gap: f64,
    /// Baseline position as a fraction of the em box (typically `0.88`).
    pub baseline_ratio: f64,
}

impl Default for VerticalLayoutOptions {
    fn default() -> Self {
        Self {
            start_x: 0.0,
            top_y: 0.0,
            font_size: 12.0,
            column_gap: 2.0,
            baseline_ratio: 0.88,
        }
    }
}

/// Returns true when a vertical glyph should remain upright (CJK ideographs,
/// kana, Hangul and full-width punctuation). Latin and ASCII glyphs rotate.
#[must_use]
pub fn vertical_glyph_is_upright(ch: char) -> bool {
    matches!(ch,
        '\u{2E80}'..='\u{2EFF}' | '\u{3000}'..='\u{303F}' |
        '\u{3040}'..='\u{30FF}' | '\u{3100}'..='\u{312F}' |
        '\u{31A0}'..='\u{31BF}' | '\u{3400}'..='\u{4DBF}' |
        '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' |
        '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}' |
        '\u{FF01}'..='\u{FF65}'
    )
}

/// Places broken vertical lines as glyph origins with rotation and baselines.
///
/// Columns flow right to left. Each line's units advance downward by their
/// measured vertical advance; justification spacing is added to every gap.
#[must_use]
pub fn place_vertical_columns(
    lines: &[BrokenLine],
    units: &[BreakUnit],
    options: VerticalLayoutOptions,
) -> Vec<VerticalGlyphPlacement> {
    let font_size = if options.font_size.is_finite() && options.font_size > 0.0 {
        options.font_size
    } else {
        12.0
    };
    let column_gap = if options.column_gap.is_finite() && options.column_gap >= 0.0 {
        options.column_gap
    } else {
        0.0
    };
    let baseline_ratio = if options.baseline_ratio.is_finite() {
        options.baseline_ratio.clamp(0.0, 1.0)
    } else {
        0.88
    };
    let mut placements = Vec::new();
    for (column, line) in lines.iter().enumerate() {
        let x = options.start_x - column as f64 * (font_size + column_gap);
        let mut y = options.top_y;
        for index in line.start..line.end {
            let Some(unit) = units.get(index) else {
                continue;
            };
            let upright = vertical_glyph_is_upright(unit.ch);
            let advance = if unit.width.is_finite() && unit.width > 0.0 {
                unit.width
            } else {
                font_size
            };
            placements.push(VerticalGlyphPlacement {
                character: unit.ch,
                column,
                origin: [x + font_size * baseline_ratio, y],
                rotation_degrees: if upright { 0.0 } else { 90.0 },
                advance,
                upright,
            });
            y += advance + line.justify_extra;
        }
    }
    placements
}

/// One token produced by dictionary-assisted segmentation.
#[derive(Debug, Clone, PartialEq)]
pub struct WordSegment {
    /// Token text (one or more characters).
    pub text: String,
    /// Total advance width of the token.
    pub width: f64,
}

/// Segments text by longest match against `dictionary`.
///
/// Unmatched characters become single-character segments. Empty dictionary
/// entries and empty text are ignored; widths use [`default_char_width`].
#[must_use]
pub fn segment_text_with_dictionary(text: &str, dictionary: &[&str]) -> Vec<WordSegment> {
    let mut words: Vec<&str> = dictionary
        .iter()
        .copied()
        .filter(|word| !word.is_empty())
        .collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    let mut segments = Vec::new();
    let mut position = 0usize;
    while position < text.len() {
        let remaining = &text[position..];
        let matched = words
            .iter()
            .find(|word| remaining.starts_with(**word))
            .copied();
        let token = match matched {
            Some(word) => {
                position += word.len();
                word
            }
            None => {
                let ch = remaining.chars().next().expect("non-empty remainder");
                position += ch.len_utf8();
                &remaining[..ch.len_utf8()]
            }
        };
        segments.push(WordSegment {
            text: token.to_owned(),
            width: token.chars().map(default_char_width).sum(),
        });
    }
    segments
}

/// Breaks dictionary segments into lines without splitting inside a segment.
///
/// Each segment becomes one break unit using the segment's first character for
/// kinsoku decisions and its total width for measurement. Empty segments yield
/// no lines.
#[must_use]
pub fn break_segments(segments: &[WordSegment], config: &LineBreakConfig) -> Vec<BrokenLine> {
    let units: Vec<BreakUnit> = segments
        .iter()
        .filter(|segment| !segment.text.is_empty())
        .map(|segment| BreakUnit {
            ch: segment.text.chars().next().expect("checked non-empty"),
            width: segment.width,
        })
        .collect();
    break_units(&units, config)
}

/// Characters forbidden at the start/end of a line (clreq kinsoku subset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KinsokuConfig {
    /// Characters that may not begin a line.
    pub line_start_forbidden: Vec<char>,
    /// Characters that may not end a line.
    pub line_end_forbidden: Vec<char>,
}

impl Default for KinsokuConfig {
    fn default() -> Self {
        Self::clreq()
    }
}

impl KinsokuConfig {
    /// The canonical clreq kinsoku table (GB/T 15834 punctuation classes).
    ///
    /// Line-start forbidden: closing punctuation, pause marks, sentence-ending
    /// marks, ellipsis/dash, closing brackets and closing quotes.
    /// Line-end forbidden: opening brackets and opening quotes.
    #[must_use]
    pub fn clreq() -> Self {
        Self {
            line_start_forbidden: "，。、；：？！）》」』】〉〕〗〙〛…—–﹏〰·"
                .chars()
                .collect(),
            line_end_forbidden: "（《「『【〈〔〖〘〚‘“".chars().collect(),
        }
    }

    /// Returns whether `ch` may not appear at the start of a line.
    #[must_use]
    pub fn forbids_line_start(&self, ch: char) -> bool {
        self.line_start_forbidden.contains(&ch)
    }

    /// Returns whether `ch` may not appear at the end of a line.
    #[must_use]
    pub fn forbids_line_end(&self, ch: char) -> bool {
        self.line_end_forbidden.contains(&ch)
    }

    /// Returns whether a break between `before` and `after` is allowed.
    ///
    /// In addition to the punctuation class tables, this enforces the clreq
    /// rules that ASCII numbers do not split inside a numeric run (for example
    /// `1,000` / `3.14`) and that a number stays attached to its unit suffix
    /// (`12kg`).
    #[must_use]
    pub fn allows_break(&self, before: char, after: char) -> bool {
        if self.forbids_line_end(before) || self.forbids_line_start(after) {
            return false;
        }
        if is_ascii_digit(before) && is_ascii_digit(after) {
            return false;
        }
        if before == ',' && is_ascii_digit(after) {
            return false;
        }
        if before == '.' && is_ascii_digit(after) {
            return false;
        }
        if is_ascii_digit(before) && after == '%' {
            return false;
        }
        if is_ascii_digit(before) && after.is_ascii_lowercase() {
            return false;
        }
        true
    }
}

fn is_ascii_digit(ch: char) -> bool {
    ch.is_ascii_digit()
}

/// One measurable character/unit for line breaking.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakUnit {
    /// Character represented by this unit.
    pub ch: char,
    /// Advance width in layout units.
    pub width: f64,
}

/// Line-breaking configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct LineBreakConfig {
    /// Maximum line width in layout units.
    pub max_width: f64,
    /// First-line indentation subtracted from the first line's capacity.
    pub first_indent: f64,
    /// Greedy or Knuth-Plass.
    pub mode: BreakMode,
    /// Kinsoku rules.
    pub kinsoku: KinsokuConfig,
}

/// One resulting line as a unit range `[start, end)` and measured width.
#[derive(Debug, Clone, PartialEq)]
pub struct BrokenLine {
    /// Start unit index (inclusive).
    pub start: usize,
    /// End unit index (exclusive).
    pub end: usize,
    /// Measured width including first-line indent when applicable.
    pub width: f64,
    /// Extra inter-character spacing added when justifying the line.
    pub justify_extra: f64,
}

fn sanitize_width(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

/// Default character width for text line breaking: ASCII half-em, others full-em.
#[must_use]
pub fn default_char_width(ch: char) -> f64 {
    if ch == ' ' {
        0.25
    } else if ch.is_ascii() {
        0.5
    } else {
        1.0
    }
}

/// Breaks plain text using default character widths.
#[must_use]
pub fn break_text(text: &str, config: &LineBreakConfig) -> Vec<BrokenLine> {
    let units: Vec<BreakUnit> = text
        .chars()
        .map(|ch| BreakUnit {
            ch,
            width: default_char_width(ch),
        })
        .collect();
    break_units(&units, config)
}

/// Breaks a sequence of measured units into lines.
///
/// Empty input returns an empty vector. Zero/non-finite widths and widths must be
/// non-negative; non-finite or non-positive `max_width` falls back to 1.0.
#[must_use]
pub fn break_units(units: &[BreakUnit], config: &LineBreakConfig) -> Vec<BrokenLine> {
    if units.is_empty() {
        return Vec::new();
    }
    let max_width = sanitize_width(config.max_width, 1.0);
    let first_indent = if config.first_indent.is_finite() {
        config.first_indent.max(0.0)
    } else {
        0.0
    };
    if config.mode == BreakMode::KnuthPlass {
        knuth_plass(units, max_width, first_indent, &config.kinsoku)
    } else {
        greedy(units, max_width, first_indent, &config.kinsoku)
    }
}

fn unit_width(unit: &BreakUnit) -> f64 {
    if unit.width.is_finite() {
        unit.width.max(0.0)
    } else {
        0.0
    }
}

/// Returns `true` when the break after `units[end - 1]` falls inside an
/// ASCII numeric token such as `12kg`, `3.14` or `1,000`.
fn inside_number_token(units: &[BreakUnit], end: usize) -> bool {
    if end == 0 || end >= units.len() {
        return false;
    }
    let mut start = end;
    while start > 0
        && (units[start - 1].ch.is_ascii_alphanumeric()
            || matches!(units[start - 1].ch, '.' | ',' | '%'))
    {
        start -= 1;
    }
    let mut i = start;
    while i < end && units[i].ch.is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return false;
    }
    let mut token_end = i;
    while token_end < units.len()
        && (units[token_end].ch.is_ascii_alphanumeric()
            || matches!(units[token_end].ch, '.' | ',' | '%'))
    {
        token_end += 1;
    }
    token_end > end
}

fn can_break_after(units: &[BreakUnit], end: usize, kinsoku: &KinsokuConfig) -> bool {
    if end == 0 || end >= units.len() {
        return true;
    }
    if inside_number_token(units, end) {
        return false;
    }
    kinsoku.allows_break(units[end - 1].ch, units[end].ch)
}

fn greedy(
    units: &[BreakUnit],
    max_width: f64,
    first_indent: f64,
    kinsoku: &KinsokuConfig,
) -> Vec<BrokenLine> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < units.len() {
        let indent = if lines.is_empty() { first_indent } else { 0.0 };
        let mut end = start;
        let mut width = indent;
        while end < units.len() {
            let next = unit_width(&units[end]);
            if end > start && width + next > max_width + f64::EPSILON {
                // Hanging punctuation: a line-start-forbidden mark may hang at
                // the end of the previous line instead of starting the next.
                if kinsoku.forbids_line_start(units[end].ch)
                    && !kinsoku.forbids_line_end(units[end - 1].ch)
                {
                    end += 1;
                }
                break;
            }
            width += next;
            end += 1;
            if end == start + 1 && width > max_width + f64::EPSILON {
                break;
            }
        }
        if end < units.len() {
            let mut candidate = end;
            while candidate > start && !can_break_after(units, candidate, kinsoku) {
                candidate -= 1;
            }
            if candidate > start {
                end = candidate;
            }
        }
        if end <= start {
            end = start + 1;
        }
        let measured: f64 = indent + units[start..end].iter().map(unit_width).sum::<f64>();
        lines.push(BrokenLine {
            start,
            end,
            width: measured,
            justify_extra: 0.0,
        });
        start = end;
    }
    lines
}

fn knuth_plass(
    units: &[BreakUnit],
    max_width: f64,
    first_indent: f64,
    kinsoku: &KinsokuConfig,
) -> Vec<BrokenLine> {
    let count = units.len();
    let mut best: Vec<Option<(f64, usize)>> = vec![None; count + 1];
    best[0] = Some((0.0, 0));
    let mut prefix = vec![0.0f64; count + 1];
    for (index, unit) in units.iter().enumerate() {
        prefix[index + 1] = prefix[index] + unit_width(unit);
    }
    let overflow_cost = 1.0e9;
    for end in 1..=count {
        if end < count && !can_break_after(units, end, kinsoku) {
            continue;
        }
        for start in 0..end {
            let Some((previous_cost, _)) = best[start] else {
                continue;
            };
            if start > 0 && !can_break_after(units, start, kinsoku) {
                continue;
            }
            let indent = if start == 0 { first_indent } else { 0.0 };
            let width = indent + prefix[end] - prefix[start];
            let slack = max_width - width;
            let line_cost = if slack >= 0.0 {
                slack * slack
            } else {
                overflow_cost + slack * slack * 100.0
            };
            let total = previous_cost + line_cost;
            if best[end].is_none_or(|(cost, _)| total < cost) {
                best[end] = Some((total, start));
            }
        }
    }
    if best[count].is_none() {
        // Fall back to greedy if kinsoku/overflow made every path infeasible.
        return greedy(units, max_width, first_indent, kinsoku);
    }
    let mut ranges = Vec::new();
    let mut end = count;
    while end > 0 {
        let Some((_, start)) = best[end] else {
            break;
        };
        let indent = if start == 0 { first_indent } else { 0.0 };
        let width = indent + prefix[end] - prefix[start];
        ranges.push((start, end, width));
        end = start;
    }
    ranges.reverse();
    ranges
        .into_iter()
        .map(|(start, end, width)| BrokenLine {
            start,
            end,
            width,
            justify_extra: 0.0,
        })
        .collect()
}

/// Configuration for full-width punctuation compression.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PunctuationCompression {
    /// Width multiplier for isolated compressible punctuation (`0..=1`).
    pub ratio: f64,
    /// Width multiplier when punctuation is adjacent to another compressible one.
    pub adjacent_ratio: f64,
}

impl Default for PunctuationCompression {
    fn default() -> Self {
        Self {
            ratio: 0.5,
            adjacent_ratio: 0.25,
        }
    }
}

/// Returns whether `ch` is a full-width punctuation mark eligible for compression.
#[must_use]
pub fn is_compressible_punctuation(ch: char) -> bool {
    "，。、；：？！（）《》〈〉「」『』【】“”‘’".contains(ch)
}

/// Scales widths of compressible punctuation in place.
///
/// Adjacent compressible punctuation marks use `adjacent_ratio` for the later
/// mark, approximating clreq punctuation squeezing.
pub fn compress_punctuation(units: &mut [BreakUnit], config: PunctuationCompression) {
    let ratio = clamp_ratio(config.ratio, 0.5);
    let adjacent_ratio = clamp_ratio(config.adjacent_ratio, ratio * 0.5);
    let mut previous_was_punctuation = false;
    for unit in units.iter_mut() {
        let compressible = is_compressible_punctuation(unit.ch);
        if compressible {
            let factor = if previous_was_punctuation {
                adjacent_ratio
            } else {
                ratio
            };
            unit.width = unit_width(unit) * factor;
        }
        previous_was_punctuation = compressible;
    }
}

fn clamp_ratio(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn is_cjk_ideograph(ch: char) -> bool {
    matches!(
        u32::from(ch),
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2EBEF
            | 0x30000..=0x323AF
    )
}

fn is_latin_or_digit(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

/// Inserts spacing units between CJK ideographs and Latin letters/digits.
///
/// The returned sequence preserves original units and adds spaces with
/// `gap` width at each CJK↔Latin transition. Non-finite/negative gaps are
/// treated as `0.25`.
#[must_use]
pub fn insert_cjk_latin_spacing(units: &[BreakUnit], gap: f64) -> Vec<BreakUnit> {
    let gap = if gap.is_finite() && gap >= 0.0 {
        gap
    } else {
        0.25
    };
    let mut output = Vec::with_capacity(units.len());
    for (index, unit) in units.iter().enumerate() {
        if index > 0 {
            let previous = &units[index - 1];
            let mixed = (is_cjk_ideograph(previous.ch) && is_latin_or_digit(unit.ch))
                || (is_latin_or_digit(previous.ch) && is_cjk_ideograph(unit.ch));
            if mixed && gap > 0.0 {
                output.push(BreakUnit {
                    ch: ' ',
                    width: gap,
                });
            }
        }
        output.push(unit.clone());
    }
    output
}

/// Computes justification spacing for lines in place.
///
/// Every line except the last receives `(max_width - line.width) / gaps`
/// extra spacing, where `gaps = end - start - 1`. Lines with fewer than two
/// units, overflowed lines, and the last line receive zero.
pub fn justify_lines(
    lines: &mut [BrokenLine],
    units: &[BreakUnit],
    max_width: f64,
    first_indent: f64,
) {
    let max_width = sanitize_width(max_width, 1.0);
    let first_indent = if first_indent.is_finite() {
        first_indent.max(0.0)
    } else {
        0.0
    };
    let line_count = lines.len();
    for (index, line) in lines.iter_mut().enumerate() {
        line.justify_extra = 0.0;
        if index + 1 == line_count {
            continue;
        }
        let indent = if index == 0 { first_indent } else { 0.0 };
        let width = indent
            + units
                .get(line.start..line.end)
                .map(|slice| slice.iter().map(unit_width).sum::<f64>())
                .unwrap_or(line.width);
        let gaps = line.end.saturating_sub(line.start + 1);
        if gaps > 0 && width < max_width {
            line.justify_extra = (max_width - width) / gaps as f64;
        }
    }
}

/// Measures unit widths after applying punctuation compression.
///
/// Returns one width per input unit; adjacent compressible punctuation uses
/// `adjacent_ratio` for the later mark, matching [`compress_punctuation`].
#[must_use]
pub fn compress_punctuation_widths(
    units: &[BreakUnit],
    config: PunctuationCompression,
) -> Vec<f64> {
    let ratio = clamp_ratio(config.ratio, 0.5);
    let adjacent_ratio = clamp_ratio(config.adjacent_ratio, ratio * 0.5);
    let mut previous_was_punctuation = false;
    units
        .iter()
        .map(|unit| {
            let compressible = is_compressible_punctuation(unit.ch);
            let width = if compressible {
                let factor = if previous_was_punctuation {
                    adjacent_ratio
                } else {
                    ratio
                };
                unit_width(unit) * factor
            } else {
                unit_width(unit)
            };
            previous_was_punctuation = compressible;
            width
        })
        .collect()
}

/// Computes justification spacing using punctuation-compressed line widths.
///
/// Like [`justify_lines`], every non-final line receives
/// `(max_width - compressed_width) / gaps`; fewer than two units, overflowed
/// lines, and the last line receive zero. `first_indent` is applied to line 0.
pub fn justify_lines_with_compression(
    lines: &mut [BrokenLine],
    units: &[BreakUnit],
    max_width: f64,
    first_indent: f64,
    compression: PunctuationCompression,
) {
    let max_width = sanitize_width(max_width, 1.0);
    let first_indent = if first_indent.is_finite() {
        first_indent.max(0.0)
    } else {
        0.0
    };
    let widths = compress_punctuation_widths(units, compression);
    let line_count = lines.len();
    for (index, line) in lines.iter_mut().enumerate() {
        line.justify_extra = 0.0;
        if index + 1 == line_count {
            continue;
        }
        let indent = if index == 0 { first_indent } else { 0.0 };
        let width = indent
            + widths
                .get(line.start..line.end)
                .map(|slice| slice.iter().sum::<f64>())
                .unwrap_or(line.width);
        let gaps = line.end.saturating_sub(line.start + 1);
        if gaps > 0 && width < max_width {
            line.justify_extra = (max_width - width) / gaps as f64;
        }
    }
}

/// Document grid configuration (character pitch and line pitch in layout units).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DocGrid {
    /// Character-grid pitch; `None` disables horizontal snap.
    pub char_pitch: Option<f64>,
    /// Line-grid pitch; `None` disables vertical snap.
    pub line_pitch: Option<f64>,
}

fn valid_pitch(pitch: Option<f64>) -> Option<f64> {
    pitch.filter(|value| value.is_finite() && *value > 0.0)
}

/// Snaps an arbitrary value to the nearest multiple of `pitch`.
///
/// Invalid/non-positive pitches are ignored and return `value` unchanged.
#[must_use]
pub fn snap_to_grid(value: f64, pitch: f64) -> f64 {
    if !value.is_finite() || !pitch.is_finite() || pitch <= 0.0 {
        return value;
    }
    (value / pitch).round() * pitch
}

/// Snaps a character advance to the character grid when configured.
#[must_use]
pub fn snap_char_advance(advance: f64, grid: &DocGrid) -> f64 {
    valid_pitch(grid.char_pitch).map_or(advance, |pitch| snap_to_grid(advance, pitch))
}

/// Snaps a line height to the line grid when configured.
#[must_use]
pub fn snap_line_height(height: f64, grid: &DocGrid) -> f64 {
    valid_pitch(grid.line_pitch).map_or(height, |pitch| snap_to_grid(height, pitch))
}

/// Widow/orphan control configuration for page breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidowOrphanConfig {
    /// Minimum lines that should start a new page.
    pub min_lines_at_page_start: usize,
    /// Minimum lines that should end the previous page.
    pub min_lines_at_page_end: usize,
}

impl Default for WidowOrphanConfig {
    fn default() -> Self {
        Self {
            min_lines_at_page_start: 2,
            min_lines_at_page_end: 2,
        }
    }
}

/// Adjusts a proposed page break to avoid widows and orphans when feasible.
///
/// `total_lines` is the total line count and `proposed_break` is the number of
/// lines on the first page. The returned value is clamped to `1..=total_lines`
/// (or `0` when there are no lines). If the block is too short to satisfy both
/// minimums, the original clamped proposal is returned.
#[must_use]
pub fn adjust_page_break(
    total_lines: usize,
    proposed_break: usize,
    config: &WidowOrphanConfig,
) -> usize {
    if total_lines == 0 {
        return 0;
    }
    if proposed_break >= total_lines {
        return total_lines;
    }
    let proposed = proposed_break.clamp(1, total_lines - 1);
    let min_start = config.min_lines_at_page_start.max(1);
    let min_end = config.min_lines_at_page_end.max(1);
    if total_lines < min_start + min_end {
        return proposed;
    }
    let mut break_at = proposed;
    if break_at < min_end {
        break_at = min_end;
    }
    if total_lines - break_at < min_start {
        break_at = total_lines - min_start;
    }
    break_at.clamp(min_end, total_lines - min_start)
}

/// Line spacing mode for fixed/multiple/at-least line heights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineSpacing {
    /// Fixed line height in layout units.
    Fixed(f64),
    /// Multiplier applied to the natural line height.
    Multiple(f64),
    /// Minimum line height; larger natural heights are preserved.
    AtLeast(f64),
}

/// Resolves a line height from a spacing mode.
///
/// Invalid/negative values fall back to the natural line height; `Multiple`
/// additionally falls back to `1.0` for invalid/non-positive multipliers.
#[must_use]
pub fn resolve_line_height(mode: LineSpacing, natural_line_height: f64, font_size: f64) -> f64 {
    let natural = if natural_line_height.is_finite() && natural_line_height > 0.0 {
        natural_line_height
    } else if font_size.is_finite() && font_size > 0.0 {
        font_size * 1.2
    } else {
        12.0 * 1.2
    };
    match mode {
        LineSpacing::Fixed(value) => {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                natural
            }
        }
        LineSpacing::Multiple(multiple) => {
            if multiple.is_finite() && multiple > 0.0 {
                natural * multiple
            } else {
                natural
            }
        }
        LineSpacing::AtLeast(value) => {
            if value.is_finite() && value > 0.0 {
                natural.max(value)
            } else {
                natural
            }
        }
    }
}

fn is_unit_char(ch: char) -> bool {
    ch.is_ascii_alphabetic() || matches!(ch, '%' | '‰' | '°' | '℃' | '℉')
}

/// Inserts spacing units between digits and units (for example `12 kg`, `50 %`).
///
/// A gap is inserted when an ASCII digit is immediately followed by a unit
/// character. Non-finite/negative gaps are treated as `0.25`; a zero gap leaves
/// the input unchanged.
#[must_use]
pub fn insert_digit_unit_spacing(units: &[BreakUnit], gap: f64) -> Vec<BreakUnit> {
    let gap = if gap.is_finite() && gap >= 0.0 {
        gap
    } else {
        0.25
    };
    if gap == 0.0 {
        return units.to_vec();
    }
    let mut output = Vec::with_capacity(units.len());
    for (index, unit) in units.iter().enumerate() {
        if index > 0 {
            let previous = &units[index - 1];
            if previous.ch.is_ascii_digit() && is_unit_char(unit.ch) {
                output.push(BreakUnit {
                    ch: ' ',
                    width: gap,
                });
            }
        }
        output.push(unit.clone());
    }
    output
}

/// Common unit/quantifier tokens recognized after digits for mixed-script spacing.
pub const COMMON_UNIT_TOKENS: &[&str] = &[
    "kg", "g", "mg", "t", "km", "m", "cm", "mm", "μm", "%", "‰", "°", "℃", "℉", "元", "万元", "人",
    "次", "个", "只", "条", "张", "页", "台", "套", "件", "年", "月", "日", "小时", "分钟", "秒",
    "周", "天", "岁", "篇", "章", "节", "行", "列", "级", "层", "倍", "万", "亿",
];

fn unit_start_chars<'a>(extra_units: &'a [&'a str]) -> impl Iterator<Item = char> + 'a {
    COMMON_UNIT_TOKENS
        .iter()
        .chain(extra_units.iter())
        .filter_map(|token| token.chars().next())
}

/// Inserts spacing between digits and common unit/quantifier tokens.
///
/// Extends [`insert_digit_unit_spacing`] with multi-character and CJK units
/// such as `万元`, `小时`, and `个`. `extra_units` adds custom unit tokens.
/// Non-finite/negative gaps fall back to `0.25`; zero leaves input unchanged.
#[must_use]
pub fn insert_digit_unit_spacing_with_units(
    units: &[BreakUnit],
    gap: f64,
    extra_units: &[&str],
) -> Vec<BreakUnit> {
    let gap = if gap.is_finite() && gap >= 0.0 {
        gap
    } else {
        0.25
    };
    if gap == 0.0 {
        return units.to_vec();
    }
    let unit_starts: Vec<char> = unit_start_chars(extra_units).collect();
    let mut output = Vec::with_capacity(units.len());
    for (index, unit) in units.iter().enumerate() {
        if index > 0 {
            let previous = &units[index - 1];
            if previous.ch.is_ascii_digit() && unit_starts.contains(&unit.ch) && unit.ch != ' ' {
                output.push(BreakUnit {
                    ch: ' ',
                    width: gap,
                });
            }
        }
        output.push(unit.clone());
    }
    output
}

/// Writing mode interface (vertical layout can be implemented later).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WritingMode {
    /// Left-to-right horizontal text.
    #[default]
    Horizontal,
    /// Top-to-bottom vertical columns flowing right-to-left.
    VerticalRl,
}

/// Simple equal-width column geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnLayout {
    /// Number of columns; zero disables column output.
    pub column_count: usize,
    /// Gap between adjacent columns in layout units.
    pub column_gap: f64,
}

impl ColumnLayout {
    /// Creates a column layout with a non-negative finite gap.
    #[must_use]
    pub fn new(column_count: usize, column_gap: f64) -> Self {
        Self {
            column_count,
            column_gap: if column_gap.is_finite() && column_gap > 0.0 {
                column_gap
            } else {
                0.0
            },
        }
    }

    /// Width of one column inside `content_width`.
    #[must_use]
    pub fn column_width(&self, content_width: f64) -> Option<f64> {
        if self.column_count == 0 || !content_width.is_finite() || content_width <= 0.0 {
            return None;
        }
        let gaps = self.column_gap * self.column_count.saturating_sub(1) as f64;
        Some(((content_width - gaps) / self.column_count as f64).max(0.0))
    }

    /// X offset of column `index` inside `content_width`.
    #[must_use]
    pub fn column_x(&self, index: usize, content_width: f64) -> Option<f64> {
        let width = self.column_width(content_width)?;
        if index >= self.column_count {
            return None;
        }
        Some(index as f64 * (width + self.column_gap))
    }
}

/// Hanging punctuation configuration (punctuation overhanging the line edge).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HangingPunctuation {
    /// Whether hanging punctuation is enabled.
    pub enabled: bool,
    /// Maximum overhang as a fraction of `font_size` (`0..=1`).
    pub ratio: f64,
}

impl Default for HangingPunctuation {
    fn default() -> Self {
        Self {
            enabled: true,
            ratio: 0.5,
        }
    }
}

/// Amount by which a trailing punctuation mark may hang past the line edge.
///
/// Only sentence punctuation (`。，、；：？！`) is eligible. Disabled configs,
/// non-punctuation, invalid font sizes, and invalid ratios return `0.0`;
/// ratios are clamped to `0..=1`.
#[must_use]
pub fn hanging_punctuation_offset(ch: char, font_size: f64, config: HangingPunctuation) -> f64 {
    if !config.enabled || !matches!(ch, '。' | '，' | '、' | '；' | '：' | '？' | '！') {
        return 0.0;
    }
    if !font_size.is_finite() || font_size <= 0.0 || !config.ratio.is_finite() {
        return 0.0;
    }
    font_size * config.ratio.clamp(0.0, 1.0)
}

/// Applies hanging punctuation to the final unit of a line.
///
/// When the trailing unit is eligible and has positive offset, its advance
/// width is reduced by the hanging amount (clamped to its width). Returns the
/// actual reduction (`0.0` for empty lines, disabled configs, ineligible
/// characters, or invalid parameters).
pub fn apply_hanging_punctuation_to_line(
    units: &mut [BreakUnit],
    font_size: f64,
    config: HangingPunctuation,
) -> f64 {
    let Some(last) = units.last_mut() else {
        return 0.0;
    };
    let offset = hanging_punctuation_offset(last.ch, font_size, config);
    if offset <= 0.0 || last.width <= 0.0 {
        return 0.0;
    }
    let reduction = offset.min(last.width);
    last.width -= reduction;
    reduction
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(max_width: f64, mode: BreakMode) -> LineBreakConfig {
        LineBreakConfig {
            max_width,
            first_indent: 0.0,
            mode,
            kinsoku: KinsokuConfig::default(),
        }
    }

    fn uniform_units(text: &str) -> Vec<BreakUnit> {
        text.chars()
            .map(|ch| BreakUnit { ch, width: 1.0 })
            .collect()
    }

    #[test]
    fn greedy_and_knuth_plass_choose_different_breaks() {
        let units = uniform_units("abcdefghijklmn");
        let greedy_lines = break_units(&units, &config(10.0, BreakMode::Greedy));
        let optimal_lines = break_units(&units, &config(10.0, BreakMode::KnuthPlass));
        let greedy_lens: Vec<usize> = greedy_lines
            .iter()
            .map(|line| line.end - line.start)
            .collect();
        let optimal_lens: Vec<usize> = optimal_lines
            .iter()
            .map(|line| line.end - line.start)
            .collect();
        assert_eq!(greedy_lens, vec![10, 4]);
        assert_eq!(optimal_lens, vec![7, 7]);
        assert_eq!(optimal_lines[0].width, 7.0);
        assert_eq!(optimal_lines[1].width, 7.0);
    }

    #[test]
    fn kinsoku_prevents_line_start_punctuation() {
        let units = uniform_units("天地。玄黄");
        for mode in [BreakMode::Greedy, BreakMode::KnuthPlass] {
            let lines = break_units(&units, &config(3.0, mode));
            let texts: Vec<String> = lines
                .iter()
                .map(|line| {
                    units[line.start..line.end]
                        .iter()
                        .map(|unit| unit.ch)
                        .collect()
                })
                .collect();
            assert_eq!(texts, vec!["天地。", "玄黄"], "mode {mode:?}");
        }
    }

    #[test]
    fn first_line_indent_reduces_first_line_capacity() {
        let units = uniform_units("一二三四五六");
        let mut cfg = config(4.0, BreakMode::Greedy);
        cfg.first_indent = 2.0;
        let lines = break_units(&units, &cfg);
        let lens: Vec<usize> = lines.iter().map(|line| line.end - line.start).collect();
        assert_eq!(lens, vec![2, 4]);
        assert_eq!(lines[0].width, 4.0);
        assert_eq!(lines[1].width, 4.0);
    }

    #[test]
    fn compresses_punctuation_and_handles_adjacent_marks() {
        let mut units = uniform_units("中，。A");
        compress_punctuation(&mut units, PunctuationCompression::default());
        assert_eq!(units[0].width, 1.0);
        assert_eq!(units[1].width, 0.5);
        assert_eq!(units[2].width, 0.25);
        assert_eq!(units[3].width, 1.0);
    }

    #[test]
    fn inserts_spacing_between_cjk_and_latin_units() {
        let units = uniform_units("中A国");
        let spaced = insert_cjk_latin_spacing(&units, 0.25);
        let chars: Vec<char> = spaced.iter().map(|unit| unit.ch).collect();
        assert_eq!(chars, vec!['中', ' ', 'A', ' ', '国']);
        assert_eq!(spaced[1].width, 0.25);
        assert_eq!(spaced[3].width, 0.25);
    }

    #[test]
    fn justifies_non_final_lines_to_max_width() {
        let units = uniform_units("abcdefghijklmn");
        let mut lines = break_units(&units, &config(10.0, BreakMode::KnuthPlass));
        justify_lines(&mut lines, &units, 10.0, 0.0);
        assert_eq!(lines.len(), 2);
        assert!((lines[0].justify_extra - 0.5).abs() < 1e-9);
        assert_eq!(lines[1].justify_extra, 0.0);
    }

    #[test]
    fn snaps_character_and_line_advances_to_document_grid() {
        let grid = DocGrid {
            char_pitch: Some(10.0),
            line_pitch: Some(18.0),
        };
        assert_eq!(snap_char_advance(24.0, &grid), 20.0);
        assert_eq!(snap_line_height(19.0, &grid), 18.0);
        let disabled = DocGrid::default();
        assert_eq!(snap_char_advance(12.3, &disabled), 12.3);
        assert_eq!(snap_line_height(12.3, &disabled), 12.3);
        assert_eq!(snap_to_grid(7.0, 0.0), 7.0);
        assert_eq!(snap_to_grid(7.0, f64::NAN), 7.0);
        assert_eq!(snap_to_grid(14.0, 5.0), 15.0);
    }

    #[test]
    fn adjusts_page_break_for_widows_and_orphans() {
        let config = WidowOrphanConfig::default();
        assert_eq!(adjust_page_break(10, 1, &config), 2);
        assert_eq!(adjust_page_break(5, 4, &config), 3);
        assert_eq!(adjust_page_break(10, 6, &config), 6);
        assert_eq!(adjust_page_break(4, 1, &config), 2);
        assert_eq!(adjust_page_break(4, 2, &config), 2);
        assert_eq!(adjust_page_break(0, 0, &config), 0);
        assert_eq!(adjust_page_break(3, 3, &config), 3);
    }

    #[test]
    fn resolves_fixed_multiple_and_at_least_line_spacing() {
        assert_eq!(
            resolve_line_height(LineSpacing::Fixed(20.0), 14.4, 12.0),
            20.0
        );
        assert!((resolve_line_height(LineSpacing::Multiple(1.5), 14.4, 12.0) - 21.6).abs() < 1e-9);
        assert_eq!(
            resolve_line_height(LineSpacing::AtLeast(20.0), 14.4, 12.0),
            20.0
        );
        assert_eq!(
            resolve_line_height(LineSpacing::AtLeast(10.0), 14.4, 12.0),
            14.4
        );
        assert_eq!(
            resolve_line_height(LineSpacing::Fixed(-1.0), 14.4, 12.0),
            14.4
        );
        assert_eq!(
            resolve_line_height(LineSpacing::Multiple(f64::NAN), 14.4, 12.0),
            14.4
        );
        assert_eq!(
            resolve_line_height(LineSpacing::Fixed(0.0), 0.0, 10.0),
            12.0
        );
    }

    #[test]
    fn inserts_digit_unit_spacing_without_changing_plain_text() {
        let units = uniform_units("12kg");
        let spaced = insert_digit_unit_spacing(&units, 0.25);
        let chars: Vec<char> = spaced.iter().map(|unit| unit.ch).collect();
        assert_eq!(chars, vec!['1', '2', ' ', 'k', 'g']);
        assert_eq!(spaced[2].width, 0.25);
        let percent = insert_digit_unit_spacing(&uniform_units("50%"), 0.125);
        assert_eq!(percent.len(), 4);
        assert_eq!(percent[2].ch, ' ');
        let unchanged = insert_digit_unit_spacing(&units, 0.0);
        assert_eq!(unchanged.len(), 4);
    }

    #[test]
    fn computes_column_geometry_and_writing_mode_default() {
        assert_eq!(WritingMode::default(), WritingMode::Horizontal);
        let layout = ColumnLayout::new(3, 10.0);
        let width = layout.column_width(100.0).expect("column width");
        assert!((width - 80.0 / 3.0).abs() < 1e-9);
        assert_eq!(layout.column_x(0, 100.0), Some(0.0));
        assert!(
            (layout.column_x(2, 100.0).expect("third column") - 2.0 * (width + 10.0)).abs() < 1e-9
        );
        assert_eq!(layout.column_x(3, 100.0), None);
        assert_eq!(ColumnLayout::new(0, 10.0).column_width(100.0), None);
        assert_eq!(ColumnLayout::new(2, f64::NAN).column_gap, 0.0);
    }

    #[test]
    fn hanging_punctuation_offset_respects_toggle_and_ratio() {
        let config = HangingPunctuation::default();
        assert!((hanging_punctuation_offset('。', 10.0, config) - 5.0).abs() < 1e-9);
        assert_eq!(hanging_punctuation_offset('中', 10.0, config), 0.0);
        assert_eq!(
            hanging_punctuation_offset(
                '。',
                10.0,
                HangingPunctuation {
                    enabled: false,
                    ratio: 0.5
                }
            ),
            0.0
        );
        assert!(
            (hanging_punctuation_offset(
                '，',
                10.0,
                HangingPunctuation {
                    enabled: true,
                    ratio: 2.0
                }
            ) - 10.0)
                .abs()
                < 1e-9
        );
        assert_eq!(
            hanging_punctuation_offset(
                '。',
                f64::NAN,
                HangingPunctuation {
                    enabled: true,
                    ratio: 0.5
                }
            ),
            0.0
        );
    }

    #[test]
    fn justifies_lines_with_punctuation_compression() {
        let units = vec![
            BreakUnit {
                ch: '中',
                width: 1.0,
            },
            BreakUnit {
                ch: '，',
                width: 1.0,
            },
            BreakUnit {
                ch: '。',
                width: 1.0,
            },
            BreakUnit {
                ch: 'A',
                width: 1.0,
            },
        ];
        let widths = compress_punctuation_widths(&units, PunctuationCompression::default());
        assert_eq!(widths, vec![1.0, 0.5, 0.25, 1.0]);
        let mut lines = vec![
            BrokenLine {
                start: 0,
                end: 4,
                width: 2.75,
                justify_extra: 0.0,
            },
            BrokenLine {
                start: 4,
                end: 4,
                width: 0.0,
                justify_extra: 0.0,
            },
        ];
        justify_lines_with_compression(
            &mut lines,
            &units,
            3.5,
            0.0,
            PunctuationCompression::default(),
        );
        assert!((lines[0].justify_extra - 0.25).abs() < 1e-9);
        let mut multiple = vec![
            BrokenLine {
                start: 0,
                end: 2,
                width: 0.0,
                justify_extra: 0.0,
            },
            BrokenLine {
                start: 2,
                end: 4,
                width: 0.0,
                justify_extra: 0.0,
            },
        ];
        justify_lines_with_compression(
            &mut multiple,
            &units,
            3.0,
            0.0,
            PunctuationCompression::default(),
        );
        assert!(multiple[0].justify_extra > 0.0);
        assert_eq!(multiple[1].justify_extra, 0.0);
        assert_eq!(
            compress_punctuation_widths(
                &units,
                PunctuationCompression {
                    ratio: f64::NAN,
                    adjacent_ratio: 2.0
                }
            ),
            vec![1.0, 0.5, 1.0, 1.0]
        );
    }

    #[test]
    fn applies_hanging_punctuation_to_trailing_line_unit() {
        let mut units = vec![
            BreakUnit {
                ch: '。',
                width: 10.0,
            },
            BreakUnit {
                ch: '。',
                width: 10.0,
            },
        ];
        let reduction =
            apply_hanging_punctuation_to_line(&mut units, f64::NAN, HangingPunctuation::default());
        assert_eq!(reduction, 0.0);
        let mut line = vec![
            BreakUnit {
                ch: '中',
                width: 10.0,
            },
            BreakUnit {
                ch: '。',
                width: 6.0,
            },
        ];
        let reduction = apply_hanging_punctuation_to_line(
            &mut line,
            10.0,
            HangingPunctuation {
                enabled: true,
                ratio: 0.5,
            },
        );
        assert_eq!(reduction, 5.0);
        assert_eq!(line[1].width, 1.0);
        let mut disabled = vec![BreakUnit {
            ch: '。',
            width: 10.0,
        }];
        assert_eq!(
            apply_hanging_punctuation_to_line(
                &mut disabled,
                10.0,
                HangingPunctuation {
                    enabled: false,
                    ratio: 0.5
                }
            ),
            0.0
        );
        assert_eq!(disabled[0].width, 10.0);
        let mut letter = vec![BreakUnit {
            ch: 'A',
            width: 10.0,
        }];
        assert_eq!(
            apply_hanging_punctuation_to_line(&mut letter, 10.0, HangingPunctuation::default()),
            0.0
        );
        assert_eq!(
            apply_hanging_punctuation_to_line(&mut [], 10.0, HangingPunctuation::default()),
            0.0
        );
    }

    #[test]
    fn places_vertical_glyphs_with_rotation_and_baselines() {
        let units = vec![
            BreakUnit {
                ch: '中',
                width: 10.0,
            },
            BreakUnit {
                ch: 'A',
                width: 10.0,
            },
            BreakUnit {
                ch: '文',
                width: 10.0,
            },
        ];
        let lines = vec![BrokenLine {
            start: 0,
            end: 3,
            width: 30.0,
            justify_extra: 2.0,
        }];
        let placements = place_vertical_columns(
            &lines,
            &units,
            VerticalLayoutOptions {
                start_x: 100.0,
                top_y: 20.0,
                font_size: 10.0,
                column_gap: 2.0,
                baseline_ratio: 0.8,
            },
        );
        assert_eq!(placements.len(), 3);
        assert_eq!(placements[0].origin, [108.0, 20.0]);
        assert!(placements[0].upright);
        assert_eq!(placements[0].rotation_degrees, 0.0);
        assert_eq!(placements[1].origin, [108.0, 32.0]);
        assert!(!placements[1].upright);
        assert_eq!(placements[1].rotation_degrees, 90.0);
        assert_eq!(placements[2].origin, [108.0, 44.0]);
    }

    #[test]
    fn places_second_column_right_to_left() {
        let units = vec![BreakUnit {
            ch: '字',
            width: 5.0,
        }];
        let lines = vec![
            BrokenLine {
                start: 0,
                end: 1,
                width: 5.0,
                justify_extra: 0.0,
            },
            BrokenLine {
                start: 0,
                end: 1,
                width: 5.0,
                justify_extra: 0.0,
            },
        ];
        let placements = place_vertical_columns(
            &lines,
            &units,
            VerticalLayoutOptions {
                start_x: 100.0,
                font_size: 10.0,
                column_gap: 2.0,
                ..Default::default()
            },
        );
        assert_eq!(placements[0].origin[0], 100.0 + 10.0 * 0.88);
        assert_eq!(placements[1].origin[0], 88.0 + 10.0 * 0.88);
        assert_eq!(placements[0].column, 0);
        assert_eq!(placements[1].column, 1);
    }

    #[test]
    fn breaks_vertical_columns_by_height() {
        let units = uniform_units("abcdefghijklmn");
        let mut vertical_config = config(999.0, BreakMode::Greedy);
        vertical_config.first_indent = 50.0;
        let lines = break_units_vertical(&units, 10.0, &vertical_config);
        let lengths: Vec<usize> = lines.iter().map(|line| line.end - line.start).collect();
        assert_eq!(lengths, vec![10, 4]);
        assert_eq!(lines[0].width, 10.0);
        let fallback = break_units_vertical(&units, f64::NAN, &vertical_config);
        assert_eq!(fallback.len(), 14);
        assert_eq!(
            break_units_vertical(&[], 10.0, &vertical_config),
            Vec::new()
        );
    }

    #[test]
    fn inserts_spacing_before_common_and_custom_units() {
        let units = uniform_units("12万元3小时50%5kg");
        let spaced = insert_digit_unit_spacing_with_units(&units, 0.25, &["英尺"]);
        let text: String = spaced.iter().map(|unit| unit.ch).collect();
        assert_eq!(text, "12 万元3 小时50 %5 kg");
        let custom = uniform_units("6英尺");
        let text: String = insert_digit_unit_spacing_with_units(&custom, 0.25, &["英尺"])
            .iter()
            .map(|unit| unit.ch)
            .collect();
        assert_eq!(text, "6 英尺");
        let unchanged = insert_digit_unit_spacing_with_units(&units, 0.0, &[]);
        assert_eq!(unchanged, units);
        assert_eq!(
            insert_digit_unit_spacing_with_units(&units, f64::NAN, &[]).len(),
            spaced.len()
        );
    }

    #[test]
    fn segments_dictionary_words_and_keeps_them_unbroken() {
        let segments = segment_text_with_dictionary("中文排版ABC", &["中文", "排版", ""]);
        let texts: Vec<&str> = segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect();
        assert_eq!(texts, vec!["中文", "排版", "A", "B", "C"]);
        assert_eq!(segments[0].width, 2.0);
        let lines = break_segments(&segments, &config(2.0, BreakMode::Greedy));
        let words: Vec<String> = lines
            .iter()
            .map(|line| {
                segments[line.start..line.end]
                    .iter()
                    .map(|segment| segment.text.as_str())
                    .collect()
            })
            .collect();
        assert_eq!(
            words,
            vec!["中文".to_owned(), "排版".to_owned(), "ABC".to_owned()]
        );
        assert!(segment_text_with_dictionary("", &["a"]).is_empty());
        assert!(break_segments(&[], &config(10.0, BreakMode::Greedy)).is_empty());
    }
}
