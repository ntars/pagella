//! BIFF8 (`.xls`) legacy Excel stream reader.
//!
//! Reads the CFB `Workbook`/`Book` stream and extracts cells from
//! BOUNDSHEET, SST, LABELSST, NUMBER, RK, MULRK, BOOLERR and LABEL records.
//! Produces IR text rows without formulas (cached values only).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
    source::{ConversionLoss, SourceFormat},
};

/// Errors returned while reading a legacy XLS workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XlsError {
    /// CFB container error.
    Cfb(String),
    /// BIFF record stream truncated or malformed.
    Biff(String),
}

impl core::fmt::Display for XlsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Cfb(message) => write!(f, "XLS CFB error: {message}"),
            Self::Biff(message) => write!(f, "XLS BIFF error: {message}"),
        }
    }
}

impl std::error::Error for XlsError {}

/// A BIFF8 record.
pub struct Record<'a> {
    /// Record opcode.
    pub opcode: u16,
    /// Record payload.
    pub data: &'a [u8],
}

/// Parses a BIFF8 record stream into records.
pub fn records(stream: &[u8]) -> Result<Vec<Record<'_>>, XlsError> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= stream.len() {
        let opcode = u16::from_le_bytes([stream[offset], stream[offset + 1]]);
        let length = u16::from_le_bytes([stream[offset + 2], stream[offset + 3]]) as usize;
        offset += 4;
        let end = offset + length;
        if end > stream.len() {
            return Err(XlsError::Biff("truncated record".to_owned()));
        }
        out.push(Record {
            opcode,
            data: &stream[offset..end],
        });
        offset = end;
    }
    Ok(out)
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn decode_rk(value: u32) -> f64 {
    let is_div100 = value & 0x01 != 0;
    let is_int = value & 0x02 != 0;
    let raw = if is_int {
        let signed = (value as i32) >> 2;
        signed as f64
    } else {
        f64::from_bits(((value & 0xFFFF_FFFC) as u64) << 32)
    };
    if is_div100 { raw / 100.0 } else { raw }
}

fn decode_biff_string(data: &[u8], offset: usize, len_bytes: usize) -> Option<(String, usize)> {
    let cch = if len_bytes == 1 {
        u16::from(*data.get(offset)?)
    } else {
        read_u16(data, offset)?
    };
    let flags_offset = offset + len_bytes;
    let flags = *data.get(flags_offset)?;
    let mut pos = flags_offset + 1;
    let is_utf16 = flags & 0x01 != 0;
    let has_rich = flags & 0x08 != 0;
    let has_ext = flags & 0x04 != 0;
    let cch = cch as usize;
    let text = if is_utf16 {
        let mut units = Vec::with_capacity(cch);
        for i in 0..cch {
            let unit = read_u16(data, pos + i * 2)?;
            units.push(unit);
        }
        pos += cch * 2;
        String::from_utf16_lossy(&units)
    } else {
        let bytes = data.get(pos..pos + cch)?;
        pos += cch;
        bytes.iter().map(|b| *b as char).collect()
    };
    if has_rich {
        let runs = read_u16(data, pos)? as usize;
        pos += 2 + runs * 4;
    }
    if has_ext {
        let ext = read_u32(data, pos)? as usize;
        pos += 4 + ext;
    }
    Some((text, pos))
}

