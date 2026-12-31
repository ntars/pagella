//! Text extraction with page-space coordinates from content streams.

use crate::content::{interpret_annotations, interpret_page};
use crate::document::{Document, Page};
use crate::error::PdfError;
use crate::geom::{Color, Device, FillRule, Image, Matrix, Path, StrokeStyle, TextRun};

/// One extracted text run with font, baseline, and bounding box.
#[derive(Debug, Clone)]
pub struct TextSpan {
    /// Extracted Unicode text for the run.
    pub text: String,
    /// Font resource name (`F1`, ...).
    pub font_name: String,
    /// Font size in text-space units.
    pub font_size: f64,
    /// Baseline origin in page user space `[x, y]`.
    pub baseline: [f64; 2],
    /// Axis-aligned bounding box in page user space `[x0, y0, x1, y1]`.
    pub bbox: [f64; 4],
    /// Text rendering mode 0..=7.
    pub render_mode: u8,
    /// Fill color at draw time.
    pub fill_color: Color,
    /// Full text rendering matrix (text space to page user space).
    pub transform: Matrix,
}

/// Extracted text for one page.
#[derive(Debug, Clone)]
pub struct PageText {
    /// Zero-based page index.
    pub page_index: usize,
    /// Page crop-box width in points.
    pub width: f64,
    /// Page crop-box height in points.
    pub height: f64,
    /// Extracted text runs in content order.
    pub spans: Vec<TextSpan>,
}

/// Extracts text runs from one page using `document` to resolve resources.
pub fn extract_page_text_with_document(
    document: &Document,
    page: &Page,
    page_index: usize,
) -> Result<PageText, PdfError> {
    let mut collector = SpanCollector { spans: Vec::new() };
    interpret_page(document, page, &mut collector)?;
    let _ = interpret_annotations(document, page, &mut collector);
    Ok(PageText {
        page_index,
        width: page.width(),
        height: page.height(),
        spans: collector.spans,
    })
}

/// Streams text runs for one page to `emit` without retaining every span in
/// memory (used by `pagella text` for large documents).
pub fn visit_page_text_with_document<F: FnMut(TextSpan)>(
    document: &Document,
    page: &Page,
    mut emit: F,
) -> Result<(), PdfError> {
    let mut collector = StreamingCollector { emit: &mut emit };
    interpret_page(document, page, &mut collector)?;
    let _ = interpret_annotations(document, page, &mut collector);
    Ok(())
}

/// Extracts text with coordinates for every page of a document.
pub fn extract_text(document: &Document) -> Result<Vec<PageText>, PdfError> {
    let pages = document.pages()?;
    let mut out = Vec::with_capacity(pages.len());
    for (index, page) in pages.iter().enumerate() {
        out.push(extract_page_text_with_document(document, page, index)?);
    }
    Ok(out)
}

fn span_from_run(run: &TextRun) -> Option<TextSpan> {
    let font = run.font.as_ref()?;
    let codes = font.decode_codes(&run.bytes);
    let mut text = String::new();
    let vertical = font.is_vertical();
    let mut advance_em = 0.0f64;
    for &code in &codes {
        if let Some(mapped) = font.unicode(code) {
            text.push_str(mapped);
        } else if let Some(character) = font.unicode_for_code(code) {
            text.push(character);
        } else {
            text.push('\u{FFFD}');
        }
        let mut spacing = run.char_spacing;
        if code == 32 && !font.is_cid {
            spacing += run.word_spacing;
        }
        let spacing_em = if run.font_size.abs() > 1e-9 {
            spacing / run.font_size
        } else {
            0.0
        };
        if vertical {
            advance_em += font.vertical_metrics(code).0 / 1000.0 + spacing_em;
        } else {
            advance_em += font.width(code) / 1000.0 + spacing_em;
        }
    }
    if text.is_empty() {
        return None;
    }
    let baseline_point = run.transform.apply(0.0, 0.0);
    let corners: [(f64, f64); 4] = if vertical {
        [
            (-0.5, 0.0),
            (0.5, 0.0),
            (-0.5, advance_em),
            (0.5, advance_em),
        ]
    } else {
        [
            (0.0, 0.8),
            (advance_em, 0.8),
            (0.0, -0.2),
            (advance_em, -0.2),
        ]
    };
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for (x, y) in corners {
        let (tx, ty) = run.transform.apply(x, y);
        x0 = x0.min(tx);
        y0 = y0.min(ty);
        x1 = x1.max(tx);
        y1 = y1.max(ty);
    }
    Some(TextSpan {
        text,
        font_name: run.font_name.clone(),
        font_size: run.font_size,
        baseline: [baseline_point.0, baseline_point.1],
        bbox: [x0, y0, x1, y1],
        render_mode: run.render_mode,
        fill_color: run.fill_color,
        transform: run.transform,
    })
}

