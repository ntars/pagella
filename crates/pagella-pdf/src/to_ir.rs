//! Conversion from parsed PDF pages to the Pagella document IR.

use pagella_ir::{
    Annotation, AnnotationKind, Block, BlockKind, Color, Document as IrDocument, Glyph, Line,
    Page as IrPage, Point, Rect, ResourceKind, ResourceRef, Style,
};

use crate::document::{Document, Page};
use crate::error::PdfError;
use crate::object::{Dict, Object};
use crate::text_extract::extract_page_text_with_document;

/// Converts a parsed PDF document into the document IR.
///
/// Text spans become one block per span with one line and per-character
/// glyphs. Coordinates are converted from PDF user space (bottom-left origin)
/// into IR page space (top-left origin, `y` growing downward), accounting for
/// page rotation. Font resources are interned into the IR resource table.
/// Images, formulas, and annotations are not yet converted.
pub fn pdf_to_ir(document: &Document) -> Result<IrDocument, PdfError> {
    let pages = document.pages()?;
    let mut resources = Vec::new();
    let mut annotations = Vec::new();
    let mut ir_pages = Vec::with_capacity(pages.len());
    for (index, page) in pages.iter().enumerate() {
        let extracted = extract_page_text_with_document(document, page, index)?;
        let mut blocks = Vec::with_capacity(extracted.spans.len());
        for span in &extracted.spans {
            if span.text.is_empty() {
                continue;
            }
            let font = intern_resource(&mut resources, ResourceKind::Font, span.font_name.clone());
            let (red, green, blue) = span.fill_color.to_rgb();
            let style = Style {
                font: Some(font.clone()),
                font_size: span.font_size,
                color: Color { red, green, blue },
                tracking: 0.0,
                horizontal_scale: 1.0,
                ..Style::default()
            };
            let rect = transform_bbox(page, span.bbox);
            let chars: Vec<char> = span.text.chars().collect();
            let count = chars.len().max(1);
            let direction = baseline_direction(span.transform.a, span.transform.b);
            let extent = projected_extent(span.bbox, direction);
            let mut glyphs = Vec::with_capacity(chars.len());
            for (i, character) in chars.iter().enumerate() {
                let fraction = i as f64 / count as f64;
                let px = span.baseline[0] + direction.0 * extent * fraction;
                let py = span.baseline[1] + direction.1 * extent * fraction;
                let origin = transform_point(page, px, py);
                let next_fraction = (i + 1) as f64 / count as f64;
                let glyph_bbox = Rect::new(
                    rect.x + rect.width * fraction,
                    rect.y,
                    rect.width * (next_fraction - fraction),
                    rect.height,
                );
                glyphs.push(Glyph {
                    bbox: glyph_bbox,
                    origin,
                    character: *character,
                    advance: extent / count as f64,
                    resource: Some(font.clone()),
                });
            }
            let baseline = transform_point(page, span.baseline[0], span.baseline[1]);
            let line = Line {
                bbox: rect,
                baseline: baseline.y,
                glyphs,
                text: span.text.clone(),
                style,
            };
            blocks.push(Block {
                bbox: rect,
                kind: BlockKind::Text(span.text.clone()),
                lines: vec![line],
                reading_order: blocks.len() as u32,
            });
        }
        if let Some(annots) = page
            .dict
            .get("Annots")
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        {
            for value in annots {
                let resolved = document.resolve(&value);
                let Some(dict) = resolved.as_dict_like() else {
                    continue;
                };
                let subtype = dict.get_name("Subtype").unwrap_or("");
                let kind = match subtype {
                    "Link" => AnnotationKind::Link,
                    "Text" | "FreeText" => AnnotationKind::Note,
                    "Highlight" | "Underline" | "Squiggly" | "StrikeOut" => {
                        AnnotationKind::Highlight
                    }
                    "Widget" => AnnotationKind::FormField,
                    _ => AnnotationKind::Other,
                };
                let rect = dict
                    .get("Rect")
                    .map(|value| document.resolve(value))
                    .and_then(|value| value.as_array().map(<[Object]>::to_vec))
                    .and_then(|items| {
                        if items.len() == 4 {
                            Some([
                                numeric_value(document, &items[0])?,
                                numeric_value(document, &items[1])?,
                                numeric_value(document, &items[2])?,
                                numeric_value(document, &items[3])?,
                            ])
                        } else {
                            None
                        }
                    })
                    .map(|raw| transform_bbox(page, raw))
                    .unwrap_or_default();
                let contents = dict
                    .get("Contents")
                    .and_then(|value| decode_text(document, value))
                    .unwrap_or_default();
                let alt = dict
                    .get("Alt")
                    .and_then(|value| decode_text(document, value))
                    .or_else(|| {
                        (subtype == "Widget")
                            .then(|| widget_title(document, dict))
                            .flatten()
                    });
                annotations.push(Annotation {
                    page: index,
                    kind,
                    rect,
                    contents,
                    alt,
                    block: None,
                    resource: None,
                });
            }
        }
        let reading_order = (0..blocks.len() as u32).collect();
        let (width, height) = match page.rotate.rem_euclid(360) {
            90 | 270 => (page.height(), page.width()),
            _ => (page.width(), page.height()),
        };
        ir_pages.push(IrPage {
            width,
            height,
            blocks,
            reading_order,
        });
    }
    Ok(IrDocument {
        pages: ir_pages,
        resources,
        annotations,
        source_format: pagella_ir::source::SourceFormat::Pdf,
        losses: pagella_ir::source::ConversionLoss::default(),
    })
}

