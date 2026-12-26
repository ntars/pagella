//! Pagella PDF crate — M1 parser and document model.
//!
//! M0 shipped a skeleton lexer; M1 adds the object model, cross-reference
//! loading (classic tables, xref streams, object streams, incremental
//! updates), stream filters, and the page tree. Rendering consumes this
//! crate through `pagella-render`.

#![forbid(unsafe_code)]

pub mod content;
mod crypto;
pub mod doc_reader;
pub mod document;
pub mod error;
pub mod filters;
pub mod fonts;
pub mod geom;
pub mod images;
pub mod lexer;
pub mod object;
pub mod parser;
pub mod text_extract;
pub mod to_ir;

pub use document::{Document, EncryptionInfo, Page};
pub use error::PdfError;
pub use fonts::Font;
pub use geom::{
    Color, Device, FillRule, Function, Image, LineCap, LineJoin, Matrix, Path, Pattern,
    PatternKind, Segment, Shading, ShadingKind, StrokeStyle, Subpath, TextRun,
};
pub use lexer::{Lexer, Token, tokenize};
pub use object::{Dict, ObjRef, Object, Stream};
pub use to_ir::pdf_to_ir;

/// Human-readable status of the PDF crate.
pub const PDF_STATUS: &str = "M1 in progress: parser, page tree, filters";
