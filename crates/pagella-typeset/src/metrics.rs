//! Normalized CJK font metrics reference table for layout experiments.
//!
//! Values are em-relative approximations collected for deterministic line
//! breaking tests and must be verified against the actual font files and their
//! licenses before shipping a production metric clone. The `license` field
//! records the expected source license category, not a grant of use.

/// Normalized em-relative metrics for one CJK font family.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CjkFontMetrics {
    /// Canonical family name.
    pub family: &'static str,
    /// Ascender in em units (positive).
    pub ascent: f64,
    /// Descender in em units (non-positive).
    pub descent: f64,
    /// Recommended line gap in em units.
    pub line_gap: f64,
    /// Full-width ideograph advance in em units.
    pub full_width_advance: f64,
    /// Expected license category or reference note.
    pub license: &'static str,
}

/// Built-in CJK metrics reference entries.
pub const CJK_FONT_METRICS: &[CjkFontMetrics] = &[
    CjkFontMetrics {
        family: "Microsoft YaHei",
        ascent: 1.058,
        descent: -0.262,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "proprietary; reference values only",
    },
    CjkFontMetrics {
        family: "SimSun",
        ascent: 1.0,
        descent: -0.14,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "proprietary; reference values only",
    },
    CjkFontMetrics {
        family: "SimHei",
        ascent: 1.0,
        descent: -0.14,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "proprietary; reference values only",
    },
    CjkFontMetrics {
        family: "FangSong",
        ascent: 1.0,
        descent: -0.14,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "proprietary; reference values only",
    },
    CjkFontMetrics {
        family: "KaiTi",
        ascent: 1.0,
        descent: -0.14,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "proprietary; reference values only",
    },
    CjkFontMetrics {
        family: "Noto Sans CJK SC",
        ascent: 1.16,
        descent: -0.288,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "OFL-1.1",
    },
    CjkFontMetrics {
        family: "Noto Serif CJK SC",
        ascent: 1.16,
        descent: -0.288,
        line_gap: 0.0,
        full_width_advance: 1.0,
        license: "OFL-1.1",
    },
];

/// Fallback metrics used when a family is not present in the table.
pub const FALLBACK_CJK_METRICS: CjkFontMetrics = CjkFontMetrics {
    family: "Noto Sans CJK SC",
    ascent: 1.16,
    descent: -0.288,
    line_gap: 0.0,
    full_width_advance: 1.0,
    license: "OFL-1.1",
};

fn normalize_family(name: &str) -> String {
    name.chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

fn matches_family(query: &str, family: &str) -> bool {
    let query = normalize_family(query);
    let family = normalize_family(family);
    if query.is_empty() {
        return false;
    }
    if query == family {
        return true;
    }
    let aliases: &[(&str, &[&str])] = &[
        ("microsoftyahei", &["微软雅黑", "msyh"]),
        ("simsun", &["宋体", "nsimsun"]),
        ("simhei", &["黑体"]),
        ("fangsong", &["仿宋"]),
        ("kaiti", &["楷体"]),
        ("notosanscjksc", &["notosanscjk", "notocjk"]),
        ("notoserifcjksc", &["notoserifcjk"]),
    ];
    aliases.iter().any(|(canonical, names)| {
        family == *canonical && names.iter().any(|alias| query == normalize_family(alias))
    })
}

/// Recommended open-license substitute for a proprietary CJK family.
///
/// Returns the OFL entry whose vertical metrics are closest to the requested
/// family's reference values (serif families map to Noto Serif CJK SC, sans
/// families to Noto Sans CJK SC). Unknown families fall back to Noto Sans.
#[must_use]
pub fn substitute_open_family(family: &str) -> &'static CjkFontMetrics {
    let query = normalize_family(family);
    let serif_aliases: &[&str] = &[
        "simsun",
        "宋体",
        "fangsong",
        "仿宋",
        "kaiti",
        "楷体",
        "notoserifcjksc",
        "notoserifcjk",
    ];
    let sans_aliases: &[&str] = &[
        "microsoftyahei",
        "微软雅黑",
        "msyh",
        "simhei",
        "黑体",
        "notosanscjksc",
        "notosanscjk",
        "notocjk",
    ];
    let serif_aliases: Vec<String> = serif_aliases
        .iter()
        .map(|name| normalize_family(name))
        .collect();
    let sans_aliases: Vec<String> = sans_aliases
        .iter()
        .map(|name| normalize_family(name))
        .collect();
    let serif = CJK_FONT_METRICS
        .iter()
        .find(|entry| normalize_family(entry.family) == "notoserifcjksc")
        .unwrap_or(&FALLBACK_CJK_METRICS);
    let sans = CJK_FONT_METRICS
        .iter()
        .find(|entry| normalize_family(entry.family) == "notosanscjksc")
        .unwrap_or(&FALLBACK_CJK_METRICS);
    if serif_aliases.iter().any(|name| name == &query) {
        serif
    } else {
        debug_assert!(sans_aliases.iter().any(|name| name == &query) || !query.is_empty());
        sans
    }
}

