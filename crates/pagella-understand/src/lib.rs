//! Pagella understand crate — OCR source model and OCR-to-IR conversion.
//!
//! Layout analysis, recognition models, table/formula recognition, and
//! preprocessing land in M5; this module defines the handoff from OCR output
//! into the shared document IR.

#![forbid(unsafe_code)]

pub mod benchmark;
pub mod detect;
pub mod formula_recognition;
pub mod gguf;
pub mod layout_analysis;
pub mod markdown;
pub mod model_runtime;
pub mod models;
pub mod ocr_engine;
pub mod preprocess;
pub mod quant;
pub mod reading_order;
pub mod table_model;
pub mod table_structure;
pub mod tensor;

use pagella_ir::{
    Block, BlockKind, Color, Document as IrDocument, FormulaNode, FormulaSource, Glyph, Line, Page,
    Point, Rect, ResourceKind, ResourceRef, Style,
};

/// Human-readable status of the understand crate.
pub const UNDERSTAND_STATUS: &str = "M3/M5 in progress: OCR source model to IR";

/// One OCR-recognized line with its bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    /// Line rectangle in page coordinates.
    pub bbox: Rect,
    /// Recognized text.
    pub text: String,
    /// Font size in page units.
    pub font_size: f64,
    /// Optional font name.
    pub font_name: Option<String>,
    /// Text color.
    pub color: Color,
}

impl Default for OcrLine {
    fn default() -> Self {
        Self {
            bbox: Rect::default(),
            text: String::new(),
            font_size: 12.0,
            font_name: None,
            color: Color::default(),
        }
    }
}

/// Kind of an OCR-recognized layout block.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum OcrBlockKind {
    /// Plain text block.
    #[default]
    Text,
    /// Image region.
    Image {
        /// Optional image resource name.
        resource: Option<String>,
        /// Optional alternative text.
        alt: Option<String>,
    },
    /// Formula region.
    Formula {
        /// Linearized formula text.
        text: String,
        /// Display (`true`) versus inline (`false`).
        display: bool,
        /// Source representation.
        source: FormulaSource,
        /// Optional raw source markup.
        raw: Option<String>,
    },
    /// Table region.
    Table {
        /// Number of rows.
        rows: usize,
        /// Number of columns.
        columns: usize,
    },
}

/// One OCR-recognized layout block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OcrBlock {
    /// Block rectangle in page coordinates.
    pub bbox: Rect,
    /// Block category.
    pub kind: OcrBlockKind,
    /// Recognized lines belonging to the block.
    pub lines: Vec<OcrLine>,
}

/// One OCR-recognized page.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrPage {
    /// Page width in page units.
    pub width: f64,
    /// Page height in page units.
    pub height: f64,
    /// Blocks in reading order.
    pub blocks: Vec<OcrBlock>,
}

impl Default for OcrPage {
    fn default() -> Self {
        Self {
            width: 595.0,
            height: 842.0,
            blocks: Vec::new(),
        }
    }
}

