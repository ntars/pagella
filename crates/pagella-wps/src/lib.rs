//! UOF 2.0 (GB/T 33190-2016) and WPS `.wps/.et/.dps` readers.
//!
//! UOF 2.0 is a ZIP package of XML parts (`uof.xml`, `content.xml`,
//! `styles.xml`, `meta.xml`). The reader extracts paragraph text from
//! `content.xml` into IR text blocks.
//!
//! WPS `.wps/.et/.dps` packages may be CFB containers or ZIP-based OOXML
//! lookalikes; only the ZIP/XML variant is parsed here (the CFB variant is
//! X-02/X-03 follow-up work).

#![forbid(unsafe_code)]

use std::io::{Cursor, Read};

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
    source::{ConversionLoss, SourceFormat},
};
use roxmltree::Document as XmlDocument;
use zip::ZipArchive;

/// Errors returned while reading a UOF/WPS package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WpsError {
    /// ZIP container error.
    Zip(String),
    /// XML parse error.
    Xml(String),
    /// No readable content part.
    MissingContent,
}

impl core::fmt::Display for WpsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "WPS/UOF zip error: {error}"),
            Self::Xml(error) => write!(f, "WPS/UOF XML error: {error}"),
            Self::MissingContent => f.write_str("WPS/UOF package has no content.xml"),
        }
    }
}

impl std::error::Error for WpsError {}

fn read_utf8(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, WpsError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|error| WpsError::Zip(error.to_string()))?;
    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(|error| WpsError::Zip(error.to_string()))?;
    Ok(text)
}

/// Reads a UOF 2.0 package into IR.
pub fn uof_to_ir(bytes: &[u8]) -> Result<IrDocument, WpsError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| WpsError::Zip(error.to_string()))?;
    let content_xml = read_utf8(&mut archive, "content.xml")
        .or_else(|_| read_utf8(&mut archive, "uof.xml"))
        .map_err(|_| WpsError::MissingContent)?;
    let doc = XmlDocument::parse(&content_xml).map_err(|error| WpsError::Xml(error.to_string()))?;
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for para in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "p" | "Paragraph" | "text"))
    {
        let text: String = para
            .descendants()
            .filter(|n| n.is_element() && matches!(n.tag_name().name(), "t" | "Text" | "span"))
            .filter_map(|n| n.text())
            .collect::<String>();
        let text = if text.is_empty() {
            para.text().unwrap_or("").trim().to_owned()
        } else {
            text
        };
        if text.is_empty() {
            continue;
        }
        let y = 72.0 + reading_order as f64 * 16.0;
        blocks.push(Block {
            bbox: Rect::new(72.0, y, 440.0, 14.0),
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox: Rect::new(72.0, y, 440.0, 14.0),
                baseline: y + 11.0,
                glyphs: Vec::new(),
                text,
                style: Style::default(),
            }],
            reading_order,
        });
        reading_order += 1;
    }
    Ok(IrDocument {
        pages: vec![Page {
            width: 595.0,
            height: 842.0,
            blocks,
            reading_order: (0..reading_order).collect(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: SourceFormat::Uof,
        losses: ConversionLoss::default(),
    })
}

/// Reads a WPS `.wps/.et/.dps` package into IR. ZIP/OOXML-like containers are
/// supported; CFB binary containers return a clear error.
pub fn wps_to_ir(bytes: &[u8]) -> Result<IrDocument, WpsError> {
    if bytes.starts_with(b"PK\x03\x04") {
        let mut ir = uof_to_ir(bytes)?;
        ir.source_format = SourceFormat::Wps;
        return Ok(ir);
    }
    Err(WpsError::Zip(
        "WPS CFB container not supported yet (X-02/X-03 follow-up)".to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_uof(paragraphs: &[&str]) -> Vec<u8> {
        let body: String = paragraphs
            .iter()
            .map(|p| format!("<uof:Paragraph><uof:Text>{p}</uof:Text></uof:Paragraph>"))
            .collect();
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><uof:UOF xmlns:uof="urn:uof"><uof:Content>{body}</uof:Content></uof:UOF>"#
        );
        let mut buf = Vec::new();
        {
            let mut cursor = std::io::Cursor::new(&mut buf);
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("content.xml", options).expect("start");
            use std::io::Write;
            zip.write_all(content.as_bytes()).expect("write");
            zip.finish().expect("finish");
        }
        buf
    }

    #[test]
    fn parses_uof_paragraphs_to_ir() {
        let bytes = sample_uof(&["第一段", "Second paragraph"]);
        let ir = uof_to_ir(&bytes).expect("uof");
        assert_eq!(ir.source_format, SourceFormat::Uof);
        assert_eq!(ir.pages.len(), 1);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        let text: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(text, vec!["第一段", "Second paragraph"]);
    }

    #[test]
    fn wps_zip_variant_reads_and_cfb_errors() {
        let bytes = sample_uof(&["WPS content"]);
        let ir = wps_to_ir(&bytes).expect("wps zip");
        assert_eq!(ir.source_format, SourceFormat::Wps);
        assert!(wps_to_ir(b"\xD0\xCF\x11\xE0").is_err());
    }
}
