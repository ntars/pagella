//! Chinese official document layout (GB/T 9704-2012) — self-developed.
//!
//! Defines the type area, grid (22 lines × 28 characters), font sizes,
//! header/footer placement and 15 standard template kinds. No standard text
//! is copied; only numeric layout parameters from the public specification.

/// Millimetres to points (1 pt = 25.4/72 mm).
pub const MM_TO_PT: f64 = 72.0 / 25.4;

/// A4 page width in points (210 mm).
pub const PAGE_WIDTH_PT: f64 = 210.0 * MM_TO_PT;
/// A4 page height in points (297 mm).
pub const PAGE_HEIGHT_PT: f64 = 297.0 * MM_TO_PT;

/// Type area width in points (156 mm).
pub const TYPE_AREA_WIDTH_PT: f64 = 156.0 * MM_TO_PT;
/// Type area height in points (225 mm).
pub const TYPE_AREA_HEIGHT_PT: f64 = 225.0 * MM_TO_PT;
/// Top margin in points (37 mm, 天头).
pub const TOP_MARGIN_PT: f64 = 37.0 * MM_TO_PT;
/// Left margin in points (28 mm, 订口).
pub const LEFT_MARGIN_PT: f64 = 28.0 * MM_TO_PT;
/// Lines per page in the type area.
pub const LINES_PER_PAGE: usize = 22;
/// Characters per line in the type area.
pub const CHARS_PER_LINE: usize = 28;
/// Body font size in points (3号 = 16 pt, 仿宋).
pub const BODY_FONT_SIZE_PT: f64 = 16.0;
/// Title font size in points (2号 = 22 pt, 小标宋).
pub const TITLE_FONT_SIZE_PT: f64 = 22.0;
/// Page number font size in points (4号 = 14 pt, 半角宋体).
pub const PAGE_NUMBER_FONT_SIZE_PT: f64 = 14.0;
/// Line pitch derived from type area height / 22 lines.
pub const LINE_PITCH_PT: f64 = TYPE_AREA_HEIGHT_PT / LINES_PER_PAGE as f64;
/// Character pitch derived from type area width / 28 characters.
pub const CHAR_PITCH_PT: f64 = TYPE_AREA_WIDTH_PT / CHARS_PER_LINE as f64;

/// One of the 15 official document template kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GongwenTemplate {
    /// 通知
    Notice,
    /// 通报
    Bulletin,
    /// 报告
    Report,
    /// 请示
    Request,
    /// 批复
    Reply,
    /// 函
    Letter,
    /// 纪要
    Minutes,
    /// 决定
    Decision,
    /// 命令
    Order,
    /// 公告
    Announcement,
    /// 通告
    Circular,
    /// 议案
    Proposal,
    /// 公报
    Communique,
    /// 决议
    Resolution,
    /// 指示
    Instruction,
}

impl GongwenTemplate {
    /// Stable template identifier used by `templates/gongwen/*.tpl.json`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Notice => "gongwen-notice",
            Self::Bulletin => "gongwen-bulletin",
            Self::Report => "gongwen-report",
            Self::Request => "gongwen-request",
            Self::Reply => "gongwen-reply",
            Self::Letter => "gongwen-letter",
            Self::Minutes => "gongwen-minutes",
            Self::Decision => "gongwen-decision",
            Self::Order => "gongwen-order",
            Self::Announcement => "gongwen-announcement",
            Self::Circular => "gongwen-circular",
            Self::Proposal => "gongwen-proposal",
            Self::Communique => "gongwen-communique",
            Self::Resolution => "gongwen-resolution",
            Self::Instruction => "gongwen-instruction",
        }
    }

    /// Chinese document kind label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Notice => "通知",
            Self::Bulletin => "通报",
            Self::Report => "报告",
            Self::Request => "请示",
            Self::Reply => "批复",
            Self::Letter => "函",
            Self::Minutes => "纪要",
            Self::Decision => "决定",
            Self::Order => "命令",
            Self::Announcement => "公告",
            Self::Circular => "通告",
            Self::Proposal => "议案",
            Self::Communique => "公报",
            Self::Resolution => "决议",
            Self::Instruction => "指示",
        }
    }

    /// All 15 templates in canonical order.
    #[must_use]
    pub fn all() -> [Self; 15] {
        [
            Self::Notice,
            Self::Bulletin,
            Self::Report,
            Self::Request,
            Self::Reply,
            Self::Letter,
            Self::Minutes,
            Self::Decision,
            Self::Order,
            Self::Announcement,
            Self::Circular,
            Self::Proposal,
            Self::Communique,
            Self::Resolution,
            Self::Instruction,
        ]
    }
}

