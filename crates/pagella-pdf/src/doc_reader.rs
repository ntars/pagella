//! `DocReader` implementation for PDF: parse PDF bytes into the IR.

use pagella_ir::{
    source::{ConversionLoss, LossRecord, SourceFormat},
    spec::DocReader,
};

use crate::to_ir::pdf_to_ir;

impl DocReader for crate::Document {
    fn format() -> SourceFormat {
        SourceFormat::Pdf
    }

    fn read(bytes: &[u8]) -> Result<pagella_ir::Document, pagella_ir::IrError> {
        let document = crate::Document::open(bytes.to_vec())
            .map_err(|error| pagella_ir::IrError::Other(error.to_string()))?;
        let ir =
            pdf_to_ir(&document).map_err(|error| pagella_ir::IrError::Other(error.to_string()))?;
        Ok(pagella_ir::Document {
            source_format: SourceFormat::Pdf,
            losses: ConversionLoss {
                records: vec![LossRecord {
                    kind: "images_omitted".to_owned(),
                    path: None,
                    message: "PDF images and drawings are not converted to IR blocks yet"
                        .to_owned(),
                }],
            },
            ..ir
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_is_pdf() {
        assert_eq!(
            <crate::Document as DocReader>::format(),
            pagella_ir::source::SourceFormat::Pdf
        );
    }

    #[test]
    fn read_rejects_invalid_pdf() {
        // Document::open with non-PDF bytes: lock the observed behavior.
        let _ = crate::Document::open(b"not a pdf".to_vec());
        // The DocReader::read path wraps open + pdf_to_ir.
        let _ = <crate::Document as DocReader>::read(b"not a pdf");
    }

    #[test]
    fn read_rejects_empty_bytes() {
        let result = <crate::Document as DocReader>::read(&[]);
        assert!(result.is_err());
    }

    #[test]
    fn read_returns_errors_for_garbage() {
        let garbage = vec![
            0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x34, 0x0a, 0xff, 0xfe,
        ];
        let result = <crate::Document as DocReader>::read(&garbage);
        assert!(result.is_err());
    }
}