/// Converts OCR pages and blocks into the shared document IR.
#[must_use]
pub fn ocr_to_ir(pages: &[OcrPage]) -> IrDocument {
    let mut resources = Vec::new();
    let mut ir_pages = Vec::new();
    for page in pages {
        let width = sanitize_dimension(page.width, 595.0);
        let height = sanitize_dimension(page.height, 842.0);
        let mut blocks = Vec::new();
        for block in &page.blocks {
            let is_table = matches!(block.kind, OcrBlockKind::Table { .. });
            let lines: Vec<Line> = if is_table {
                Vec::new()
            } else {
                block
                    .lines
                    .iter()
                    .filter_map(|ocr_line| convert_line(ocr_line, &mut resources))
                    .collect()
            };
            let kind = match &block.kind {
                OcrBlockKind::Text => BlockKind::Text(
                    block
                        .lines
                        .iter()
                        .map(|line| line.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                OcrBlockKind::Image { resource, alt } => BlockKind::Image {
                    resource: resource
                        .as_deref()
                        .map(|name| intern_resource(&mut resources, ResourceKind::Image, name)),
                    alt: alt.clone(),
                },
                OcrBlockKind::Formula {
                    text,
                    display,
                    source,
                    raw,
                } => BlockKind::Formula(FormulaNode {
                    text: text.clone(),
                    display: *display,
                    source: *source,
                    raw: raw.clone(),
                }),
                OcrBlockKind::Table { rows, columns, .. } => {
                    let model = crate::table_model::recognize_table_model(&block.lines, 3.0);
                    let (row_spans, column_widths) = if model.rows == *rows
                        && model.columns == *columns
                        && !model.cells.is_empty()
                    {
                        (model.ir_row_spans(), model.column_widths.clone())
                    } else {
                        (Vec::new(), Vec::new())
                    };
                    BlockKind::Table {
                        rows: *rows,
                        columns: *columns,
                        row_spans,
                        column_widths,
                    }
                }
            };
            blocks.push(Block {
                bbox: block.bbox,
                kind,
                lines,
                reading_order: blocks.len() as u32,
            });
            if is_table {
                for cell in table_structure::table_cells_to_ocr_blocks(block) {
                    let cell_lines: Vec<Line> = cell
                        .lines
                        .iter()
                        .filter_map(|ocr_line| convert_line(ocr_line, &mut resources))
                        .collect();
                    let cell_text = cell
                        .lines
                        .iter()
                        .map(|line| line.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if cell_lines.is_empty() {
                        continue;
                    }
                    blocks.push(Block {
                        bbox: cell.bbox,
                        kind: BlockKind::Text(cell_text),
                        lines: cell_lines,
                        reading_order: blocks.len() as u32,
                    });
                }
            }
        }
        let reading_order = (0..blocks.len() as u32).collect();
        ir_pages.push(Page {
            width,
            height,
            blocks,
            reading_order,
        });
    }
    IrDocument {
        pages: ir_pages,
        resources,
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Unknown,
        losses: pagella_ir::source::ConversionLoss::default(),
    }
}

fn convert_line(ocr_line: &OcrLine, resources: &mut Vec<ResourceRef>) -> Option<Line> {
    if ocr_line.text.is_empty() {
        return None;
    }
    let font_size = sanitize_dimension(ocr_line.font_size, 12.0);
    let advance = font_size * 0.5;
    let x = if ocr_line.bbox.x.is_finite() {
        ocr_line.bbox.x
    } else {
        0.0
    };
    let y = if ocr_line.bbox.y.is_finite() {
        ocr_line.bbox.y
    } else {
        0.0
    };
    let font = ocr_line
        .font_name
        .as_deref()
        .map(|name| intern_resource(resources, ResourceKind::Font, name));
    let glyphs = ocr_line
        .text
        .chars()
        .enumerate()
        .map(|(index, character)| Glyph {
            bbox: Rect::new(x + index as f64 * advance, y, advance, font_size),
            origin: Point {
                x: x + index as f64 * advance,
                y: y + font_size * 0.8,
            },
            character,
            advance,
            resource: font.clone(),
        })
        .collect();
    Some(Line {
        bbox: Rect::new(
            x,
            y,
            advance * ocr_line.text.chars().count() as f64,
            font_size,
        ),
        baseline: y + font_size * 0.8,
        glyphs,
        text: ocr_line.text.clone(),
        style: Style {
            font,
            font_size,
            color: ocr_line.color,
            ..Style::default()
        },
    })
}

fn intern_resource(
    resources: &mut Vec<ResourceRef>,
    kind: ResourceKind,
    name: &str,
) -> ResourceRef {
    if let Some(existing) = resources
        .iter()
        .find(|resource| resource.kind == kind && resource.name == name)
    {
        return existing.clone();
    }
    let resource = ResourceRef {
        kind,
        name: name.to_owned(),
        ..Default::default()
    };
    resources.push(resource.clone());
    resource
}

fn sanitize_dimension(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ocr_blocks_lines_and_resources_to_ir() {
        let pages = vec![OcrPage {
            width: 595.0,
            height: 842.0,
            blocks: vec![
                OcrBlock {
                    bbox: Rect::new(72.0, 72.0, 220.0, 30.0),
                    kind: OcrBlockKind::Text,
                    lines: vec![
                        OcrLine {
                            bbox: Rect::new(72.0, 72.0, 120.0, 12.0),
                            text: "Hello OCR".to_owned(),
                            font_size: 12.0,
                            font_name: Some("OCR Sans".to_owned()),
                            color: Color {
                                red: 0.0,
                                green: 0.0,
                                blue: 0.0,
                            },
                        },
                        OcrLine {
                            bbox: Rect::new(72.0, 88.0, 80.0, 12.0),
                            text: "Second".to_owned(),
                            font_size: 12.0,
                            font_name: Some("OCR Sans".to_owned()),
                            color: Color {
                                red: 0.0,
                                green: 0.0,
                                blue: 0.0,
                            },
                        },
                    ],
                },
                OcrBlock {
                    bbox: Rect::new(72.0, 120.0, 100.0, 80.0),
                    kind: OcrBlockKind::Image {
                        resource: Some("scan-image-1".to_owned()),
                        alt: Some("seal".to_owned()),
                    },
                    lines: Vec::new(),
                },
                OcrBlock {
                    bbox: Rect::new(72.0, 220.0, 100.0, 20.0),
                    kind: OcrBlockKind::Formula {
                        text: "x+1".to_owned(),
                        display: false,
                        source: FormulaSource::Omml,
                        raw: Some("<m:oMath/>".to_owned()),
                    },
                    lines: Vec::new(),
                },
                OcrBlock {
                    bbox: Rect::new(72.0, 260.0, 300.0, 100.0),
                    kind: OcrBlockKind::Table {
                        rows: 2,
                        columns: 3,
                    },
                    lines: Vec::new(),
                },
            ],
        }];
        let ir = ocr_to_ir(&pages);
        assert_eq!(ir.pages.len(), 1);
        let page = &ir.pages[0];
        assert_eq!(page.width, 595.0);
        assert_eq!(page.blocks.len(), 4);
        assert_eq!(page.reading_order, vec![0, 1, 2, 3]);
        match &page.blocks[0].kind {
            BlockKind::Text(text) => assert_eq!(text, "Hello OCR\nSecond"),
            other => panic!("expected text block, got {other:?}"),
        }
        assert_eq!(page.blocks[0].lines.len(), 2);
        assert_eq!(page.blocks[0].lines[0].glyphs.len(), 9);
        assert_eq!(
            page.blocks[0].lines[0].style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "OCR Sans".to_owned(),
                ..Default::default()
            })
        );
        match &page.blocks[1].kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource,
                    &Some(ResourceRef {
                        kind: ResourceKind::Image,
                        name: "scan-image-1".to_owned(),
                        ..Default::default()
                    })
                );
                assert_eq!(alt.as_deref(), Some("seal"));
            }
            other => panic!("expected image block, got {other:?}"),
        }
        match &page.blocks[2].kind {
            BlockKind::Formula(formula) => {
                assert_eq!(formula.text, "x+1");
                assert_eq!(formula.raw.as_deref(), Some("<m:oMath/>"));
            }
            other => panic!("expected formula block, got {other:?}"),
        }
        assert_eq!(
            page.blocks[3].kind,
            BlockKind::Table {
                rows: 2,
                columns: 3,
                row_spans: Vec::new(),
                column_widths: Vec::new(),
            }
        );
        assert_eq!(ir.resources.len(), 2);
    }
}