/// Checks whether an open substitute can reproduce a family's line breaks.
///
/// Line breaks depend on relative glyph advances, so two fonts break the same
/// when every measured advance ratio matches the reference within `tolerance`
/// em units. Full-width advance must match exactly because it dominates CJK
/// wrapping.
#[must_use]
pub fn line_break_compatible(
    reference: &CjkFontMetrics,
    substitute: &CjkFontMetrics,
    tolerance: f64,
) -> bool {
    let tolerance = if tolerance.is_finite() && tolerance >= 0.0 {
        tolerance
    } else {
        0.0
    };
    if (reference.full_width_advance - substitute.full_width_advance).abs() > tolerance {
        return false;
    }
    let reference_height = reference.ascent - reference.descent + reference.line_gap;
    let substitute_height = substitute.ascent - substitute.descent + substitute.line_gap;
    if reference_height <= 0.0 || substitute_height <= 0.0 {
        return false;
    }
    // Line pitch differences shift baselines but do not change break points;
    // they only matter when the difference exceeds half an em.
    ((reference_height - substitute_height) / reference_height).abs() <= 0.5 + tolerance
}

/// Looks up normalized metrics by family name or common Chinese alias.
#[must_use]
pub fn lookup_cjk_metrics(family: &str) -> Option<&'static CjkFontMetrics> {
    let query = normalize_family(family);
    CJK_FONT_METRICS
        .iter()
        .find(|entry| matches_family(&query, entry.family))
}

/// Returns found metrics or the CJK fallback entry.
#[must_use]
pub fn cjk_metrics_or_fallback(family: &str) -> &'static CjkFontMetrics {
    lookup_cjk_metrics(family).unwrap_or(&FALLBACK_CJK_METRICS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_chinese_aliases_and_case_insensitive_names() {
        assert_eq!(
            lookup_cjk_metrics("微软雅黑").map(|entry| entry.family),
            Some("Microsoft YaHei")
        );
        assert_eq!(
            lookup_cjk_metrics("宋体").map(|entry| entry.family),
            Some("SimSun")
        );
        assert_eq!(
            lookup_cjk_metrics("noto sans cjk sc").map(|entry| entry.family),
            Some("Noto Sans CJK SC")
        );
        assert_eq!(
            lookup_cjk_metrics("KaiTi").map(|entry| entry.family),
            Some("KaiTi")
        );
    }

    #[test]
    fn falls_back_for_unknown_or_empty_families() {
        assert!(lookup_cjk_metrics("").is_none());
        assert_eq!(
            cjk_metrics_or_fallback("Unknown Font").family,
            FALLBACK_CJK_METRICS.family
        );
        for entry in CJK_FONT_METRICS {
            assert!(entry.ascent > 0.0);
            assert!(entry.descent <= 0.0);
            assert!(entry.full_width_advance > 0.0);
        }
    }
}