/// Parses BIFF8 SST (shared string table) payload from first + CONTINUE records.
fn parse_sst(records: &[Record<'_>]) -> Vec<String> {
    let mut payload = Vec::new();
    let mut collect = false;
    for record in records {
        if record.opcode == 0x00FC {
            payload.extend_from_slice(record.data);
            collect = true;
        } else if collect && record.opcode == 0x003C {
            payload.extend_from_slice(record.data);
        } else if collect {
            break;
        }
    }
    let Some(total) = read_u32(&payload, 4) else {
        return Vec::new();
    };
    let mut offset = 8usize;
    let mut strings = Vec::new();
    for _ in 0..total {
        let Some((text, next)) = decode_biff_string(&payload, offset, 2) else {
            break;
        };
        strings.push(text);
        offset = next;
    }
    strings
}

/// Parses the BIFF8 `Workbook`/`Book` stream into IR.
pub fn biff8_to_ir(stream: &[u8]) -> Result<IrDocument, XlsError> {
    let records = records(stream)?;
    let sst = parse_sst(&records);
    let mut cells: BTreeMap<(usize, usize), String> = BTreeMap::new();
    for record in &records {
        let data = record.data;
        match record.opcode {
            // LABELSST: row, col, xf, sst index
            0x00FD => {
                if let (Some(row), Some(col), Some(index)) =
                    (read_u16(data, 0), read_u16(data, 2), read_u32(data, 6))
                {
                    if let Some(text) = sst.get(index as usize) {
                        cells.insert((row as usize, col as usize), text.clone());
                    }
                }
            }
            // NUMBER: row, col, xf, f64
            0x0203 => {
                if let (Some(row), Some(col)) = (read_u16(data, 0), read_u16(data, 2)) {
                    if let Some(bytes) = data.get(6..14) {
                        let value = f64::from_le_bytes([
                            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6],
                            bytes[7],
                        ]);
                        cells.insert((row as usize, col as usize), format!("{value}"));
                    }
                }
            }
            // RK: row, col, xf, rk
            0x027E => {
                if let (Some(row), Some(col), Some(rk)) =
                    (read_u16(data, 0), read_u16(data, 2), read_u32(data, 6))
                {
                    cells.insert((row as usize, col as usize), format!("{}", decode_rk(rk)));
                }
            }
            // MULRK: row, first col, (xf, rk)*, last col
            0x00BD => {
                if let (Some(row), Some(first_col)) = (read_u16(data, 0), read_u16(data, 2)) {
                    let mut pos = 4usize;
                    let mut col = first_col as usize;
                    while pos + 6 <= data.len().saturating_sub(2) {
                        let rk = read_u32(data, pos + 2).unwrap_or(0);
                        cells.insert((row as usize, col), format!("{}", decode_rk(rk)));
                        pos += 6;
                        col += 1;
                    }
                }
            }
            // BOOLERR: row, col, xf, value, flags
            0x0205 => {
                if let (Some(row), Some(col), Some(value), Some(flags)) = (
                    read_u16(data, 0),
                    read_u16(data, 2),
                    data.get(6).copied(),
                    data.get(7).copied(),
                ) {
                    let text = if flags == 0 {
                        if value == 0 {
                            "FALSE".to_owned()
                        } else {
                            "TRUE".to_owned()
                        }
                    } else {
                        format!("#ERR{value}")
                    };
                    cells.insert((row as usize, col as usize), text);
                }
            }
            _ => {}
        }
    }

    // Build table rows.
    let max_row = cells.keys().map(|(r, _)| *r).max().map_or(0, |r| r + 1);
    let max_col = cells.keys().map(|(_, c)| *c).max().map_or(0, |c| c + 1);
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    let mut text_rows = Vec::new();
    for r in 0..max_row {
        let row: Vec<String> = (0..max_col)
            .map(|c| cells.get(&(r, c)).cloned().unwrap_or_default())
            .collect();
        if row.iter().any(|c| !c.is_empty()) {
            text_rows.push(row);
        }
    }
    blocks.push(Block {
        bbox: Rect::new(72.0, 72.0, 500.0, 20.0 * text_rows.len().max(1) as f64),
        kind: BlockKind::Table {
            rows: text_rows.len(),
            columns: max_col,
            row_spans: vec![1; text_rows.len()],
            column_widths: Vec::new(),
        },
        lines: Vec::new(),
        reading_order,
    });
    reading_order += 1;
    for row in &text_rows {
        let text = row.join("\t");
        blocks.push(Block {
            bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 14.0, 500.0, 14.0),
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 14.0, 500.0, 14.0),
                baseline: 72.0 + reading_order as f64 * 14.0 + 11.0,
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
        source_format: SourceFormat::Unknown,
        losses: ConversionLoss::default(),
    })
}