struct SpanCollector {
    spans: Vec<TextSpan>,
}

impl SpanCollector {
    fn collect(&mut self, run: &TextRun) {
        if let Some(span) = span_from_run(run) {
            self.spans.push(span);
        }
    }
}

struct StreamingCollector<'a, F: FnMut(TextSpan)> {
    emit: &'a mut F,
}

impl<F: FnMut(TextSpan)> StreamingCollector<'_, F> {
    fn collect(&mut self, run: &TextRun) {
        if let Some(span) = span_from_run(run) {
            (self.emit)(span);
        }
    }
}

impl Device for SpanCollector {
    fn fill_path(&mut self, _path: &Path, _rule: FillRule, _color: Color, _transform: &Matrix) {}

    fn stroke_path(
        &mut self,
        _path: &Path,
        _style: &StrokeStyle,
        _color: Color,
        _transform: &Matrix,
    ) {
    }

    fn clip_path(&mut self, _path: &Path, _rule: FillRule, _transform: &Matrix) {}

    fn draw_text(&mut self, run: &TextRun) {
        self.collect(run);
    }

    fn record_text(&mut self, run: &TextRun) {
        self.collect(run);
    }

    fn draw_image(&mut self, _image: &Image, _transform: &Matrix, _fill_color: Color) {}
}

