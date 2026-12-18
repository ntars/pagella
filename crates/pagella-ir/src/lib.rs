//! Pagella document IR — **pre-freeze skeleton**.
//!
//! The IR is intentionally thin in M0. Its shape is frozen only at M3
//! (see `docs/ir.md` once it exists). Until then this crate exposes the
//! minimal geometry and document types that downstream crates compile
//! against, plus a bounded, panic-free binary decoder used by the fuzz
//! harness.

#![forbid(unsafe_code)]

/// Schema version of the IR wire skeleton. Bumped only by an explicit ADR
/// until the M3 freeze.
pub const IR_SCHEMA_VERSION: u32 = 0;

/// Human-readable status of the IR crate.
pub const IR_STATUS: &str = "pre-freeze (frozen at M3)";

/// Magic prefix for the M0 binary skeleton decoder.
pub const SKELETON_MAGIC: &[u8; 4] = b"PGIR";

/// Maximum number of pages accepted by the skeleton decoder.
pub const MAX_SKELETON_PAGES: usize = 1024;

/// A point in page space, origin at the top-left, y grows downward.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
}

/// An axis-aligned rectangle in page space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    /// Creates a rectangle from origin and size.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when the rectangle has no positive area.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// A document is an ordered list of pages.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// Pages in reading order.
    pub pages: Vec<Page>,
}

/// A single page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// Page width in points.
    pub width: f64,
    /// Page height in points.
    pub height: f64,
    /// Top-level blocks.
    pub blocks: Vec<Block>,
}

/// A top-level content block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    /// Bounding box in page space.
    pub bbox: Rect,
    /// Block payload.
    pub kind: BlockKind,
}

/// The kind of a block. Deliberately minimal until M3.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BlockKind {
    /// Not yet classified.
    #[default]
    Unknown,
    /// Plain text content.
    Text(String),
}

/// Errors returned by the IR skeleton decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrError {
    /// Input ended before a complete value could be read.
    UnexpectedEof,
    /// The magic prefix did not match [`SKELETON_MAGIC`].
    BadMagic,
    /// The page count exceeds [`MAX_SKELETON_PAGES`].
    TooManyPages,
    /// A coordinate was not finite.
    NonFinite,
}

impl core::fmt::Display for IrError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of IR skeleton input"),
            Self::BadMagic => f.write_str("bad IR skeleton magic"),
            Self::TooManyPages => f.write_str("too many pages in IR skeleton"),
            Self::NonFinite => f.write_str("non-finite coordinate in IR skeleton"),
        }
    }
}

impl std::error::Error for IrError {}

fn read_u16(input: &[u8], pos: &mut usize) -> Result<u16, IrError> {
    let end = pos.checked_add(2).ok_or(IrError::UnexpectedEof)?;
    let bytes: [u8; 2] = input
        .get(*pos..end)
        .ok_or(IrError::UnexpectedEof)?
        .try_into()
        .map_err(|_| IrError::UnexpectedEof)?;
    *pos = end;
    Ok(u16::from_le_bytes(bytes))
}

fn read_f32(input: &[u8], pos: &mut usize) -> Result<f32, IrError> {
    let end = pos.checked_add(4).ok_or(IrError::UnexpectedEof)?;
    let bytes: [u8; 4] = input
        .get(*pos..end)
        .ok_or(IrError::UnexpectedEof)?
        .try_into()
        .map_err(|_| IrError::UnexpectedEof)?;
    *pos = end;
    let value = f32::from_le_bytes(bytes);
    if !value.is_finite() {
        return Err(IrError::NonFinite);
    }
    Ok(value)
}

/// Decodes the M0 IR binary skeleton.
///
/// Layout: `PGIR` magic, `u16` page count, then for each page two `f32`
/// values (width, height). Trailing bytes are ignored. This function is
/// total: any byte slice either decodes or returns an [`IrError`].
pub fn decode_skeleton(input: &[u8]) -> Result<Document, IrError> {
    if input.get(..4) != Some(SKELETON_MAGIC.as_slice()) {
        return Err(IrError::BadMagic);
    }
    let mut pos = 4usize;
    let count = usize::from(read_u16(input, &mut pos)?);
    if count > MAX_SKELETON_PAGES {
        return Err(IrError::TooManyPages);
    }
    let mut pages = Vec::with_capacity(count);
    for _ in 0..count {
        let width = f64::from(read_f32(input, &mut pos)?);
        let height = f64::from(read_f32(input, &mut pos)?);
        pages.push(Page {
            width,
            height,
            blocks: Vec::new(),
        });
    }
    Ok(Document { pages })
}

/// Encodes the M0 IR binary skeleton (inverse of [`decode_skeleton`]).
#[must_use]
pub fn encode_skeleton(doc: &Document) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + doc.pages.len() * 8);
    out.extend_from_slice(SKELETON_MAGIC);
    let count = u16::try_from(doc.pages.len().min(MAX_SKELETON_PAGES)).unwrap_or(0);
    out.extend_from_slice(&count.to_le_bytes());
    for page in doc.pages.iter().take(usize::from(count)) {
        out.extend_from_slice(&(page.width as f32).to_le_bytes());
        out.extend_from_slice(&(page.height as f32).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_roundtrip() {
        let doc = Document {
            pages: vec![
                Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: Vec::new(),
                },
                Page {
                    width: 612.0,
                    height: 792.0,
                    blocks: Vec::new(),
                },
            ],
        };
        let bytes = encode_skeleton(&doc);
        let decoded = decode_skeleton(&bytes).expect("valid skeleton");
        assert_eq!(decoded.pages.len(), 2);
        assert!((decoded.pages[0].width - 595.0).abs() < 1e-3);
        assert!((decoded.pages[1].height - 792.0).abs() < 1e-3);
    }

    #[test]
    fn skeleton_rejects_bad_input() {
        assert_eq!(decode_skeleton(b""), Err(IrError::BadMagic));
        assert_eq!(decode_skeleton(b"PGIR"), Err(IrError::UnexpectedEof));
        assert_eq!(
            decode_skeleton(b"PGIR\x01\x00\x00"),
            Err(IrError::UnexpectedEof)
        );
    }
}