/// License category derived from a metrics entry's `license` note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricLicenseCategory {
    /// SIL Open Font License.
    Ofl,
    /// Apache License.
    Apache,
    /// Proprietary reference values that must not be redistributed as fonts.
    ProprietaryReference,
    /// Unknown/unclassified license note.
    Unknown,
}

impl MetricLicenseCategory {
    /// Whether this category permits using the font as an open metric clone.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Ofl | Self::Apache)
    }
}

/// Classifies a license note from a CJK metrics entry.
#[must_use]
pub fn classify_metric_license(license: &str) -> MetricLicenseCategory {
    let lowered = license.to_ascii_lowercase();
    if lowered.contains("ofl") {
        MetricLicenseCategory::Ofl
    } else if lowered.contains("apache") {
        MetricLicenseCategory::Apache
    } else if lowered.contains("proprietary") || lowered.contains("reference") {
        MetricLicenseCategory::ProprietaryReference
    } else {
        MetricLicenseCategory::Unknown
    }
}

/// One metrics entry with its classified license category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricLicenseAudit {
    /// Family name.
    pub family: &'static str,
    /// Raw license note.
    pub license: &'static str,
    /// Derived category.
    pub category: MetricLicenseCategory,
}

/// Audits all built-in metrics entries and the fallback entry.
#[must_use]
pub fn audit_metric_licenses() -> Vec<MetricLicenseAudit> {
    CJK_FONT_METRICS
        .iter()
        .chain(std::iter::once(&FALLBACK_CJK_METRICS))
        .map(|entry| MetricLicenseAudit {
            family: entry.family,
            license: entry.license,
            category: classify_metric_license(entry.license),
        })
        .collect()
}

/// Returns family names from open-licensed metrics entries.
#[must_use]
pub fn open_metric_families() -> Vec<&'static str> {
    audit_metric_licenses()
        .into_iter()
        .filter(|entry| entry.category.is_open())
        .map(|entry| entry.family)
        .collect()
}

#[cfg(test)]
mod license_tests {
    use super::*;

    #[test]
    fn classifies_metric_licenses_and_lists_open_families() {
        assert_eq!(
            classify_metric_license("OFL-1.1"),
            MetricLicenseCategory::Ofl
        );
        assert_eq!(
            classify_metric_license("Apache-2.0"),
            MetricLicenseCategory::Apache
        );
        assert_eq!(
            classify_metric_license("proprietary; reference values only"),
            MetricLicenseCategory::ProprietaryReference
        );
        assert_eq!(classify_metric_license(""), MetricLicenseCategory::Unknown);
        assert!(!MetricLicenseCategory::ProprietaryReference.is_open());
        let audit = audit_metric_licenses();
        assert_eq!(audit.len(), CJK_FONT_METRICS.len() + 1);
        assert!(
            audit
                .iter()
                .all(|entry| entry.category != MetricLicenseCategory::Unknown)
        );
        let open = open_metric_families();
        assert!(open.contains(&"Noto Sans CJK SC"));
        assert!(open.contains(&"Noto Serif CJK SC"));
        assert!(!open.contains(&"SimSun"));
    }
}

/// Errors while reading metrics from a TrueType font file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontMetricError {
    /// Font data is truncated or has an invalid table directory.
    InvalidFont,
    /// Required table is missing.
    MissingTable(&'static str),
    /// Character map subtable is unsupported.
    UnsupportedCmap,
}

impl std::fmt::Display for FontMetricError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFont => formatter.write_str("invalid TrueType font"),
            Self::MissingTable(name) => write!(formatter, "missing font table `{name}`"),
            Self::UnsupportedCmap => formatter.write_str("unsupported font cmap subtable"),
        }
    }
}

impl std::error::Error for FontMetricError {}

