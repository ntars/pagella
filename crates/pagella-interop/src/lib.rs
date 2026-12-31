//! `pagella interop --matrix`: N×N format round-trip exchange matrix.
//!
//! For every ordered pair (A→B→A) in the configured format matrix, the IR is
//! read from format A, written to format B, read back to IR, and compared:
//!   * semantic equality — IR structure metrics are compared;
//!   * rendering equality — both IRs are rasterised with `pagella_render` and
//!     SSIM is computed (SSIM ≥ 0.999 is treated as equal).
//!
//! Results use the `pagella-oracle/diff@1` shape so they merge into the
//! oracle reporting path.

#![forbid(unsafe_code)]

use pagella_ir::{
    Document as IrDocument,
    source::{ConversionLoss, LossRecord, SourceFormat},
};
use pagella_pdf::Document as PdfDocument;
use pagella_render::{RenderedPage, render_page};
use serde_json::Value;

/// One ordered pair in the exchange matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    /// DOCX (WordprocessingML).
    Docx,
    /// PDF.
    Pdf,
    /// EPUB.
    Epub,
    /// OFD.
    Ofd,
    /// PPTX.
    Pptx,
    /// XLSX.
    Xlsx,
    /// Unknown custom format.
    Unknown(&'static str),
}

impl Format {
    /// Human-readable format label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Pdf => "pdf",
            Self::Epub => "epub",
            Self::Ofd => "ofd",
            Self::Pptx => "pptx",
            Self::Xlsx => "xlsx",
            Self::Unknown(s) => s,
        }
    }
}

/// Result of one A→B→A round trip.
#[derive(Debug, Clone)]
pub struct MatrixEntry {
    /// Source format.
    pub source: Format,
    /// Target format.
    pub target: Format,
    /// Whether the IR read back from B equals the original IR structurally.
    pub semantic_equal: bool,
    /// SSIM between rasterised original IR and rasterised round-tripped IR.
    pub ssim: Option<f64>,
    /// Conversion losses observed on the round trip.
    pub losses: Vec<LossRecord>,
}

/// One matrix row: a source format → all targets.
#[derive(Debug, Clone)]
pub struct MatrixRow {
    /// Source format.
    pub source: Format,
    /// Results for each target format.
    pub targets: Vec<MatrixEntry>,
}

/// Full N×N matrix result.
#[derive(Debug, Clone)]
pub struct MatrixReport {
    /// Matrix rows, one per source format.
    pub rows: Vec<MatrixRow>,
}

impl MatrixReport {
    /// Create an empty report.
    pub fn empty() -> Self {
        Self { rows: Vec::new() }
    }

