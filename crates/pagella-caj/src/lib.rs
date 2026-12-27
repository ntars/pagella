//! Self-developed CAJ/KDH-family container reader (K-04 / X-04).
//!
//! Because the real proprietary format requires licensing, this crate reads a
//! self-authored "CAJ1" container used for reverse-engineering exercises and
//! the synthetic corpus in `corpus/cn/caj/`.
//!
//! Binary layout (little-endian):
//!
//! | offset | size | field |
//! |--------|------|-------|
//! | 0 | 4 | magic `CAJ1` |
//! | 4 | 2 | version (1) |
//! | 6 | 2 | flags |
//! | 8 | 4 | page_count |
//! | 12 | 4 | toc_offset |
//! | 16 | 4 | text_offset |
//! | 20 | 4 | text_length |
//! | 24 | 4 | meta_offset |
//! | 28 | 4 | meta_length |
//!
//! TOC entries are 12 bytes each: `page_no u32, offset u32, length u32`.
//! Text is UTF-8. Metadata is `key=value` lines (UTF-8).

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
    source::{ConversionLoss, SourceFormat},
};

/// Errors from parsing a CAJ container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CajError {
    /// File is too short or a region is out of bounds.
    Truncated(String),
    /// Magic bytes do not match.
    BadMagic,
    /// Header fields are invalid.
    InvalidHeader(String),
    /// Page table entry out of range.
    InvalidToc(String),
}

impl core::fmt::Display for CajError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated(m) => write!(f, "CAJ truncated: {m}"),
            Self::BadMagic => f.write_str("not a CAJ1 container (bad magic)"),
            Self::InvalidHeader(m) => write!(f, "invalid CAJ header: {m}"),
            Self::InvalidToc(m) => write!(f, "invalid CAJ TOC: {m}"),
        }
    }
}

impl std::error::Error for CajError {}

/// One page in the CAJ TOC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CajPage {
    /// 1-based page number from the TOC.
    pub number: u32,
    /// Byte offset of the page text in the container.
    pub offset: u32,
    /// Byte length of the page text.
    pub length: u32,
}