fn numeric_value(document: &Document, value: &Object) -> Option<f64> {
    let resolved = document.resolve(value);
    match resolved {
        Object::Integer(value) => Some(value as f64),
        Object::Real(value) => Some(value),
        _ => None,
    }
}

fn decode_text(document: &Document, value: &Object) -> Option<String> {
    let resolved = document.resolve(value);
    let Object::String(bytes) = resolved else {
        return None;
    };
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else {
        Some(bytes.iter().map(|byte| char::from(*byte)).collect())
    }
}

fn widget_title(document: &Document, dict: &Dict) -> Option<String> {
    let mut current = dict.clone();
    for _ in 0..8 {
        if let Some(title) = current
            .get("TU")
            .and_then(|value| decode_text(document, value))
        {
            return Some(title);
        }
        let Some(parent) = current.get("Parent") else {
            break;
        };
        let resolved = document.resolve(parent);
        let Some(next) = resolved.as_dict_like() else {
            break;
        };
        current = next.clone();
    }
    None
}

fn intern_resource(
    resources: &mut Vec<ResourceRef>,
    kind: ResourceKind,
    name: String,
) -> ResourceRef {
    if let Some(existing) = resources
        .iter()
        .find(|resource| resource.kind == kind && resource.name == name)
    {
        return existing.clone();
    }
    let resource = ResourceRef {
        kind,
        name,
        ..Default::default()
    };
    resources.push(resource.clone());
    resource
}

fn baseline_direction(a: f64, b: f64) -> (f64, f64) {
    let length = a.hypot(b);
    if length <= 1e-9 || !length.is_finite() {
        (1.0, 0.0)
    } else {
        (a / length, b / length)
    }
}

fn projected_extent(bbox: [f64; 4], direction: (f64, f64)) -> f64 {
    let corners = [
        (bbox[0], bbox[1]),
        (bbox[2], bbox[1]),
        (bbox[0], bbox[3]),
        (bbox[2], bbox[3]),
    ];
    let mut minimum = f64::INFINITY;
    let mut maximum = f64::NEG_INFINITY;
    for (x, y) in corners {
        let projection = x * direction.0 + y * direction.1;
        minimum = minimum.min(projection);
        maximum = maximum.max(projection);
    }
    (maximum - minimum).max(0.0)
}

fn transform_point(page: &Page, x: f64, y: f64) -> Point {
    let width = page.width();
    let height = page.height();
    let px = x - page.crop_box[0];
    let py = y - page.crop_box[1];
    let (ir_x, ir_y) = match page.rotate.rem_euclid(360) {
        90 => (py, px),
        180 => (width - px, py),
        270 => (height - py, width - px),
        _ => (px, height - py),
    };
    Point { x: ir_x, y: ir_y }
}

