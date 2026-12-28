//! WASM bindings for Pagella (W-15).
//!
//! Exports a small set of document functions for browsers:
//! `version`, `text_extract`, `render_pdf_to_png_base64`, `validate_pdf`.

#![forbid(unsafe_code)]

use wasm_bindgen::prelude::*;

/// Engine version string.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Extracts positioned text from a PDF and returns JSON.
#[wasm_bindgen]
pub fn text_extract(bytes: &[u8]) -> Result<String, JsValue> {
    text_extract_impl(bytes).map_err(|error| JsValue::from_str(&error))
}

fn text_extract_impl(bytes: &[u8]) -> Result<String, String> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| format!("PDF open failed: {error}"))?;
    let pages = document
        .pages()
        .map_err(|error| format!("page tree failed: {error}"))?;
    let mut out = Vec::new();
    for page in &pages {
        let text =
            pagella_pdf::text_extract::extract_page_text_with_document(&document, page, page.index)
                .map_err(|error| format!("text extraction failed: {error}"))?;
        out.push(serde_json::json!({
            "page": page.index + 1,
            "spans": text.spans.iter().map(|span| serde_json::json!({
                "text": span.text,
                "bbox": span.bbox,
            })).collect::<Vec<_>>(),
        }));
    }
    serde_json::to_string(&out).map_err(|error| error.to_string())
}

/// Renders the first page of a PDF at `dpi` and returns base64 PNG.
#[wasm_bindgen]
pub fn render_pdf_to_png_base64(bytes: &[u8], dpi: f64) -> Result<String, JsValue> {
    render_pdf_to_png_base64_impl(bytes, dpi).map_err(|error| JsValue::from_str(&error))
}

fn render_pdf_to_png_base64_impl(bytes: &[u8], dpi: f64) -> Result<String, String> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| format!("PDF open failed: {error}"))?;
    let pages = document
        .pages()
        .map_err(|error| format!("page tree failed: {error}"))?;
    let page = pages
        .first()
        .ok_or_else(|| "document has no pages".to_owned())?;
    let rendered = pagella_render::render_page(&document, page, dpi)
        .map_err(|error| format!("render failed: {error}"))?;
    let png = pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
    Ok(base64_encode(&png))
}

/// Validates a PDF against a profile (`basic|pdfa|pdfua|signature`).
#[wasm_bindgen]
pub fn validate_pdf(bytes: &[u8], profile: &str) -> Result<String, JsValue> {
    validate_pdf_impl(bytes, profile).map_err(|error| JsValue::from_str(&error))
}

fn validate_pdf_impl(bytes: &[u8], profile: &str) -> Result<String, String> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| format!("PDF open failed: {error}"))?;
    let report = pagella_write::validate_document(&document, profile)
        .map_err(|error| format!("validate failed: {error}"))?;
    serde_json::to_string(&serde_json::json!({
        "profile": report.profile,
        "valid": report.is_valid(),
        "issues": report.issues.iter().map(|issue| serde_json::json!({
            "code": issue.code,
            "message": issue.message,
        })).collect::<Vec<_>>(),
    }))
    .map_err(|error| error.to_string())
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b[1] & 0x0F) << 2) | (b[2] >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b[2] & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_small_buffers() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
    }
    fn minimal_pdf() -> Vec<u8> {
        use pagella_ir::{Block, BlockKind, Document, Line, Page, Rect};
        let document = Document {
            pages: vec![Page {
                width: 200.0,
                height: 200.0,
                blocks: vec![Block {
                    bbox: Rect::new(10.0, 10.0, 120.0, 14.0),
                    kind: BlockKind::Text("WasmTest".to_owned()),
                    lines: vec![Line {
                        bbox: Rect::new(10.0, 10.0, 120.0, 14.0),
                        baseline: 20.0,
                        glyphs: Vec::new(),
                        text: "WasmTest".to_owned(),
                        style: pagella_ir::Style::default(),
                    }],
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        pagella_write::ir_to_pdf(&document).expect("pdf")
    }

    #[test]
    fn exports_version_and_document_functions() {
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
        let pdf = minimal_pdf();
        let extracted = text_extract(&pdf).expect("text_extract");
        let value: serde_json::Value = serde_json::from_str(&extracted).expect("json");
        assert_eq!(value.as_array().map(Vec::len), Some(1));
        assert!(extracted.contains("WasmTest"), "{extracted}");

        let png_base64 = render_pdf_to_png_base64(&pdf, 72.0).expect("render");
        assert!(
            png_base64.starts_with("iVBOR"),
            "{}",
            &png_base64[..12.min(png_base64.len())]
        );

        let validated = validate_pdf(&pdf, "basic").expect("validate");
        let report: serde_json::Value = serde_json::from_str(&validated).expect("json");
        assert_eq!(report["profile"], "basic");
        assert_eq!(report["valid"], true);
    }

    #[test]
    fn export_impls_return_errors_as_strings() {
        assert!(text_extract_impl(b"not a pdf").is_err());
        assert!(render_pdf_to_png_base64_impl(b"not a pdf", 72.0).is_err());
        // Garbage input yields an invalid report rather than a hard error.
        let report = validate_pdf_impl(b"not a pdf", "basic").expect("report");
        assert!(report.contains("\"valid\":false"), "{report}");
    }
}