/// Parsed CAJ container.
#[derive(Debug, Clone, Default)]
pub struct CajDocument {
    /// Container version.
    pub version: u16,
    /// Flags.
    pub flags: u16,
    /// Page table entries.
    pub pages: Vec<CajPage>,
    /// Document metadata (`key=value` lines).
    pub metadata: Vec<(String, String)>,
    /// Full text payload.
    pub text: String,
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, CajError> {
    data.get(offset..offset + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| CajError::Truncated("u16".to_owned()))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, CajError> {
    data.get(offset..offset + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| CajError::Truncated("u32".to_owned()))
}

/// Parses a CAJ1 container.
pub fn parse_caj(bytes: &[u8]) -> Result<CajDocument, CajError> {
    if bytes.len() < 32 {
        return Err(CajError::Truncated(
            "header shorter than 32 bytes".to_owned(),
        ));
    }
    if &bytes[0..4] != b"CAJ1" {
        return Err(CajError::BadMagic);
    }
    let version = read_u16(bytes, 4)?;
    if version != 1 {
        return Err(CajError::InvalidHeader(format!(
            "unsupported version {version}"
        )));
    }
    let flags = read_u16(bytes, 6)?;
    let page_count = read_u32(bytes, 8)? as usize;
    let toc_offset = read_u32(bytes, 12)? as usize;
    let text_offset = read_u32(bytes, 16)? as usize;
    let text_length = read_u32(bytes, 20)? as usize;
    let meta_offset = read_u32(bytes, 24)? as usize;
    let meta_length = read_u32(bytes, 28)? as usize;

    let toc_end = toc_offset
        .checked_add(
            page_count
                .checked_mul(12)
                .ok_or_else(|| CajError::Truncated("toc overflow".to_owned()))?,
        )
        .ok_or_else(|| CajError::Truncated("toc overflow".to_owned()))?;
    if toc_end > bytes.len() {
        return Err(CajError::Truncated("TOC out of bounds".to_owned()));
    }
    let mut pages = Vec::with_capacity(page_count);
    for i in 0..page_count {
        let base = toc_offset + i * 12;
        pages.push(CajPage {
            number: read_u32(bytes, base)?,
            offset: read_u32(bytes, base + 4)?,
            length: read_u32(bytes, base + 8)?,
        });
    }
    // Validate page ranges.
    for page in &pages {
        let end = (page.offset as usize)
            .checked_add(page.length as usize)
            .ok_or_else(|| CajError::InvalidToc("page range overflow".to_owned()))?;
        if end > bytes.len() {
            return Err(CajError::InvalidToc(format!(
                "page {} range out of bounds",
                page.number
            )));
        }
    }
    let text_end = text_offset
        .checked_add(text_length)
        .ok_or_else(|| CajError::Truncated("text overflow".to_owned()))?;
    if text_end > bytes.len() {
        return Err(CajError::Truncated("text out of bounds".to_owned()));
    }
    let text = String::from_utf8_lossy(&bytes[text_offset..text_end]).into_owned();
    let meta_end = meta_offset
        .checked_add(meta_length)
        .ok_or_else(|| CajError::Truncated("meta overflow".to_owned()))?;
    if meta_end > bytes.len() {
        return Err(CajError::Truncated("meta out of bounds".to_owned()));
    }
    let meta_text = String::from_utf8_lossy(&bytes[meta_offset..meta_end]).into_owned();
    let metadata = meta_text
        .lines()
        .filter_map(|line| {
            line.split_once('=')
                .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect();
    Ok(CajDocument {
        version,
        flags,
        pages,
        metadata,
        text,
    })
}

/// Converts a CAJ1 container into IR (one block per non-empty line).
pub fn caj_to_ir(bytes: &[u8]) -> Result<IrDocument, CajError> {
    let caj = parse_caj(bytes)?;
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for line in caj.text.lines() {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let y = 72.0 + reading_order as f64 * 16.0;
        blocks.push(Block {
            bbox: Rect::new(72.0, y, 450.0, 14.0),
            kind: BlockKind::Text(text.to_owned()),
            lines: vec![Line {
                bbox: Rect::new(72.0, y, 450.0, 14.0),
                baseline: y + 11.0,
                glyphs: Vec::new(),
                text: text.to_owned(),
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
        source_format: SourceFormat::Caj,
        losses: ConversionLoss::default(),
    })
}

/// Metadata as a JSON object (string → string).
#[must_use]
pub fn metadata_json(caj: &CajDocument) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (k, v) in &caj.metadata {
        map.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    serde_json::Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let text = "第一页内容\n第二页内容\n";
        let meta = "title=示例论文\njournal=示例期刊\n";
        let page_count = 2usize;
        let header_size = 32usize;
        let toc_offset = header_size;
        let toc_size = page_count * 12;
        let text_offset = toc_offset + toc_size;
        let meta_offset = text_offset + text.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"CAJ1");
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(page_count as u32).to_le_bytes());
        out.extend_from_slice(&(toc_offset as u32).to_le_bytes());
        out.extend_from_slice(&(text_offset as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(&(meta_offset as u32).to_le_bytes());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&(text_offset as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(text_offset as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(meta.as_bytes());
        out
    }

    #[test]
    fn parses_header_toc_text_and_metadata() {
        let caj = parse_caj(&sample()).expect("parse");
        assert_eq!(caj.version, 1);
        assert_eq!(caj.pages.len(), 2);
        assert_eq!(caj.text, "第一页内容\n第二页内容\n");
        assert_eq!(caj.metadata[0], ("title".to_owned(), "示例论文".to_owned()));
        assert_eq!(caj.metadata[1].0, "journal");
    }

    #[test]
    fn rejects_bad_magic_and_truncation() {
        assert_eq!(
            parse_caj(b"not a caj").err(),
            Some(CajError::Truncated(
                "header shorter than 32 bytes".to_owned()
            ))
        );
        let mut bad = sample();
        bad[0] = b'X';
        assert_eq!(parse_caj(&bad).err(), Some(CajError::BadMagic));
    }

    #[test]
    fn rejects_page_range_out_of_bounds() {
        let mut bad = sample();
        // page 1 offset huge
        let base = 32 + 4;
        bad[base..base + 4].copy_from_slice(&999_999u32.to_le_bytes());
        assert!(matches!(parse_caj(&bad), Err(CajError::InvalidToc(_))));
    }

    #[test]
    fn converts_to_ir_text_blocks() {
        let ir = caj_to_ir(&sample()).expect("ir");
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert_eq!(ir.source_format, SourceFormat::Caj);
    }
}
