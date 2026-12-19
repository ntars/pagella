//! Lightweight OCR layout-region classification (header/footer/watermark and
//! content kind) based on block geometry and source block kind.

use crate::{OcrBlock, OcrBlockKind};

/// Semantic role of an OCR layout region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionRole {
    /// Body text region.
    Text,
    /// Table region.
    Table,
    /// Figure/image region.
    Image,
    /// Formula region.
    Formula,
    /// Header band region near the top page edge.
    Header,
    /// Footer band region near the bottom page edge.
    Footer,
    /// Large watermark-like region spanning a significant part of the page.
    Watermark,
}

/// Classifies one OCR block using its kind and page-relative geometry.
///
/// Structural kinds (Table/Image/Formula) win over geometric roles. A large
/// text block covering at least 50% of page width and height is Watermark.
/// Otherwise blocks ending in the top 10% band are Header, blocks starting in
/// the bottom 10% band are Footer, and the rest are Text. Invalid page
/// dimensions fall back to Text for plain text blocks.
#[must_use]
pub fn classify_region(block: &OcrBlock, page_width: f64, page_height: f64) -> RegionRole {
    match block.kind {
        OcrBlockKind::Table { .. } => return RegionRole::Table,
        OcrBlockKind::Image { .. } => return RegionRole::Image,
        OcrBlockKind::Formula { .. } => return RegionRole::Formula,
        OcrBlockKind::Text => {}
    }
    if !page_width.is_finite()
        || !page_height.is_finite()
        || page_width <= 0.0
        || page_height <= 0.0
    {
        return RegionRole::Text;
    }
    let x = if block.bbox.x.is_finite() {
        block.bbox.x
    } else {
        0.0
    };
    let y = if block.bbox.y.is_finite() {
        block.bbox.y
    } else {
        0.0
    };
    let width = if block.bbox.width.is_finite() {
        block.bbox.width.max(0.0)
    } else {
        0.0
    };
    let height = if block.bbox.height.is_finite() {
        block.bbox.height.max(0.0)
    } else {
        0.0
    };
    if width >= page_width * 0.5 && height >= page_height * 0.5 {
        return RegionRole::Watermark;
    }
    if y >= 0.0 && y + height <= page_height * 0.1 {
        return RegionRole::Header;
    }
    if y >= page_height * 0.9 && y < page_height {
        return RegionRole::Footer;
    }
    if x + width <= 0.0 || x >= page_width {
        return RegionRole::Text;
    }
    RegionRole::Text
}

/// Classifies all blocks of a page in input order.
#[must_use]
pub fn classify_page(blocks: &[OcrBlock], page_width: f64, page_height: f64) -> Vec<RegionRole> {
    blocks
        .iter()
        .map(|block| classify_region(block, page_width, page_height))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::Rect;

    fn text_block(x: f64, y: f64, width: f64, height: f64) -> OcrBlock {
        OcrBlock {
            bbox: Rect::new(x, y, width, height),
            kind: OcrBlockKind::Text,
            lines: Vec::new(),
        }
    }

    #[test]
    fn classifies_structural_kinds_before_geometry() {
        let table = OcrBlock {
            bbox: Rect::new(0.0, 0.0, 600.0, 842.0),
            kind: OcrBlockKind::Table {
                rows: 2,
                columns: 2,
            },
            lines: Vec::new(),
        };
        assert_eq!(classify_region(&table, 600.0, 842.0), RegionRole::Table);
        let image = OcrBlock {
            bbox: Rect::new(0.0, 0.0, 600.0, 842.0),
            kind: OcrBlockKind::Image {
                resource: None,
                alt: None,
            },
            lines: Vec::new(),
        };
        assert_eq!(classify_region(&image, 600.0, 842.0), RegionRole::Image);
        let formula = OcrBlock {
            bbox: Rect::new(0.0, 0.0, 600.0, 842.0),
            kind: OcrBlockKind::Formula {
                text: "a".to_owned(),
                display: true,
                source: pagella_ir::FormulaSource::Unknown,
                raw: None,
            },
            lines: Vec::new(),
        };
        assert_eq!(classify_region(&formula, 600.0, 842.0), RegionRole::Formula);
    }

    #[test]
    fn classifies_header_footer_watermark_and_body_text() {
        let header = text_block(20.0, 5.0, 100.0, 20.0);
        let footer = text_block(20.0, 820.0, 100.0, 20.0);
        let watermark = text_block(50.0, 100.0, 500.0, 600.0);
        let body = text_block(72.0, 100.0, 300.0, 20.0);
        assert_eq!(classify_region(&header, 600.0, 842.0), RegionRole::Header);
        assert_eq!(classify_region(&footer, 600.0, 842.0), RegionRole::Footer);
        assert_eq!(
            classify_region(&watermark, 600.0, 842.0),
            RegionRole::Watermark
        );
        assert_eq!(classify_region(&body, 600.0, 842.0), RegionRole::Text);
        assert_eq!(
            classify_page(&[header, body], 600.0, 842.0),
            vec![RegionRole::Header, RegionRole::Text]
        );
        assert_eq!(
            classify_region(&text_block(0.0, 0.0, 10.0, 10.0), f64::NAN, 842.0),
            RegionRole::Text
        );
    }
}
