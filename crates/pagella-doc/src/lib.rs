//! Word 97-2003 (`.doc`) binary reader (MS-DOC).
//!
//! Reads the CFB `WordDocument` + `0Table`/`1Table` streams, parses the FIB
//! (File Information Block), follows the CLX piece table, and extracts the
//! document text (compressed CP1252 or UTF-16LE pieces) into IR paragraphs.

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
    source::{ConversionLoss, SourceFormat},
};

/// Errors returned while reading a legacy `.doc` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocError {
    /// CFB container error.
    Cfb(String),
    /// Malformed FIB/CLX structure.
    Format(String),
}

impl core::fmt::Display for DocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Cfb(message) => write!(f, "DOC CFB error: {message}"),
            Self::Format(message) => write!(f, "DOC format error: {message}"),
        }
    }
}

impl std::error::Error for DocError {}

/// Parsed piece table entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Character position starting index (CP).
    pub cp_start: u32,
    /// Character position ending index (exclusive).
    pub cp_end: u32,
    /// File offset into the WordDocument stream.
    pub fc: u32,
    /// Whether the piece uses 8-bit compressed characters.
    pub compressed: bool,
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Parses the `fcClx`/`lcbClx` from a Word 97 FIB.
pub fn clx_location(fib: &[u8]) -> Result<(u32, u32), DocError> {
    if fib.len() < 0x01AA {
        return Err(DocError::Format("FIB shorter than 0x01AA".to_owned()));
    }
    let ident = read_u16(fib, 0).unwrap_or(0);
    if ident != 0xA5EC {
        return Err(DocError::Format(format!("bad FIB wIdent {ident:#06X}")));
    }
    let fc = read_u32(fib, 0x01A2).ok_or_else(|| DocError::Format("fcClx missing".to_owned()))?;
    let lcb = read_u32(fib, 0x01A6).ok_or_else(|| DocError::Format("lcbClx missing".to_owned()))?;
    Ok((fc, lcb))
}

/// Which table stream the FIB requires: true = `1Table`, false = `0Table`.
pub fn uses_one_table(fib: &[u8]) -> bool {
    read_u16(fib, 0x000A).is_some_and(|flags| flags & 0x0200 != 0)
}

/// Parses the CLX (piece table) bytes into pieces.
pub fn parse_clx(clx: &[u8]) -> Result<Vec<Piece>, DocError> {
    let mut offset = 0usize;
    // Skip optional Prc structures (clxt = 0x01).
    loop {
        let Some(kind) = clx.get(offset).copied() else {
            return Err(DocError::Format("CLX has no Pcdt".to_owned()));
        };
        if kind == 0x01 {
            let cb = read_u16(clx, offset + 1)
                .ok_or_else(|| DocError::Format("truncated Prc".to_owned()))?
                as usize;
            offset += 3 + cb;
        } else if kind == 0x02 {
            let lcb = read_u32(clx, offset + 1)
                .ok_or_else(|| DocError::Format("truncated Pcdt".to_owned()))?
                as usize;
            let plc = clx
                .get(offset + 5..offset + 5 + lcb)
                .ok_or_else(|| DocError::Format("truncated PlcPcd".to_owned()))?;
            return parse_plcpcd(plc);
        } else {
            return Err(DocError::Format(format!("unknown CLX kind {kind:#04X}")));
        }
    }
}

fn parse_plcpcd(plc: &[u8]) -> Result<Vec<Piece>, DocError> {
    if plc.len() < 4 {
        return Err(DocError::Format("PlcPcd too short".to_owned()));
    }
    let n = (plc.len() - 4) / 12;
    let cp_bytes = (n + 1) * 4;
    if plc.len() < cp_bytes + n * 8 {
        return Err(DocError::Format("PlcPcd truncated".to_owned()));
    }
    let mut pieces = Vec::with_capacity(n);
    for i in 0..n {
        let cp_start = read_u32(plc, i * 4).unwrap_or(0);
        let cp_end = read_u32(plc, (i + 1) * 4).unwrap_or(0);
        let pcd = cp_bytes + i * 8;
        let fc_raw = read_u32(plc, pcd + 2).unwrap_or(0);
        let compressed = fc_raw & 0x4000_0000 != 0;
        let fc = if compressed {
            (fc_raw & 0x3FFF_FFFF) / 2
        } else {
            fc_raw & 0x3FFF_FFFF
        };
        pieces.push(Piece {
            cp_start,
            cp_end,
            fc,
            compressed,
        });
    }
    Ok(pieces)
}

fn decode_pieces(word: &[u8], pieces: &[Piece]) -> Result<String, DocError> {
    let mut text = String::new();
    for piece in pieces {
        let len = piece.cp_end.saturating_sub(piece.cp_start) as usize;
        if piece.compressed {
            let start = piece.fc as usize;
            let bytes = word
                .get(start..start + len)
                .ok_or_else(|| DocError::Format("compressed piece out of range".to_owned()))?;
            for b in bytes {
                // CP1252-ish: bytes < 0x80 map to ASCII; others map to Latin-1.
                let ch = if *b < 0x80 {
                    *b as char
                } else {
                    char::from_u32(*b as u32).unwrap_or('\u{FFFD}')
                };
                text.push(ch);
            }
        } else {
            let start = piece.fc as usize;
            let bytes = word
                .get(start..start + len * 2)
                .ok_or_else(|| DocError::Format("UTF-16 piece out of range".to_owned()))?;
            let mut units = Vec::with_capacity(len);
            for i in 0..len {
                units.push(u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]));
            }
            text.push_str(&String::from_utf16_lossy(&units));
        }
    }
    Ok(text)
}

