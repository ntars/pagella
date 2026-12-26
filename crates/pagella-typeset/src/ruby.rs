//! Pinyin / ruby annotation layout (K-02).
//!
//! Lays out short annotations (typically pinyin) above base characters in
//! horizontal text. Each base glyph gets an even share of the ruby text; the
//! annotation is drawn centered over the base at a reduced size.

#![forbid(unsafe_code)]

/// One base text span together with its ruby annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RubySpan {
    /// Base characters (usually CJK ideographs).
    pub base: String,
    /// Ruby annotation (e.g. pinyin syllables, space or `|` separated).
    pub ruby: String,
}

impl RubySpan {
    /// Creates a span.
    #[must_use]
    pub fn new(base: impl Into<String>, ruby: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            ruby: ruby.into(),
        }
    }
}

/// One glyph placement in a ruby run.
#[derive(Debug, Clone, PartialEq)]
pub struct RubyGlyph {
    /// The glyph text (base character or annotation syllable).
    pub text: String,
    /// Left edge of the glyph box.
    pub x: f64,
    /// Baseline of the run (top of the base glyph box).
    pub y: f64,
    /// Font size of the glyph.
    pub size: f64,
    /// Whether the glyph is the annotation (ruby) text.
    pub is_ruby: bool,
}

/// Split ruby annotation into syllables (`|`/space separated, or per char).
fn ruby_tokens(ruby: &str, base_len: usize) -> Vec<String> {
    let tokens: Vec<String> = ruby
        .split(['|', ' ', '\t'])
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.len() == base_len {
        tokens
    } else {
        ruby.chars().map(|c| c.to_string()).collect()
    }
}

/// Lays out one ruby span starting at `(x, y)`.
///
/// `size` is the base font size; the annotation uses `size * ruby_scale`.
/// Returns glyph placements and the total advance width.
#[must_use]
pub fn layout_ruby(
    span: &RubySpan,
    x: f64,
    y: f64,
    size: f64,
    ruby_scale: f64,
) -> (Vec<RubyGlyph>, f64) {
    let base_chars: Vec<char> = span.base.chars().collect();
    if base_chars.is_empty() {
        return (Vec::new(), 0.0);
    }
    let ruby_size = size * ruby_scale;
    let tokens = ruby_tokens(&span.ruby, base_chars.len());
    let mut glyphs = Vec::new();
    let advance = size;
    for (index, ch) in base_chars.iter().enumerate() {
        let gx = x + index as f64 * advance;
        glyphs.push(RubyGlyph {
            text: ch.to_string(),
            x: gx,
            y,
            size,
            is_ruby: false,
        });
        if let Some(token) = tokens.get(index) {
            // Center the annotation over the base character.
            let width = token.chars().count() as f64 * ruby_size;
            glyphs.push(RubyGlyph {
                text: token.clone(),
                x: gx + (advance - width) / 2.0,
                y: y - ruby_size * 1.15,
                size: ruby_size,
                is_ruby: true,
            });
        }
    }
    (glyphs, base_chars.len() as f64 * advance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_pinyin_ruby_above_base() {
        let span = RubySpan::new("中文", "zhong|wen");
        let (glyphs, width) = layout_ruby(&span, 10.0, 100.0, 16.0, 0.5);
        assert_eq!(glyphs.len(), 4);
        assert_eq!(glyphs[0].text, "中");
        assert!(!glyphs[0].is_ruby);
        assert_eq!(glyphs[1].text, "zhong");
        assert!(glyphs[1].is_ruby);
        assert_eq!(glyphs[1].size, 8.0);
        assert!(glyphs[1].y < glyphs[0].y);
        assert_eq!(width, 32.0);
        // annotation centered over the base char: base at x=10, width 16, ruby width 5*8=40
        // center alignment: x + (16 - 40)/2 = 10 - 12 = -2
        assert!((glyphs[1].x - (-2.0)).abs() < 1e-9);
    }

    #[test]
    fn falls_back_to_per_character_tokens() {
        let span = RubySpan::new("天地", "tiandi");
        let (glyphs, width) = layout_ruby(&span, 0.0, 50.0, 10.0, 0.4);
        assert_eq!(glyphs.len(), 4);
        assert_eq!(glyphs[1].text, "t");
        assert_eq!(glyphs[3].text, "i");
        assert_eq!(width, 20.0);
    }

    #[test]
    fn empty_base_returns_nothing() {
        let span = RubySpan::new("", "abc");
        let (glyphs, width) = layout_ruby(&span, 0.0, 0.0, 12.0, 0.5);
        assert!(glyphs.is_empty());
        assert_eq!(width, 0.0);
    }
}
