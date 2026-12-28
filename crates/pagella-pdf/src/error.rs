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
    /// The document is encrypted and requires a password.
    Encrypted,
    /// The supplied password did not authenticate the encrypted document.
    InvalidPassword,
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
            Self::Encrypted => f.write_str("encrypted PDF requires a password"),
            Self::InvalidPassword => f.write_str("incorrect PDF password"),
            Self::NotFound(message) => write!(f, "PDF object not found: {message}"),
            Self::Filter(message) => write!(f, "PDF stream filter error: {message}"),
            Self::Io(message) => write!(f, "PDF I/O error: {message}"),
        }
    }
}

impl std::error::Error for PdfError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_variant_has_a_message() {
        let cases = [
            (PdfError::UnexpectedEof, "unexpected end"),
            (PdfError::Syntax("bad".to_owned()), "PDF syntax error: bad"),
            (
                PdfError::Unsupported("x".to_owned()),
                "unsupported PDF feature: x",
            ),
            (PdfError::Encrypted, "encrypted PDF requires a password"),
            (PdfError::InvalidPassword, "incorrect PDF password"),
            (
                PdfError::NotFound("obj".to_owned()),
                "PDF object not found: obj",
            ),
            (
                PdfError::Filter("flate".to_owned()),
                "PDF stream filter error: flate",
            ),
            (PdfError::Io("disk".to_owned()), "PDF I/O error: disk"),
        ];
        for (error, expected) in cases {
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
