//! Source format identification and conversion-loss accounting for the
//! unified document IR (`doc-ir` v1).
//!
//! Every `pagella_ir::Document` carries a `SourceFormat` (where the content
//! came from) and a `ConversionLoss` list (what was lost or approximated
//! when converting into the IR). This makes round-trip fidelity auditable
//! and is the foundation of the `pagella interop --matrix` exchange matrix.

/// Origin format of an IR document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SourceFormat {
    /// Source unknown or not recorded.
    #[default]
    Unknown,
    /// Microsoft WordprocessingML (`.docx`).
    Docx,
    /// Microsoft SpreadsheetML (`.xlsx`).
    Xlsx,
    /// Legacy BIFF8 Excel (`.xls`).
    Xls,
    /// Legacy Word 97-2003 binary (`.doc`).
    Doc,
    /// Legacy PowerPoint 97-2003 binary (`.ppt`).
    Ppt,
    /// Microsoft PresentationML (`.pptx`).
    Pptx,
    /// Adobe PDF (`.pdf`).
    Pdf,
    /// Open Fixed-layout Document (`.ofd`).
    Ofd,
    /// Open Publication Distribution System (`.epub`).
    Epub,
    /// CAJ/KNEC knowledge container (`.caj`).
    Caj,
    /// KnowAll/Digital Knowledge Hub (`.kdh`).
    Kdh,
    /// Kingsoft Writer (`.wps`).
    Wps,
    /// Kingsoft Spreadsheets (`.et`).
    Et,
    /// Kingsoft Presentation (`.dps`).
    Dps,
    /// Unified Office Format (`.uof`).
    Uof,
    /// Founder Apabi CEB (`.ceb`).
    Ceb,
    /// Founder Apabi CEBX (`.cebx`).
    Cebx,
    /// Shusheng SEP (`.sep`).
    Sep,
    /// Plain Markdown (`.md`).
    Md,
    /// HTML/XHTML (`.html`/`.xhtml`).
    Html,
    /// Plain text (`.txt`).
    Txt,
    /// Pagella IR JSON (`.json`).
    Json,
}

impl SourceFormat {
    /// Human-readable label for CLI/help output.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Xls => "xls",
            Self::Doc => "doc",
            Self::Ppt => "ppt",
            Self::Pptx => "pptx",
            Self::Pdf => "pdf",
            Self::Ofd => "ofd",
            Self::Epub => "epub",
            Self::Caj => "caj",
            Self::Kdh => "kdh",
            Self::Wps => "wps",
            Self::Et => "et",
            Self::Dps => "dps",
            Self::Uof => "uof",
            Self::Ceb => "ceb",
            Self::Cebx => "cebx",
            Self::Sep => "sep",
            Self::Md => "md",
            Self::Html => "html",
            Self::Txt => "txt",
            Self::Json => "json",
        }
    }

    /// Best-effort format from a file extension (without the leading dot).
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "xls" => Self::Xls,
            "doc" => Self::Doc,
            "ppt" => Self::Ppt,
            "pptx" => Self::Pptx,
            "pdf" => Self::Pdf,
            "ofd" => Self::Ofd,
            "epub" => Self::Epub,
            "caj" => Self::Caj,
            "kdh" => Self::Kdh,
            "wps" => Self::Wps,
            "et" => Self::Et,
            "dps" => Self::Dps,
            "uof" => Self::Uof,
            "ceb" => Self::Ceb,
            "cebx" => Self::Cebx,
            "sep" => Self::Sep,
            "md" => Self::Md,
            "html" | "xhtml" => Self::Html,
            "txt" => Self::Txt,
            "json" => Self::Json,
            _ => Self::Unknown,
        }
    }
}

/// A single conversion loss incurred when mapping a source document into
/// the IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossRecord {
    /// What was lost/approximated (e.g. `"font_subset"`, `"appearance_stream"`, `"smart_art"`).
    pub kind: String,
    /// Optional dotted path into the source document (page/block/span).
    pub path: Option<String>,
    /// Human-readable description.
    pub message: String,
}

/// Aggregated conversion losses for one IR document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversionLoss {
    /// Records in detection order.
    pub records: Vec<LossRecord>,
}

impl ConversionLoss {
    /// Appends a loss record.
    pub fn record(
        &mut self,
        kind: impl Into<String>,
        path: Option<impl Into<String>>,
        message: impl Into<String>,
    ) {
        self.records.push(LossRecord {
            kind: kind.into(),
            path: path.map(|p| p.into()),
            message: message.into(),
        });
    }

    /// `true` when any loss was recorded.
    #[must_use]
    pub fn has_loss(&self) -> bool {
        !self.records.is_empty()
    }

    /// Number of recorded losses.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// `true` when no losses were recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_format_round_trip() {
        assert_eq!(SourceFormat::from_extension("PDF"), SourceFormat::Pdf);
        assert_eq!(SourceFormat::from_extension("DOCX"), SourceFormat::Docx);
        assert_eq!(
            SourceFormat::from_extension("unknown.xyz"),
            SourceFormat::Unknown
        );
        assert_eq!(SourceFormat::Pdf.label(), "pdf");
    }

    #[test]
    fn every_format_label_maps_back_from_extension() {
        let formats = [
            SourceFormat::Docx,
            SourceFormat::Xlsx,
            SourceFormat::Xls,
            SourceFormat::Doc,
            SourceFormat::Ppt,
            SourceFormat::Pptx,
            SourceFormat::Pdf,
            SourceFormat::Ofd,
            SourceFormat::Epub,
            SourceFormat::Caj,
            SourceFormat::Kdh,
            SourceFormat::Wps,
            SourceFormat::Et,
            SourceFormat::Dps,
            SourceFormat::Uof,
            SourceFormat::Ceb,
            SourceFormat::Cebx,
            SourceFormat::Sep,
            SourceFormat::Md,
            SourceFormat::Html,
            SourceFormat::Txt,
            SourceFormat::Json,
        ];
        for format in formats {
            assert_eq!(
                SourceFormat::from_extension(format.label()),
                format,
                "label {} did not round-trip",
                format.label()
            );
        }
        assert_eq!(SourceFormat::from_extension("XHTML"), SourceFormat::Html);
        assert_eq!(SourceFormat::default(), SourceFormat::Unknown);
    }

    #[test]
    fn conversion_loss_tracking() {
        let mut losses = ConversionLoss::default();
        assert!(!losses.has_loss());
        losses.record(
            "font_subset",
            Some("pages/0/blocks/1"),
            "embedded font subset dropped",
        );
        assert!(losses.has_loss());
        assert_eq!(losses.len(), 1);
        assert_eq!(losses.records[0].kind, "font_subset");
    }
}