impl<F: FnMut(TextSpan)> Device for StreamingCollector<'_, F> {
    fn fill_path(&mut self, _path: &Path, _rule: FillRule, _color: Color, _transform: &Matrix) {}

    fn stroke_path(
        &mut self,
        _path: &Path,
        _style: &StrokeStyle,
        _color: Color,
        _transform: &Matrix,
    ) {
    }

    fn clip_path(&mut self, _path: &Path, _rule: FillRule, _transform: &Matrix) {}

    fn draw_text(&mut self, run: &TextRun) {
        self.collect(run);
    }

    fn record_text(&mut self, run: &TextRun) {
        self.collect(run);
    }

    fn draw_image(&mut self, _image: &Image, _transform: &Matrix, _fill_color: Color) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_pdf() -> Vec<u8> {
        let content = b"BT /F1 12 Tf 10 20 Td (Hi) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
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
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn extracts_text_with_font_size_baseline_and_bbox() {
        let document = Document::open(text_pdf()).expect("open text pdf");
        let pages = extract_text(&document).expect("extract");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].width, 200.0);
        assert_eq!(pages[0].height, 100.0);
        assert_eq!(pages[0].spans.len(), 1);
        let span = &pages[0].spans[0];
        assert_eq!(span.text, "Hi");
        assert_eq!(span.font_name, "F1");
        assert_eq!(span.font_size, 12.0);
        assert!((span.baseline[0] - 10.0).abs() < 1e-6);
        assert!((span.baseline[1] - 20.0).abs() < 1e-6);
        assert!(span.bbox[0] <= span.bbox[2]);
        assert!(span.bbox[1] <= span.bbox[3]);
        assert!(span.bbox[2] > 10.0);
        assert!(span.bbox[3] > 20.0);
    }

    fn annotation_text_pdf() -> Vec<u8> {
        let page_content = b"BT /F1 12 Tf 10 20 Td (Body) Tj ET";
        let appearance = b"BT /F1 10 Tf 5 5 Td (Note) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R /Annots [6 0 R] >>".to_owned(),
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
                page_content.len(),
                String::from_utf8_lossy(page_content)
            )
            .as_bytes(),
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"6 0 obj\n<< /Type /Annot /Subtype /FreeText /Rect [20 30 120 60] /AP << /N 7 0 R >> >>\nendobj\n",
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "7 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 100 30] /Resources << /Font << /F1 4 0 R >> >> /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                appearance.len(),
                String::from_utf8_lossy(appearance)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn extracts_text_from_annotation_appearance_stream() {
        let document = Document::open(annotation_text_pdf()).expect("open annotation pdf");
        let pages = document.pages().expect("pages");
        let extracted = extract_page_text_with_document(&document, &pages[0], 0)
            .expect("extract page with annotation");
        let texts: Vec<&str> = extracted
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(texts, ["Body", "Note"]);
        assert_eq!(extracted.spans[0].font_size, 12.0);
        assert_eq!(extracted.spans[1].font_size, 10.0);
    }

    fn type3_text_pdf() -> Vec<u8> {
        let page_content = b"BT /F1 12 Tf 10 20 Td (A) Tj ET";
        let charproc = b"600 0 d0 600 0 0 0 1000 1000 d1 0 0 1000 1000 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 6 0 R >> /Encoding << /Type /Encoding /Differences [65 /A] >> /FirstChar 65 /LastChar 65 /Widths [600] >>".to_owned(),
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
                page_content.len(),
                String::from_utf8_lossy(page_content)
            )
            .as_bytes(),
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "6 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                charproc.len(),
                String::from_utf8_lossy(charproc)
            )
            .as_bytes(),
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn extracts_type3_glyph_text_without_rendering_fallback() {
        let document = Document::open(type3_text_pdf()).expect("open type3 pdf");
        let pages = document.pages().expect("pages");
        let extracted =
            extract_page_text_with_document(&document, &pages[0], 0).expect("extract type3 page");
        assert_eq!(extracted.spans.len(), 1);
        let span = &extracted.spans[0];
        assert_eq!(span.text, "A");
        assert_eq!(span.font_name, "F1");
        assert_eq!(span.font_size, 12.0);
        assert_eq!(span.baseline, [10.0, 20.0]);
        assert!(span.bbox[0] <= 10.0 && span.bbox[2] >= 10.0);
    }

    fn vertical_tz_pdf() -> Vec<u8> {
        let page_content = b"BT /F1 10 Tf 200 Tz 20 700 Td <0001> Tj ET\nBT /F1 10 Tf 200 Tz 20 700 Td [<0001> -500 <0001>] TJ ET";
        let to_unicode =
            b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n1 beginbfchar <0001> <0041> endbfchar";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
            String::new(),
            "<< /Type /Font /Subtype /Type0 /BaseFont /Test /Encoding /Identity-V /DescendantFonts [6 0 R] /ToUnicode 8 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Test /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 1000 /DW2 [880 -1000] /W2 [1 [-600 400 880]] /FontDescriptor 7 0 R >>".to_owned(),
            "<< /Type /FontDescriptor /FontName /Test /Flags 4 /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>".to_owned(),
            String::new(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            if index == 3 {
                pdf.extend_from_slice(
                    format!(
                        "4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                        page_content.len(),
                        String::from_utf8_lossy(page_content)
                    )
                    .as_bytes(),
                );
            } else if index == 7 {
                pdf.extend_from_slice(
                    format!(
                        "8 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                        to_unicode.len(),
                        String::from_utf8_lossy(to_unicode)
                    )
                    .as_bytes(),
                );
            } else {
                pdf.extend_from_slice(
                    format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes(),
                );
            }
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn vertical_writing_ignores_tz_for_advance_and_tj() {
        let document = Document::open(vertical_tz_pdf()).expect("open vertical tz pdf");
        let pages = document.pages().expect("pages");
        let extracted =
            extract_page_text_with_document(&document, &pages[0], 0).expect("extract vertical");
        assert_eq!(extracted.spans.len(), 3);
        for span in &extracted.spans {
            assert_eq!(span.text, "A");
            assert!(
                (span.transform.a - 20.0).abs() < 1e-6,
                "{:?}",
                span.transform
            );
            assert!(
                (span.transform.d - 10.0).abs() < 1e-6,
                "{:?}",
                span.transform
            );
        }
        assert_eq!(extracted.spans[0].baseline, [20.0, 700.0]);
        assert_eq!(extracted.spans[1].baseline, [20.0, 700.0]);
        assert!(
            (extracted.spans[2].baseline[1] - 699.0).abs() < 1e-6,
            "vertical TJ adjustment must ignore Tz: {:?}",
            extracted.spans[2].baseline
        );
        assert_eq!(extracted.spans[2].baseline[0], 20.0);
    }

    #[test]
    fn streaming_visitor_matches_collected_spans() {
        let document = Document::open(text_pdf()).expect("open text pdf");
        let pages = document.pages().expect("pages");
        let collected = extract_page_text_with_document(&document, &pages[0], 0).expect("extract");
        let mut streamed = Vec::new();
        visit_page_text_with_document(&document, &pages[0], |span| streamed.push(span))
            .expect("visit");
        assert_eq!(streamed.len(), collected.spans.len());
        for (streamed, collected) in streamed.iter().zip(&collected.spans) {
            assert_eq!(streamed.text, collected.text);
            assert_eq!(streamed.font_name, collected.font_name);
            assert_eq!(streamed.bbox, collected.bbox);
        }
    }
}