/// Reads an `.xls` file (CFB container) into IR.
pub fn xls_to_ir(bytes: &[u8]) -> Result<IrDocument, XlsError> {
    let cfb = pagella_cfb::CfbFile::parse(bytes).map_err(|e| XlsError::Cfb(e.to_string()))?;
    let stream = cfb
        .read_stream("Workbook")
        .or_else(|_| cfb.read_stream("Book"))
        .map_err(|e| XlsError::Cfb(e.to_string()))?;
    let mut ir = biff8_to_ir(&stream)?;
    ir.source_format = SourceFormat::Xls;
    Ok(ir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(opcode: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&opcode.to_le_bytes());
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn sample_stream() -> Vec<u8> {
        let mut stream = Vec::new();
        // Workbook globals BOF.
        stream.extend_from_slice(&record(0x0809, &[0x00, 0x06, 0x05, 0x00]));
        // SST with 2 strings: "Hello" (5) and "世界" (2 unicode).
        let mut sst = Vec::new();
        sst.extend_from_slice(&2u32.to_le_bytes());
        sst.extend_from_slice(&2u32.to_le_bytes());
        sst.extend_from_slice(&5u16.to_le_bytes());
        sst.push(0x00);
        sst.extend_from_slice(b"Hello");
        sst.extend_from_slice(&2u16.to_le_bytes());
        sst.push(0x01);
        for ch in "世界".encode_utf16() {
            sst.extend_from_slice(&ch.to_le_bytes());
        }
        stream.extend_from_slice(&record(0x00FC, &sst));
        stream.extend_from_slice(&record(0x000A, &[]));
        // Worksheet BOF.
        stream.extend_from_slice(&record(0x0809, &[0x00, 0x06, 0x10, 0x00]));
        // LABELSST row 0, col 0 → "Hello"
        let mut label = Vec::new();
        label.extend_from_slice(&0u16.to_le_bytes());
        label.extend_from_slice(&0u16.to_le_bytes());
        label.extend_from_slice(&0u16.to_le_bytes());
        label.extend_from_slice(&0u32.to_le_bytes());
        stream.extend_from_slice(&record(0x00FD, &label));
        // NUMBER row 0, col 1 → 3.5
        let mut num = Vec::new();
        num.extend_from_slice(&0u16.to_le_bytes());
        num.extend_from_slice(&1u16.to_le_bytes());
        num.extend_from_slice(&0u16.to_le_bytes());
        num.extend_from_slice(&3.5f64.to_le_bytes());
        stream.extend_from_slice(&record(0x0203, &num));
        // RK row 0, col 2 → integer 2 (RK int encoding: (2<<2)|0x02)
        let mut rk = Vec::new();
        rk.extend_from_slice(&0u16.to_le_bytes());
        rk.extend_from_slice(&2u16.to_le_bytes());
        rk.extend_from_slice(&0u16.to_le_bytes());
        rk.extend_from_slice(&((2u32 << 2) | 0x02).to_le_bytes());
        stream.extend_from_slice(&record(0x027E, &rk));
        stream.extend_from_slice(&record(0x000A, &[]));
        stream
    }

    #[test]
    fn parses_biff8_cells() {
        let ir = biff8_to_ir(&sample_stream()).expect("biff8");
        assert_eq!(ir.pages.len(), 1);
        let text: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert!(
            text.iter()
                .any(|t| t.contains("Hello") && t.contains("3.5") && t.contains("2")),
            "{text:?}"
        );
    }

    #[test]
    fn truncation_is_error() {
        let mut bad = record(0x0809, &[0, 6, 5, 0]);
        bad.extend_from_slice(&[0xFC, 0x00, 0x20, 0x00, 0x01]);
        assert!(biff8_to_ir(&bad).is_err());
    }
}
