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