fn transform_bbox(page: &Page, bbox: [f64; 4]) -> Rect {
    let corners = [
        transform_point(page, bbox[0], bbox[1]),
        transform_point(page, bbox[2], bbox[1]),
        transform_point(page, bbox[0], bbox[3]),
        transform_point(page, bbox[2], bbox[3]),
    ];
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for point in corners {
        x0 = x0.min(point.x);
        y0 = y0.min(point.y);
        x1 = x1.max(point.x);
        y1 = y1.max(point.y);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    fn text_pdf(rotate: i32) -> Vec<u8> {
        let content = b"BT /F1 12 Tf 10 20 Td (Hi) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate {rotate} /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R /Annots [6 0 R 7 0 R] >>"
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "5 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                content.len(),
                String::from_utf8_lossy(content)
            )
            .as_bytes(),
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"6 0 obj\n<< /Type /Annot /Subtype /Link /Rect [10 20 60 40] /Contents (Go) /Alt (Link alt) >>\nendobj\n",
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"7 0 obj\n<< /Type /Annot /Subtype /Widget /Rect [20 10 80 25] /Parent 8 0 R >>\nendobj\n",
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(b"8 0 obj\n<< /FT /Tx /T (field) /TU (Field title) >>\nendobj\n");
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn converts_pdf_text_to_ir_with_style_glyphs_and_resources() {
        let document = Document::open(text_pdf(0)).expect("open text pdf");
        let ir = pdf_to_ir(&document).expect("convert to ir");
        assert_eq!(ir.pages.len(), 1);
        assert_eq!(ir.resources.len(), 1);
        assert_eq!(ir.resources[0].kind, ResourceKind::Font);
        assert_eq!(ir.resources[0].name, "F1");
        assert_eq!(ir.annotations.len(), 2);
        assert_eq!(ir.annotations[0].kind, AnnotationKind::Link);
        assert_eq!(ir.annotations[0].contents, "Go");
        assert_eq!(ir.annotations[0].alt.as_deref(), Some("Link alt"));
        assert_eq!(ir.annotations[0].rect.x, 10.0);
        assert_eq!(ir.annotations[0].rect.y, 60.0);
        assert_eq!(ir.annotations[0].rect.width, 50.0);
        assert_eq!(ir.annotations[0].rect.height, 20.0);
        assert_eq!(ir.annotations[1].kind, AnnotationKind::FormField);
        assert_eq!(ir.annotations[1].alt.as_deref(), Some("Field title"));
        let page = &ir.pages[0];
        assert_eq!(page.width, 200.0);
        assert_eq!(page.height, 100.0);
        assert_eq!(page.reading_order, vec![0]);
        assert_eq!(page.blocks.len(), 1);
        let block = &page.blocks[0];
        assert_eq!(block.kind, BlockKind::Text("Hi".to_owned()));
        assert_eq!(block.lines.len(), 1);
        let line = &block.lines[0];
        assert_eq!(line.text, "Hi");
        assert_eq!(line.glyphs.len(), 2);
        assert_eq!(line.glyphs[0].character, 'H');
        assert_eq!(line.glyphs[0].origin.x, 10.0);
        assert!((line.glyphs[0].origin.y - 80.0).abs() < 1e-6);
        assert_eq!(line.style.font_size, 12.0);
        assert_eq!(
            line.style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "F1".to_owned(),
                ..Default::default()
            })
        );
        assert!(block.bbox.y > 60.0 && block.bbox.y < 80.0);
        assert!(block.bbox.height > 0.0);
        assert!((line.baseline - 80.0).abs() < 1e-6);
    }

    #[test]
    fn converts_rotated_page_coordinates_and_dimensions() {
        let document = Document::open(text_pdf(90)).expect("open rotated pdf");
        let ir = pdf_to_ir(&document).expect("convert rotated to ir");
        let page = &ir.pages[0];
        assert_eq!(page.width, 100.0);
        assert_eq!(page.height, 200.0);
        let glyph = &page.blocks[0].lines[0].glyphs[0];
        assert!((glyph.origin.x - 20.0).abs() < 1e-6);
        assert!((glyph.origin.y - 10.0).abs() < 1e-6);
    }
}
