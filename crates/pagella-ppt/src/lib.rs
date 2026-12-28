//! PowerPoint 97-2003 (`.ppt`) binary reader.
//!
//! Reads the CFB `PowerPoint Document` stream and walks the record tree,
//! extracting `TextCharsAtom` (UTF-16LE) and `TextBytesAtom` (Latin-1) text.

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
    source::{ConversionLoss, SourceFormat},
};

/// Errors returned while reading a legacy `.ppt` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PptError {
    /// CFB container error.
    Cfb(String),
    /// Malformed record stream.
    Format(String),
}

impl core::fmt::Display for PptError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Cfb(message) => write!(f, "PPT CFB error: {message}"),
            Self::Format(message) => write!(f, "PPT format error: {message}"),
        }
    }
}

impl std::error::Error for PptError {}

const TEXT_CHARS_ATOM: u16 = 0x0FA0;
const TEXT_BYTES_ATOM: u16 = 0x0FA8;

/// Walks PowerPoint records and collects text atoms in order.
pub fn extract_text(stream: &[u8]) -> Result<Vec<String>, PptError> {
    let mut out = Vec::new();
    walk(stream, 0, stream.len(), &mut out, 0)?;
    Ok(out)
}

fn walk(
    stream: &[u8],
    start: usize,
    end: usize,
    out: &mut Vec<String>,
    depth: usize,
) -> Result<(), PptError> {
    if depth > 64 {
        return Err(PptError::Format("record nesting too deep".to_owned()));
    }
    let mut pos = start;
    while pos + 8 <= end {
        let ver_inst = u16::from_le_bytes([stream[pos], stream[pos + 1]]);
        let rec_type = u16::from_le_bytes([stream[pos + 2], stream[pos + 3]]);
        let rec_len = u32::from_le_bytes([
            stream[pos + 4],
            stream[pos + 5],
            stream[pos + 6],
            stream[pos + 7],
        ]) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(rec_len)
            .filter(|e| *e <= end)
            .ok_or_else(|| PptError::Format("record length out of bounds".to_owned()))?;
        let is_container = (ver_inst & 0x000F) == 0x000F;
        if is_container {
            walk(stream, payload_start, payload_end, out, depth + 1)?;
        } else if rec_type == TEXT_CHARS_ATOM {
            let payload = &stream[payload_start..payload_end];
            let units: Vec<u16> = payload
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let text = String::from_utf16_lossy(&units);
            if !text.trim().is_empty() {
                out.push(text);
            }
        } else if rec_type == TEXT_BYTES_ATOM {
            let payload = &stream[payload_start..payload_end];
            let text: String = payload.iter().map(|b| *b as char).collect();
            if !text.trim().is_empty() {
                out.push(text);
            }
        }
        pos = payload_end;
    }
    Ok(())
}

/// Reads a `.ppt` file into IR text blocks.
pub fn ppt_to_ir(bytes: &[u8]) -> Result<IrDocument, PptError> {
    let cfb = pagella_cfb::CfbFile::parse(bytes).map_err(|e| PptError::Cfb(e.to_string()))?;
    let stream = cfb
        .read_stream("PowerPoint Document")
        .map_err(|e| PptError::Cfb(e.to_string()))?;
    let texts = extract_text(&stream)?;
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for text in &texts {
        for part in text.split(['\r', '\n']) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let y = 72.0 + reading_order as f64 * 16.0;
            blocks.push(Block {
                bbox: Rect::new(72.0, y, 440.0, 14.0),
                kind: BlockKind::Text(trimmed.to_owned()),
                lines: vec![Line {
                    bbox: Rect::new(72.0, y, 440.0, 14.0),
                    baseline: y + 11.0,
                    glyphs: Vec::new(),
                    text: trimmed.to_owned(),
                    style: Style::default(),
                }],
                reading_order,
            });
            reading_order += 1;
        }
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
        source_format: SourceFormat::Unknown,
        losses: ConversionLoss::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(ver: u16, rec_type: u16, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let ver_inst = ver & 0x000F;
        out.extend_from_slice(&ver_inst.to_le_bytes());
        out.extend_from_slice(&rec_type.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn extracts_text_atoms_from_nested_records() {
        let mut inner = Vec::new();
        let mut utf16 = Vec::new();
        for ch in "Hello PPT".encode_utf16() {
            utf16.extend_from_slice(&ch.to_le_bytes());
        }
        inner.extend_from_slice(&record(0, TEXT_CHARS_ATOM, &utf16));
        inner.extend_from_slice(&record(0, TEXT_BYTES_ATOM, b"ASCII text"));
        let container = record(0xF, 0x03E8, &inner);
        let texts = extract_text(&container).expect("text");
        assert_eq!(texts.len(), 2);
        assert_eq!(texts[0], "Hello PPT");
        assert_eq!(texts[1], "ASCII text");
    }

    #[test]
    fn out_of_bounds_length_errors() {
        let mut bad = Vec::new();
        bad.extend_from_slice(&0u16.to_le_bytes());
        bad.extend_from_slice(&TEXT_CHARS_ATOM.to_le_bytes());
        bad.extend_from_slice(&10_000u32.to_le_bytes());
        assert!(extract_text(&bad).is_err());
    }
    #[test]
    fn converts_generated_ppt_sample_to_ir() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/reverse/office/ppt-001.ppt"
        );
        let bytes = std::fs::read(path).expect("ppt sample");
        let ir = ppt_to_ir(&bytes).expect("ir");
        assert_eq!(ir.pages.len(), 1);
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(text.contains("\u{4e2d}\u{539f}\u{80fd}\u{6e90}"), "{text}");
        assert!(text.contains("\u{6570}\u{91cf}"), "{text}");
    }

    #[test]
    fn rejects_non_cfb_input() {
        assert!(ppt_to_ir(b"not a cfb").is_err());
        assert!(extract_text(&[0, 0, 0xFF, 0xFF, 1, 0, 0, 0]).is_err());
    }
}