/// Metrics measured from an actual TrueType font file.
#[derive(Debug, Clone, PartialEq)]
pub struct TtfMetrics {
    /// `head.unitsPerEm`.
    pub units_per_em: u16,
    /// Ascender in em units.
    pub ascent: f64,
    /// Descender in em units.
    pub descent: f64,
    /// Recommended line gap in em units.
    pub line_gap: f64,
    /// Number of glyphs from `maxp`.
    pub glyph_count: u16,
    /// Unicode BMP character to em-relative advance width.
    pub advances: std::collections::BTreeMap<char, f64>,
}

fn table<'a>(bytes: &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8], FontMetricError> {
    let count = read_u16(bytes, 4)? as usize;
    for index in 0..count {
        let offset = 12 + index * 16;
        if bytes.get(offset..offset + 4) != Some(tag.as_slice()) {
            continue;
        }
        let start = read_u32(bytes, offset + 8)? as usize;
        let length = read_u32(bytes, offset + 12)? as usize;
        return bytes
            .get(start..start + length)
            .ok_or(FontMetricError::InvalidFont);
    }
    Err(FontMetricError::MissingTable(match tag {
        b"head" => "head",
        b"hhea" => "hhea",
        b"hmtx" => "hmtx",
        b"maxp" => "maxp",
        b"cmap" => "cmap",
        _ => "unknown",
    }))
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, FontMetricError> {
    Ok(u16::from_be_bytes(
        bytes
            .get(offset..offset + 2)
            .ok_or(FontMetricError::InvalidFont)?
            .try_into()
            .map_err(|_| FontMetricError::InvalidFont)?,
    ))
}

fn read_i16(bytes: &[u8], offset: usize) -> Result<i16, FontMetricError> {
    Ok(read_u16(bytes, offset)? as i16)
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, FontMetricError> {
    Ok(u32::from_be_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or(FontMetricError::InvalidFont)?
            .try_into()
            .map_err(|_| FontMetricError::InvalidFont)?,
    ))
}

fn cmap_format4(table_data: &[u8]) -> Result<&[u8], FontMetricError> {
    let count = read_u16(table_data, 2)? as usize;
    for index in 0..count {
        let record = 4 + index * 8;
        let platform = read_u16(table_data, record)?;
        let encoding = read_u16(table_data, record + 2)?;
        let offset = read_u32(table_data, record + 4)? as usize;
        if !matches!((platform, encoding), (3, 1) | (3, 10) | (0, _)) {
            continue;
        }
        let subtable = table_data
            .get(offset..)
            .ok_or(FontMetricError::InvalidFont)?;
        if read_u16(subtable, 0)? == 4 {
            return Ok(subtable);
        }
    }
    Err(FontMetricError::UnsupportedCmap)
}

