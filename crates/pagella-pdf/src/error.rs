//! Errors returned by the PDF parser and interpreter.

use std::fmt;

/// Errors produced while parsing or interpreting a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// Input ended before a complete value could be read.
    UnexpectedEof,
    /// Malformed syntax.
    Syntax(String),
    /// Valid PDF feature that this build does not implement yet.
    Unsupported(String),
    /// The document is encrypted and no password handling is available yet.
    Encrypted,
    /// A referenced object does not exist.
    NotFound(String),
    /// A stream filter failed.
    Filter(String),
    /// I/O or allocation failure.
    Io(String),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of PDF input"),
            Self::Syntax(message) => write!(f, "PDF syntax error: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported PDF feature: {message}"),
            Self::Encrypted => f.write_str("encrypted PDFs are not supported yet"),
            Self::NotFound(message) => write!(f, "PDF object not found: {message}"),
            Self::Filter(message) => write!(f, "PDF stream filter error: {message}"),
            Self::Io(message) => write!(f, "PDF I/O error: {message}"),
        }
    }
}

impl std::error::Error for PdfError {}