/// A validated gongwen page layout.
#[derive(Debug, Clone, PartialEq)]
pub struct GongwenLayout {
    /// Type area rectangle in page space (points, top-left origin).
    pub type_area: pagella_ir::Rect,
    /// Line pitch in points.
    pub line_pitch: f64,
    /// Character pitch in points.
    pub char_pitch: f64,
    /// Body font size in points.
    pub body_size: f64,
    /// Title font size in points.
    pub title_size: f64,
    /// Page number font size in points.
    pub page_number_size: f64,
    /// Template kind.
    pub template: GongwenTemplate,
    /// Page number position: odd pages right, even pages left.
    pub page_number_on_left: bool,
}

impl GongwenLayout {
    /// Builds the canonical layout for `template` and `page_number`.
    #[must_use]
    pub fn new(template: GongwenTemplate, page_number: usize) -> Self {
        Self {
            type_area: pagella_ir::Rect::new(
                LEFT_MARGIN_PT,
                TOP_MARGIN_PT,
                TYPE_AREA_WIDTH_PT,
                TYPE_AREA_HEIGHT_PT,
            ),
            line_pitch: LINE_PITCH_PT,
            char_pitch: CHAR_PITCH_PT,
            body_size: BODY_FONT_SIZE_PT,
            title_size: TITLE_FONT_SIZE_PT,
            page_number_size: PAGE_NUMBER_FONT_SIZE_PT,
            template,
            page_number_on_left: page_number % 2 == 0,
        }
    }

    /// Y baseline of line `index` (0-based) inside the type area.
    #[must_use]
    pub fn line_y(&self, index: usize) -> f64 {
        self.type_area.y + (index as f64 + 1.0) * self.line_pitch
    }

    /// X position of page number for odd/even pages.
    #[must_use]
    pub fn page_number_x(&self) -> f64 {
        if self.page_number_on_left {
            LEFT_MARGIN_PT
        } else {
            LEFT_MARGIN_PT + TYPE_AREA_WIDTH_PT - 2.0 * CHAR_PITCH_PT
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb9704_type_area_and_grid() {
        assert!((PAGE_WIDTH_PT - 595.276).abs() < 0.01);
        assert!((PAGE_HEIGHT_PT - 841.890).abs() < 0.01);
        assert!((TYPE_AREA_WIDTH_PT - 442.205).abs() < 0.01);
        assert!((TYPE_AREA_HEIGHT_PT - 637.795).abs() < 0.01);
        assert_eq!(LINES_PER_PAGE, 22);
        assert_eq!(CHARS_PER_LINE, 28);
        assert_eq!(BODY_FONT_SIZE_PT, 16.0);
        assert_eq!(TITLE_FONT_SIZE_PT, 22.0);
        assert_eq!(PAGE_NUMBER_FONT_SIZE_PT, 14.0);
        assert!((LINE_PITCH_PT * 22.0 - TYPE_AREA_HEIGHT_PT).abs() < 1e-9);
        assert!((CHAR_PITCH_PT * 28.0 - TYPE_AREA_WIDTH_PT).abs() < 1e-9);
    }

    #[test]
    fn fifteen_templates_are_distinct() {
        let all = GongwenTemplate::all();
        assert_eq!(all.len(), 15);
        let ids: Vec<&str> = all.iter().map(|t| t.id()).collect();
        for id in &ids {
            assert_eq!(ids.iter().filter(|x| **x == *id).count(), 1);
        }
    }

    #[test]
    fn page_number_alternates_sides() {
        let odd = GongwenLayout::new(GongwenTemplate::Notice, 1);
        let even = GongwenLayout::new(GongwenTemplate::Notice, 2);
        assert!(!odd.page_number_on_left);
        assert!(even.page_number_on_left);
        assert!(even.page_number_x() < odd.page_number_x());
    }
}
