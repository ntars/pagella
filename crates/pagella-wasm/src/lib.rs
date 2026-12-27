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
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| JsValue::from_str(&format!("PDF open failed: {error}")))?;
    let pages = document
        .pages()
        .map_err(|error| JsValue::from_str(&format!("page tree failed: {error}")))?;
    let mut out = Vec::new();
    for page in &pages {
        let text =
            pagella_pdf::text_extract::extract_page_text_with_document(&document, page, page.index)
                .map_err(|error| JsValue::from_str(&format!("text extraction failed: {error}")))?;
        out.push(serde_json::json!({
            "page": page.index + 1,
            "spans": text.spans.iter().map(|span| serde_json::json!({
                "text": span.text,
                "bbox": span.bbox,
            })).collect::<Vec<_>>(),
        }));
    }
    serde_json::to_string(&out).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Renders the first page of a PDF at `dpi` and returns base64 PNG.
#[wasm_bindgen]
pub fn render_pdf_to_png_base64(bytes: &[u8], dpi: f64) -> Result<String, JsValue> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| JsValue::from_str(&format!("PDF open failed: {error}")))?;
    let pages = document
        .pages()
        .map_err(|error| JsValue::from_str(&format!("page tree failed: {error}")))?;
    let page = pages
        .first()
        .ok_or_else(|| JsValue::from_str("document has no pages"))?;
    let rendered = pagella_render::render_page(&document, page, dpi)
        .map_err(|error| JsValue::from_str(&format!("render failed: {error}")))?;
    let png = pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
    Ok(base64_encode(&png))
}

/// Validates a PDF against a profile (`basic|pdfa|pdfua|signature`).
#[wasm_bindgen]
pub fn validate_pdf(bytes: &[u8], profile: &str) -> Result<String, JsValue> {
    let document = pagella_pdf::Document::open(bytes.to_vec())
        .map_err(|error| JsValue::from_str(&format!("PDF open failed: {error}")))?;
    let report = pagella_write::validate_document(&document, profile)
        .map_err(|error| JsValue::from_str(&format!("validate failed: {error}")))?;
    serde_json::to_string(&serde_json::json!({
        "profile": report.profile,
        "valid": report.is_valid(),
        "issues": report.issues.iter().map(|issue| serde_json::json!({
            "code": issue.code,
            "message": issue.message,
        })).collect::<Vec<_>>(),
    }))
    .map_err(|error| JsValue::from_str(&error.to_string()))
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
}
