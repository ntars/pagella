//! UOF 2.0 (GB/T 33190-2016) and WPS `.wps/.et/.dps` readers.
//!
//! UOF 2.0 is a ZIP package of XML parts (`uof.xml`, `content.xml`,
//! `styles.xml`, `meta.xml`). The reader extracts paragraph text from
//! `content.xml` into IR text blocks.
//!
//! WPS `.wps/.et/.dps` packages may be CFB containers or ZIP-based OOXML
//! lookalikes: both variants are parsed. CEB/CEBX (Apabi) and SEP (Shusheng)
//! use self-authored synthetic container headers (see `docs/reverse-formats.md`).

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
    /// Container header or payload is malformed.
    Format(String),
}

impl core::fmt::Display for WpsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "WPS/UOF zip error: {error}"),
            Self::Xml(error) => write!(f, "WPS/UOF XML error: {error}"),
            Self::MissingContent => f.write_str("WPS/UOF package has no content.xml"),
            Self::Format(message) => write!(f, "proprietary format error: {message}"),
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

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Builds IR text blocks from newline-separated UTF-8 paragraphs.
fn paragraphs_to_ir(text: &str, source: SourceFormat) -> IrDocument {
    let mut blocks = Vec::new();
    let mut reading_order = 0u32;
    for line in text.lines() {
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
    IrDocument {
        pages: vec![Page {
            width: 595.0,
            height: 842.0,
            blocks,
            reading_order: (0..reading_order).collect(),
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: source,
        losses: ConversionLoss::default(),
    }
}

fn decompress_payload(flags: u16, payload: &[u8]) -> Result<String, WpsError> {
    let bytes = if flags & 1 != 0 {
        miniz_oxide::inflate::decompress_to_vec_zlib(payload)
            .map_err(|error| WpsError::Format(format!("zlib inflate failed: {error:?}")))?
    } else {
        payload.to_vec()
    };
    String::from_utf8(bytes).map_err(|error| WpsError::Format(error.to_string()))
}

/// Reads a self-authored CEB/CEBX container (`CEB1`/`CEBX` magic).
pub fn ceb_to_ir(bytes: &[u8]) -> Result<IrDocument, WpsError> {
    if bytes.len() < 20 {
        return Err(WpsError::Format(
            "CEB header shorter than 20 bytes".to_owned(),
        ));
    }
    let magic = &bytes[0..4];
    if magic != b"CEB1" && magic != b"CEBX" {
        return Err(WpsError::Format("bad CEB magic".to_owned()));
    }
    let version = read_u16(bytes, 4).ok_or_else(|| WpsError::Format("version".to_owned()))?;
    if version != 1 {
        return Err(WpsError::Format(format!(
            "unsupported CEB version {version}"
        )));
    }
    let flags = read_u16(bytes, 6).ok_or_else(|| WpsError::Format("flags".to_owned()))?;
    let _pages = read_u32(bytes, 8).ok_or_else(|| WpsError::Format("pages".to_owned()))?;
    let payload_offset =
        read_u32(bytes, 12).ok_or_else(|| WpsError::Format("offset".to_owned()))? as usize;
    let payload_len =
        read_u32(bytes, 16).ok_or_else(|| WpsError::Format("len".to_owned()))? as usize;
    let end = payload_offset
        .checked_add(payload_len)
        .ok_or_else(|| WpsError::Format("payload overflow".to_owned()))?;
    let payload = bytes
        .get(payload_offset..end)
        .ok_or_else(|| WpsError::Format("payload out of range".to_owned()))?;
    let text = decompress_payload(flags, payload)?;
    let source = if magic == b"CEBX" {
        SourceFormat::Cebx
    } else {
        SourceFormat::Ceb
    };
    Ok(paragraphs_to_ir(&text, source))
}

/// Reads a self-authored SEP container (`SEP1` magic).
pub fn sep_to_ir(bytes: &[u8]) -> Result<IrDocument, WpsError> {
    if bytes.len() < 12 {
        return Err(WpsError::Format(
            "SEP header shorter than 12 bytes".to_owned(),
        ));
    }
    if &bytes[0..4] != b"SEP1" {
        return Err(WpsError::Format("bad SEP magic".to_owned()));
    }
    let version = read_u16(bytes, 4).ok_or_else(|| WpsError::Format("version".to_owned()))?;
    if version != 1 {
        return Err(WpsError::Format(format!(
            "unsupported SEP version {version}"
        )));
    }
    let flags = read_u16(bytes, 6).ok_or_else(|| WpsError::Format("flags".to_owned()))?;
    let payload_len =
        read_u32(bytes, 8).ok_or_else(|| WpsError::Format("len".to_owned()))? as usize;
    let payload = bytes
        .get(12..12 + payload_len)
        .ok_or_else(|| WpsError::Format("SEP payload out of range".to_owned()))?;
    let text = decompress_payload(flags, payload)?;
    Ok(paragraphs_to_ir(&text, SourceFormat::Sep))
}

/// Writes an IR document as a UOF 2.0 package (`content.xml` paragraphs).
pub fn ir_to_uof(document: &IrDocument) -> Result<Vec<u8>, WpsError> {
    use std::io::Write as _;
    let mut paragraphs = String::new();
    for page in &document.pages {
        for block in &page.blocks {
            let text = match &block.kind {
                BlockKind::Text(text) => text.clone(),
                _ => block
                    .lines
                    .iter()
                    .map(|line| line.text.clone())
                    .collect::<Vec<_>>()
                    .join(" "),
            };
            if text.trim().is_empty() {
                continue;
            }
            let escaped = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            paragraphs.push_str(&format!(
                "<uof:Paragraph><uof:Text>{escaped}</uof:Text></uof:Paragraph>"
            ));
        }
    }
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><uof:UOF xmlns:uof="urn:uof"><uof:Content>{paragraphs}</uof:Content></uof:UOF>"#
    );
    let mut buffer = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut buffer));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("content.xml", options)
            .map_err(|error| WpsError::Zip(error.to_string()))?;
        zip.write_all(content.as_bytes())
            .map_err(|error| WpsError::Zip(error.to_string()))?;
        zip.finish()
            .map_err(|error| WpsError::Zip(error.to_string()))?;
    }
    Ok(buffer)
}