/// Extracts document text from a Word 97 `.doc` CFB container.
pub fn doc_to_text(bytes: &[u8]) -> Result<String, DocError> {
    let cfb = pagella_cfb::CfbFile::parse(bytes).map_err(|e| DocError::Cfb(e.to_string()))?;
    let word = cfb
        .read_stream("WordDocument")
        .map_err(|e| DocError::Cfb(e.to_string()))?;
    let (fc_clx, lcb_clx) = clx_location(&word)?;
    let table_name = if uses_one_table(&word) {
        "1Table"
    } else {
        "0Table"
    };
    let table = cfb
        .read_stream(table_name)
        .or_else(|_| {
            cfb.read_stream(if table_name == "1Table" {
                "0Table"
            } else {
                "1Table"
            })
        })
        .map_err(|e| DocError::Cfb(e.to_string()))?;
    let clx = table
        .get(fc_clx as usize..(fc_clx as usize).saturating_add(lcb_clx as usize))
        .ok_or_else(|| DocError::Format("CLX range out of table stream".to_owned()))?;
    let pieces = parse_clx(clx)?;
    decode_pieces(&word, &pieces)
}

/// Reads a `.doc` file into IR paragraphs.
pub fn doc_to_ir(bytes: &[u8]) -> Result<IrDocument, DocError> {
    let text = doc_to_text(bytes)?;
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for line in text.split(['\r', '\u{0007}']) {
        let trimmed = line.trim();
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

    fn build_plc(pieces: &[(u32, u32, u32, bool)]) -> Vec<u8> {
        let n = pieces.len();
        let mut out = Vec::new();
        // Pcdt header
        out.push(0x02);
        out.extend_from_slice(&((n * 12 + 4) as u32).to_le_bytes());
        // CP array: one CP per piece plus the final CP.
        for (start, _, _, _) in pieces {
            out.extend_from_slice(&start.to_le_bytes());
        }
        if let Some((_, last_end, _, _)) = pieces.last() {
            out.extend_from_slice(&last_end.to_le_bytes());
        } else {
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        // PCD entries
        for (_, _, fc, compressed) in pieces {
            out.extend_from_slice(&0u16.to_le_bytes());
            let raw = if *compressed {
                (*fc * 2) | 0x4000_0000
            } else {
                *fc
            };
            out.extend_from_slice(&raw.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        out
    }

    #[test]
    fn parses_mixed_compressed_and_utf16_pieces() {
        let clx = build_plc(&[(0, 5, 0x100, true), (5, 9, 0x200, false)]);
        let pieces = parse_clx(&clx).expect("clx");
        assert_eq!(pieces.len(), 2);
        assert!(pieces[0].compressed);
        assert_eq!(pieces[0].fc, 0x100);
        assert!(!pieces[1].compressed);
        assert_eq!(pieces[1].cp_start, 5);
        assert_eq!(pieces[1].cp_end, 9);

        let mut word = vec![0u8; 0x300];
        word[0x100..0x105].copy_from_slice(b"Hello");
        for (i, ch) in "世界好".encode_utf16().enumerate() {
            word[0x200 + i * 2..0x202 + i * 2].copy_from_slice(&ch.to_le_bytes());
        }
        let text = decode_pieces(&word, &pieces).expect("decode");
        assert!(text.starts_with("Hello"), "{text:?}");
        assert!(text.contains("世"), "{text:?}");
    }

    #[test]
    fn clx_location_validates_ident_and_bounds() {
        let mut fib = vec![0u8; 0x1B0];
        fib[0..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        fib[0x01A2..0x01A6].copy_from_slice(&0x40u32.to_le_bytes());
        fib[0x01A6..0x01AA].copy_from_slice(&0x80u32.to_le_bytes());
        assert_eq!(clx_location(&fib).expect("loc"), (0x40, 0x80));
        let bad = vec![0u8; 0x1B0];
        assert!(clx_location(&bad).is_err());
    }

    #[test]
    fn unknown_clx_kind_errors() {
        assert!(parse_clx(&[0x05, 0, 0, 0]).is_err());
    }
    #[test]
    fn converts_generated_doc_sample_to_ir() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/reverse/office/doc-001.doc"
        );
        let bytes = std::fs::read(path).expect("doc sample");
        let text = doc_to_text(&bytes).expect("text");
        assert!(text.contains("\u{6587}\u{6863}\u{6807}\u{9898}"), "{text}");
        assert!(text.contains("Document body 01"), "{text}");
        let ir = doc_to_ir(&bytes).expect("ir");
        assert_eq!(ir.pages.len(), 1);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert!(matches!(
            &ir.pages[0].blocks[0].kind,
            BlockKind::Text(value) if value.contains("\u{6587}\u{6863}")
        ));
    }

    #[test]
    fn rejects_non_cfb_and_truncated_input() {
        assert!(doc_to_text(b"not a cfb file").is_err());
        assert!(doc_to_ir(b"\xD0\xCF\x11\xE0").is_err());
    }

    #[test]
    fn one_table_flag_reads_from_fib_flags() {
        let mut fib = vec![0u8; 0x40];
        assert!(!uses_one_table(&fib));
        fib[0x0A..0x0C].copy_from_slice(&0x0200u16.to_le_bytes());
        assert!(uses_one_table(&fib));
    }
}
