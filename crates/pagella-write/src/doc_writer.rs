//! `DocWriter` implementation for PDF: write the IR back to PDF bytes.

use pagella_ir::{Document as IrDocument, source::SourceFormat, spec::DocWriter};

use crate::from_ir::ir_to_pdf;

/// PDF writer for the unified IR.
#[derive(Debug, Clone, Copy, Default)]
pub struct PdfWriter;

impl DocWriter for PdfWriter {
    fn format() -> SourceFormat {
        SourceFormat::Pdf
    }

    fn write(document: &IrDocument) -> Result<Vec<u8>, pagella_ir::IrError> {
        ir_to_pdf(document).map_err(|error| pagella_ir::IrError::Other(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_round_trip_through_doc_reader_and_writer() {
        use pagella_ir::spec::{DocReader, DocWriter};
        let source = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>\nendobj\nxref\n0 4\n".to_vec();
        let document = pagella_pdf::Document::open(source).expect("open pdf");
        let ir = pagella_pdf::Document::read(document.data()).expect("read ir");
        assert_eq!(ir.source_format, SourceFormat::Pdf);
        assert_eq!(ir.pages.len(), 1);
        let pdf = PdfWriter::write(&ir).expect("write pdf");
        assert!(pdf.starts_with(b"%PDF-"));
    }

    #[test]
    fn writes_minimal_pdf_from_ir() {
        let document = IrDocument {
            pages: vec![pagella_ir::Page {
                width: 595.0,
                height: 842.0,
                blocks: Vec::new(),
                reading_order: Vec::new(),
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        };
        let pdf = PdfWriter::write(&document).expect("write pdf");
        assert!(pdf.starts_with(b"%PDF-"));
    }
}