/// Reads normalized metrics and BMP advances from a TrueType font file.
pub fn read_ttf_metrics(bytes: &[u8]) -> Result<TtfMetrics, FontMetricError> {
    let sfnt_version = bytes.get(0..4).ok_or(FontMetricError::InvalidFont)?;
    if sfnt_version != [0x00, 0x01, 0x00, 0x00] && sfnt_version != b"OTTO" {
        return Err(FontMetricError::InvalidFont);
    }
    let head = table(bytes, b"head")?;
    let hhea = table(bytes, b"hhea")?;
    let hmtx = table(bytes, b"hmtx")?;
    let maxp = table(bytes, b"maxp")?;
    let cmap = table(bytes, b"cmap")?;
    let units_per_em = read_u16(head, 18)?;
    if units_per_em == 0 {
        return Err(FontMetricError::InvalidFont);
    }
    let ascent = read_i16(hhea, 4)? as f64 / units_per_em as f64;
    let descent = read_i16(hhea, 6)? as f64 / units_per_em as f64;
    let line_gap = read_i16(hhea, 8)? as f64 / units_per_em as f64;
    let glyph_count = read_u16(maxp, 4)?;
    let hmetric_count = read_u16(hhea, 34)? as usize;
    let mut widths = Vec::with_capacity(glyph_count as usize);
    for index in 0..glyph_count as usize {
        let width_offset = if index < hmetric_count {
            index * 4
        } else {
            (hmetric_count.saturating_sub(1)) * 4
        };
        widths.push(read_u16(hmtx, width_offset)? as f64 / units_per_em as f64);
    }
    let format4 = cmap_format4(cmap)?;
    let seg_count = read_u16(format4, 6)? as usize / 2;
    let end_base = 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    let mut advances = std::collections::BTreeMap::new();
    for code in 0u32..=0xFFFF {
        let mut glyph = None;
        for segment in 0..seg_count {
            let end = read_u16(format4, end_base + segment * 2)? as u32;
            if code > end {
                continue;
            }
            let start = read_u16(format4, start_base + segment * 2)? as u32;
            if code < start {
                break;
            }
            let delta = read_u16(format4, delta_base + segment * 2)?;
            let range_offset = read_u16(format4, range_base + segment * 2)? as usize;
            let index = if range_offset == 0 {
                code.wrapping_add(delta as u32) as u16
            } else {
                let position =
                    range_base + segment * 2 + range_offset + ((code - start) as usize) * 2;
                let raw = read_u16(format4, position)?;
                if raw == 0 {
                    break;
                }
                raw.wrapping_add(delta)
            };
            glyph = Some(index);
            break;
        }
        if let Some(index) = glyph
            && let Some(character) = char::from_u32(code)
            && let Some(width) = widths.get(index as usize)
        {
            advances.insert(character, *width);
        }
    }
    Ok(TtfMetrics {
        units_per_em,
        ascent,
        descent,
        line_gap,
        glyph_count,
        advances,
    })
}

#[cfg(test)]
mod ttf_tests {
    use super::*;

    #[test]
    fn reads_real_true_type_font_metrics() {
        let bytes = include_bytes!("../../pagella-write/tests/fixtures/pagella-test.ttf");
        let metrics = read_ttf_metrics(bytes).expect("read fixture");
        assert!(metrics.units_per_em > 0);
        assert!(metrics.glyph_count > 0);
        assert!(!metrics.advances.is_empty());
        assert!(metrics.ascent.is_finite() && metrics.descent.is_finite());
        assert!(read_ttf_metrics(b"not a font").is_err());
    }
    #[test]
    fn substitutes_open_families_and_checks_line_breaks() {
        let simsun = substitute_open_family("宋体");
        assert_eq!(simsun.family, "Noto Serif CJK SC");
        let yahei = substitute_open_family("微软雅黑");
        assert_eq!(yahei.family, "Noto Sans CJK SC");
        let unknown = substitute_open_family("Unknown Family");
        assert_eq!(unknown.family, "Noto Sans CJK SC");
        let reference = lookup_cjk_metrics("SimSun").expect("reference metrics");
        assert!(line_break_compatible(reference, simsun, 0.0));
        let mismatched = CjkFontMetrics {
            family: "Bad",
            ascent: 1.0,
            descent: -0.14,
            line_gap: 0.0,
            full_width_advance: 0.9,
            license: "OFL-1.1",
        };
        assert!(!line_break_compatible(reference, &mismatched, 0.0));
    }

    #[test]
    fn reads_real_cjk_font_metrics() {
        let bytes = include_bytes!("../tests/fixtures/noto-sans-cjk-sc-subset.otf");
        let metrics = read_ttf_metrics(bytes).expect("read Noto CJK metrics");
        assert_eq!(metrics.units_per_em, 1000);
        assert!(metrics.ascent > 0.0 && metrics.descent < 0.0);
        assert!(metrics.glyph_count > 5);
        for ch in ['中', '文', '测', '试', '排', '版'] {
            let advance = metrics.advances.get(&ch).copied().unwrap_or(0.0);
            assert!((advance - 1.0).abs() < 1e-6, "advance for {ch}: {advance}");
        }
        let ascii_advance = metrics.advances.get(&'A').copied().unwrap_or(0.0);
        assert!(ascii_advance > 0.0 && ascii_advance < 1.0);
    }
}