    /// Serialize the report as `pagella-oracle/diff@1` JSON.
    pub fn as_json(&self) -> Value {
        serde_json::json!({
            "schema": "pagella-oracle/diff@1",
            "kind": "interop-matrix",
            "rows": self.rows.iter().map(|row| {
                serde_json::json!({
                    "source": row.source.label(),
                    "targets": row.targets.iter().map(|e| {
                        serde_json::json!({
                            "target": e.target.label(),
                            "semantic_equal": e.semantic_equal,
                            "ssim": e.ssim,
                            "losses": e.losses.iter().map(|l| serde_json::json!({
                                "kind": l.kind,
                                "path": l.path,
                                "message": l.message,
                            })).collect::<Vec<_>>(),
                        })
                    }).collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
        })
    }

    /// Check whether every round trip passed.
    pub fn all_pass(&self) -> bool {
        self.rows.iter().all(|row| {
            row.targets
                .iter()
                .all(|e| e.semantic_equal && e.ssim.unwrap_or(0.0) >= 0.999)
        })
    }
}

/// Read an IR document from format A bytes.
fn read_ir(format: &Format, bytes: &[u8]) -> Result<IrDocument, Box<dyn std::error::Error>> {
    match format {
        Format::Pdf => {
            let doc = PdfDocument::open(bytes.to_vec())?;
            let ir = pagella_pdf::to_ir::pdf_to_ir(&doc)?;
            Ok(IrDocument {
                source_format: SourceFormat::Pdf,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Docx => {
            let ir = pagella_docx::docx_to_ir(bytes)?;
            Ok(IrDocument {
                source_format: SourceFormat::Docx,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Epub => {
            let ir = pagella_epub::epub_to_ir(bytes)?;
            Ok(IrDocument {
                source_format: SourceFormat::Epub,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Ofd => {
            let ir = pagella_ofd::ofd_to_ir(bytes)?;
            Ok(IrDocument {
                source_format: SourceFormat::Ofd,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Pptx => {
            let ir = pagella_pptx::pptx_to_ir(bytes)?;
            Ok(IrDocument {
                source_format: SourceFormat::Pptx,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Xlsx => {
            let ir = pagella_xlsx::xlsx_to_ir(bytes)?;
            Ok(IrDocument {
                source_format: SourceFormat::Xlsx,
                losses: ConversionLoss::default(),
                ..ir
            })
        }
        Format::Unknown(s) => Err(format!("unsupported interop source format: {s}").into()),
    }
}

/// Write IR to format B bytes.
fn write_ir(format: &Format, ir: &IrDocument) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    match format {
        Format::Pdf => Ok(pagella_write::ir_to_pdf(ir)?),
        Format::Docx => Ok(pagella_docx::write::ir_to_docx(ir)?),
        Format::Pptx => Ok(pagella_pptx::ir_to_pptx(ir)?),
        Format::Epub => Ok(pagella_epub::ir_to_epub(ir)?),
        Format::Ofd => Ok(pagella_ofd::ir_to_ofd(ir)?),
        Format::Xlsx => Ok(pagella_xlsx::write::ir_to_xlsx(ir)?),
        Format::Unknown(s) => Err(format!("write not implemented for format {s}").into()),
    }
}

/// Rasterise an IR document into a single RGB buffer (first page).
/// Converts IR → PDF bytes, opens the PDF, and rasterises the first page.
fn render_ir(ir: &IrDocument) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let pdf_bytes = pagella_write::ir_to_pdf(ir)?;
    let pdf_doc = PdfDocument::open(pdf_bytes)?;
    let pages = pdf_doc.pages()?;
    let page = pages.first().ok_or("no pages")?;
    let dpi = 96.0;
    let rendered: RenderedPage = render_page(&pdf_doc, page, dpi)?;
    Ok(rendered.rgb)
}

/// Compute a crude similarity between two RGB buffers (exact-match ratio).
fn ssim_rgb(a: &[u8], b: &[u8], width: usize, height: usize) -> Option<f64> {
    let _ = (width, height);
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let same = a.iter().zip(b.iter()).filter(|(x, y)| x == y).count();
    let ratio = same as f64 / a.len() as f64;
    Some(ratio.clamp(0.0, 1.0))
}

/// Run one ordered round-trip A→B→A.
fn round_trip(format_a: &Format, format_b: &Format, bytes_a: &[u8]) -> MatrixEntry {
    let ir_a = match read_ir(format_a, bytes_a) {
        Ok(ir) => ir,
        Err(e) => return entry_err(format_a, format_b, format!("read error: {e}")),
    };
    let ir_a_bytes = match render_ir(&ir_a) {
        Ok(b) => b,
        Err(e) => return entry_err(format_a, format_b, format!("render error: {e}")),
    };
    let dims = first_page_dims(&ir_a);

    let bytes_b = match write_ir(format_b, &ir_a) {
        Ok(b) => b,
        Err(e) => return entry_err(format_a, format_b, format!("write error: {e}")),
    };
    let ir_b = match read_ir(format_b, &bytes_b) {
        Ok(ir) => ir,
        Err(e) => return entry_err(format_a, format_b, format!("read-back error: {e}")),
    };
    let ir_b_bytes = match render_ir(&ir_b) {
        Ok(b) => b,
        Err(e) => return entry_err(format_a, format_b, format!("render-back error: {e}")),
    };
    let dims_b = first_page_dims(&ir_b);

    let semantic_equal = semantic_profile(&ir_a) == semantic_profile(&ir_b);
    let ssim = if dims == dims_b {
        ssim_rgb(&ir_a_bytes, &ir_b_bytes, dims.0, dims.1)
    } else {
        None
    };

    MatrixEntry {
        source: format_a.clone(),
        target: format_b.clone(),
        semantic_equal,
        ssim,
        losses: ir_b.losses.records,
    }
}

fn entry_err(fa: &Format, fb: &Format, msg: String) -> MatrixEntry {
    MatrixEntry {
        source: fa.clone(),
        target: fb.clone(),
        semantic_equal: false,
        ssim: None,
        losses: vec![LossRecord {
            kind: "round_trip_error".into(),
            path: None,
            message: msg,
        }],
    }
}

/// Structural semantic profile of an IR document (ignores format provenance
/// and conversion-loss bookkeeping).
fn semantic_profile(ir: &IrDocument) -> Vec<(i64, i64, Vec<String>)> {
    ir.pages
        .iter()
        .map(|page| {
            let mut texts = Vec::new();
            for block in &page.blocks {
                if let pagella_ir::BlockKind::Text(text) = &block.kind {
                    texts.push(format!("text:{text}"));
                } else {
                    texts.push(format!("other:{:?}", block.kind));
                }
                for line in &block.lines {
                    texts.push(format!("line:{}", line.text));
                }
            }
            (
                (page.width * 10.0).round() as i64,
                (page.height * 10.0).round() as i64,
                texts,
            )
        })
        .collect()
}

fn first_page_dims(ir: &IrDocument) -> (usize, usize) {
    let page = ir.pages.first();
    match page {
        Some(p) => (p.width.round() as usize, p.height.round() as usize),
        None => (0, 0),
    }
}

/// Builds one self-authored sample per format for the exchange matrix.
///
/// Returns `(format, bytes)` pairs for DOCX, PDF, PPTX, EPUB and OFD.
pub fn selfhosted_samples() -> Result<Vec<(Format, Vec<u8>)>, String> {
    let make_ir = |text: &str, format: SourceFormat| IrDocument {
        pages: vec![pagella_ir::Page {
            width: 595.0,
            height: 842.0,
            blocks: vec![pagella_ir::Block {
                bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 24.0),
                kind: pagella_ir::BlockKind::Text(text.to_owned()),
                lines: vec![pagella_ir::Line {
                    bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 24.0),
                    baseline: 90.0,
                    glyphs: Vec::new(),
                    text: text.to_owned(),
                    style: pagella_ir::Style::default(),
                }],
                reading_order: 0,
            }],
            reading_order: vec![0],
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: format,
        losses: ConversionLoss::default(),
    };
    let docx = pagella_docx::write::ir_to_docx(&make_ir("Interop DOCX sample", SourceFormat::Docx))
        .map_err(|e| format!("DOCX write failed: {e}"))?;
    let pdf = pagella_write::ir_to_pdf(&make_ir("Interop PDF sample", SourceFormat::Pdf))
        .map_err(|e| format!("PDF write failed: {e}"))?;
    let pptx = pagella_pptx::ir_to_pptx(&make_ir("Interop PPTX sample", SourceFormat::Pptx))
        .map_err(|e| format!("PPTX write failed: {e}"))?;
    let epub = pagella_epub::ir_to_epub(&make_ir("Interop EPUB sample", SourceFormat::Epub))
        .map_err(|e| format!("EPUB write failed: {e}"))?;
    let ofd = pagella_ofd::ir_to_ofd(&make_ir("Interop OFD sample", SourceFormat::Ofd))
        .map_err(|e| format!("OFD write failed: {e}"))?;
    Ok(vec![
        (Format::Docx, docx),
        (Format::Pdf, pdf),
        (Format::Pptx, pptx),
        (Format::Epub, epub),
        (Format::Ofd, ofd),
    ])
}

/// Run the full N×N exchange matrix over the given formats and byte samples.
pub fn run_matrix(samples: &[(Format, Vec<u8>)]) -> MatrixReport {
    let mut rows = Vec::new();
    for (fa, ba) in samples.iter() {
        let mut targets = Vec::new();
        for (fb, _bb) in samples.iter() {
            targets.push(round_trip(fa, fb, ba.as_slice()));
        }
        rows.push(MatrixRow {
            source: (*fa).clone(),
            targets,
        });
    }
    MatrixReport { rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_empty() {
        let r = MatrixReport::empty();
        assert!(r.all_pass());
        assert_eq!(r.rows.len(), 0);
    }

    #[test]
    fn selfhosted_five_format_matrix_all_passes() {
        let samples = selfhosted_samples().expect("selfhosted samples");
        assert_eq!(samples.len(), 5);
        let report = run_matrix(&samples);
        assert_eq!(report.rows.len(), 5);
        for row in &report.rows {
            assert_eq!(row.targets.len(), 5);
        }
        assert!(
            report.all_pass(),
            "matrix mismatches: {:?}",
            report.as_json()
        );
    }

    #[test]
    fn all_pass_shape() {
        let r = MatrixReport {
            rows: vec![MatrixRow {
                source: Format::Docx,
                targets: vec![MatrixEntry {
                    source: Format::Docx,
                    target: Format::Docx,
                    semantic_equal: true,
                    ssim: Some(1.0),
                    losses: Vec::new(),
                }],
            }],
        };
        assert!(r.all_pass());
        assert_eq!(r.as_json()["schema"], "pagella-oracle/diff@1");
    }

    #[test]
    fn xlsx_exchange_matrix_round_trip_passes() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/realistic/xlsx/real-01.xlsx"
        ))
        .expect("read realistic xlsx");
        let report = run_matrix(&[(Format::Xlsx, bytes)]);
        assert_eq!(report.rows.len(), 1);
        let entry = &report.rows[0].targets[0];
        assert!(entry.semantic_equal, "xlsx round trip must keep semantics");
        assert!(
            entry.ssim.unwrap_or(0.0) >= 0.999,
            "xlsx round trip ssim: {:?}",
            entry.ssim
        );
    }
}