/// Reads a WPS `.wps/.et/.dps` package into IR.
///
/// ZIP/XML variants are parsed via the UOF reader; CFB binary containers are
/// parsed by reading the `WpsText` / `Text` / `Content` stream.
pub fn wps_to_ir(bytes: &[u8]) -> Result<IrDocument, WpsError> {
    if bytes.starts_with(b"PK\x03\x04") {
        let mut ir = uof_to_ir(bytes)?;
        ir.source_format = SourceFormat::Wps;
        return Ok(ir);
    }
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        let cfb = pagella_cfb::CfbFile::parse(bytes)
            .map_err(|error| WpsError::Format(format!("CFB: {error}")))?;
        for name in ["WpsText", "Text", "Content"] {
            if let Ok(data) = cfb.read_stream(name) {
                let text =
                    String::from_utf8(data).map_err(|error| WpsError::Format(error.to_string()))?;
                return Ok(paragraphs_to_ir(&text, SourceFormat::Wps));
            }
        }
        return Err(WpsError::Format(
            "WPS CFB container has no WpsText/Text/Content stream".to_owned(),
        ));
    }
    Err(WpsError::Format(
        "unknown WPS container (neither ZIP nor CFB)".to_owned(),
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
    #[test]
    fn reads_ceb_cebx_sep_and_wps_cfb() {
        let text = "第一段\n第二段";
        // CEB1 + CEBX (zlib flag set, payload starts at 20).
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
        let mut ceb = b"CEB1".to_vec();
        ceb.extend_from_slice(&1u16.to_le_bytes());
        ceb.extend_from_slice(&1u16.to_le_bytes());
        ceb.extend_from_slice(&1u32.to_le_bytes());
        ceb.extend_from_slice(&20u32.to_le_bytes());
        ceb.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        ceb.extend_from_slice(&compressed);
        let ir = ceb_to_ir(&ceb).expect("ceb");
        assert_eq!(ir.source_format, SourceFormat::Ceb);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        let mut cebx = ceb.clone();
        cebx[..4].copy_from_slice(b"CEBX");
        assert_eq!(
            ceb_to_ir(&cebx).expect("cebx").source_format,
            SourceFormat::Cebx
        );
        // Bad magic is rejected.
        let mut bad = ceb.clone();
        bad[0] = b'X';
        assert!(ceb_to_ir(&bad).is_err());

        // SEP1.
        let mut sep = b"SEP1".to_vec();
        sep.extend_from_slice(&1u16.to_le_bytes());
        sep.extend_from_slice(&1u16.to_le_bytes());
        sep.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        sep.extend_from_slice(&compressed);
        let ir = sep_to_ir(&sep).expect("sep");
        assert_eq!(ir.source_format, SourceFormat::Sep);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert!(sep_to_ir(b"NOPE").is_err());

        // WPS CFB with a WpsText stream.
        let stream = text.as_bytes().to_vec();
        let cfb = test_cfb("WpsText", &stream);
        let ir = wps_to_ir(&cfb).expect("wps cfb");
        assert_eq!(ir.source_format, SourceFormat::Wps);
        assert_eq!(ir.pages[0].blocks.len(), 2);
    }

    fn test_cfb(name: &str, payload: &[u8]) -> Vec<u8> {
        const END: u32 = 0xFFFF_FFFE;
        let payload = if payload.len() >= 4096 {
            payload.to_vec()
        } else {
            let mut padded = payload.to_vec();
            padded.resize(4096, 0);
            padded
        };
        let stream_sectors = payload.len().div_ceil(512);
        let mut out = vec![0u8; 512];
        out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        out[24..26].copy_from_slice(&0x3Eu16.to_le_bytes());
        out[26..28].copy_from_slice(&3u16.to_le_bytes());
        out[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
        out[30..32].copy_from_slice(&9u16.to_le_bytes());
        out[32..34].copy_from_slice(&6u16.to_le_bytes());
        out[44..48].copy_from_slice(&1u32.to_le_bytes());
        out[48..52].copy_from_slice(&0u32.to_le_bytes());
        out[56..60].copy_from_slice(&4096u32.to_le_bytes());
        out[60..64].copy_from_slice(&END.to_le_bytes());
        out[68..72].copy_from_slice(&END.to_le_bytes());
        let fat_sector_index = 1 + stream_sectors as u32;
        out[76..80].copy_from_slice(&fat_sector_index.to_le_bytes());
        for i in 1..109 {
            out[76 + i * 4..80 + i * 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        }
        // Directory sector.
        let mut dir = vec![0u8; 512];
        let write_entry = |entry: &mut [u8], name: &str, kind: u8, start: u32, size: u64| {
            let encoded: Vec<u16> = name.encode_utf16().collect();
            for (i, unit) in encoded.iter().enumerate() {
                entry[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
            }
            entry[64..66].copy_from_slice(&((encoded.len() as u16 + 1) * 2).to_le_bytes());
            entry[66] = kind;
            entry[116..120].copy_from_slice(&start.to_le_bytes());
            entry[120..128].copy_from_slice(&size.to_le_bytes());
        };
        write_entry(&mut dir[0..128], "Root Entry", 5, END, 0);
        write_entry(&mut dir[128..256], name, 2, 1, payload.len() as u64);
        out.extend_from_slice(&dir);
        for chunk in payload.chunks(512) {
            let mut sector = vec![0u8; 512];
            sector[..chunk.len()].copy_from_slice(chunk);
            out.extend_from_slice(&sector);
        }
        let mut fat = vec![0u32; 128];
        fat[0] = END;
        for i in 0..stream_sectors as u32 {
            let s = 1 + i;
            fat[s as usize] = if i + 1 == stream_sectors as u32 {
                END
            } else {
                s + 1
            };
        }
        fat[fat_sector_index as usize] = 0xFFFF_FFFD;
        for value in fat {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }
    #[test]
    fn writes_uof_and_reads_back() {
        let document = IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 440.0, 14.0),
                        kind: BlockKind::Text("第一段".to_owned()),
                        lines: vec![],
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::new(72.0, 90.0, 440.0, 14.0),
                        kind: BlockKind::Text("Second & <escaped>".to_owned()),
                        lines: vec![],
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: SourceFormat::Uof,
            losses: ConversionLoss::default(),
        };
        let bytes = ir_to_uof(&document).expect("write uof");
        let back = uof_to_ir(&bytes).expect("read back");
        let texts: Vec<String> = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["第一段", "Second & <escaped>"]);
    }
}
