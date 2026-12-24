//! Unified document reader/writer contract for `doc-ir` v1.
//!
//! `DocReader` turns raw bytes of a source format into an IR document, and
//! `DocWriter` turns an IR document back into raw bytes. Implementing both
//! for a format makes that format a first-class citizen of `pagella convert`
//! and the `pagella interop --matrix` exchange matrix.

use crate::{Document, IrError};

/// Reads a source-format document into the IR.
pub trait DocReader {
    /// Format this reader handles (used for `--from` routing and metrics).
    fn format() -> crate::source::SourceFormat;

    /// Parses `bytes` into an IR [`Document`].
    fn read(bytes: &[u8]) -> Result<Document, IrError>;
}

/// Writes an IR document back into a source format.
pub trait DocWriter {
    /// Format this writer produces (used for `--to` routing and metrics).
    fn format() -> crate::source::SourceFormat;

    /// Serializes `document` into raw bytes of this format.
    fn write(document: &Document) -> Result<Vec<u8>, IrError>;
}

/// Convenience: round-trip a document through a reader/writer pair.
pub fn round_trip<R, W>(bytes: &[u8]) -> Result<Vec<u8>, IrError>
where
    R: DocReader,
    W: DocWriter,
{
    let document = R::read(bytes)?;
    W::write(&document)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct IdentityReader;
    struct IdentityWriter;

    impl DocReader for IdentityReader {
        fn format() -> crate::source::SourceFormat {
            crate::source::SourceFormat::Json
        }
        fn read(bytes: &[u8]) -> Result<Document, IrError> {
            let _ = bytes;
            Ok(Document::default())
        }
    }

    impl DocWriter for IdentityWriter {
        fn format() -> crate::source::SourceFormat {
            crate::source::SourceFormat::Json
        }
        fn write(_document: &Document) -> Result<Vec<u8>, IrError> {
            Ok(b"{}".to_vec())
        }
    }

    #[test]
    fn round_trip_identity() {
        let out = round_trip::<IdentityReader, IdentityWriter>(b"{}").expect("round trip");
        assert_eq!(out, b"{}");
    }
}
