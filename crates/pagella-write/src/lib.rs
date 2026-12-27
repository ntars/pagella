//! Pagella write crate — PDF object serialization and incremental saving.
//!
//! The writer preserves the original byte prefix for incremental updates and
//! can also rebuild a clean classic cross-reference table.

#![forbid(unsafe_code)]

pub mod annotations;
pub mod attachments;
pub mod cff;
mod content_edit;
pub mod doc_writer;
pub mod dss;
mod embed_font;
pub mod forms;
pub mod from_ir;
mod ltv;
pub mod sign;
pub mod sign_gm;
pub mod tagging;
pub mod validate;
pub mod xmp;

pub use annotations::{AddAnnotation, AnnotationEdit, AnnotationKind, edit_annotations};
pub use attachments::{AttachmentInfo, add_attachment, list_attachments, remove_attachment};
pub use content_edit::{
    GrayImagePlacement, ImagePlacement, JpegImagePlacement, ReplacementFit, RgbaImagePlacement,
    TextBlock, TextBlockCover, TextRemoval, TextReplacement, add_text_block, add_text_block_utf8,
    cover_text_block, estimate_text_replacement_fit, insert_image, insert_image_gray,
    insert_image_jpeg, insert_image_rgba, reflow_text_replacement, remove_text_bytes,
    replace_text_bytes,
};
pub use dss::{ValidationData, add_dss};
pub use forms::{
    FormField, RichTextRun, fill_form, fill_form_multi, parse_rich_text_runs, read_form_fields,
};
pub use from_ir::{
    ir_to_pdf, ir_to_pdf_vertical, ir_to_pdf_with_cff_font, ir_to_pdf_with_font,
    ir_to_pdf_with_font_and_images, ir_to_pdf_with_images,
};
pub use sign::{
    embed_timestamp_token, sign_pdf, sign_pdf_ecdsa_with_digest, sign_pdf_pss_with_digest,
    sign_pdf_with_digest,
};
pub use sign_gm::sign_pdf_gm;
pub use tagging::{TagOptions, tag_document_pdfua};
pub use validate::{Severity, ValidationIssue, ValidationReport, validate_document};
pub use xmp::{XmpSummary, read_xmp, remove_xmp, summarize_xmp, update_xmp};

use std::collections::HashMap;
use std::fmt;

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object, Stream};

/// Human-readable status of the write crate.
pub const WRITE_STATUS: &str = "M2 in progress: object serialization and incremental save";

/// Errors produced by the write crate.
#[derive(Debug)]
pub enum WriteError {
    /// Underlying PDF parsing/access error.
    Pdf(pagella_pdf::PdfError),
    /// Feature not yet supported by the writer.
    Unsupported(String),
    /// Invalid writer plan or operation.
    Invalid(String),
}

impl From<pagella_pdf::PdfError> for WriteError {
    fn from(error: pagella_pdf::PdfError) -> Self {
        Self::Pdf(error)
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pdf(error) => write!(formatter, "pdf error: {error}"),
            Self::Unsupported(message) | Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for WriteError {}

/// One indirect object replacement or addition for incremental saving.
#[derive(Debug, Clone)]
pub struct ObjectUpdate {
    /// Object number.
    pub number: u32,
    /// Generation number.
    pub generation: u16,
    /// Replacement object value.
    pub object: Object,
}

/// Serializes one PDF object to its file representation.
#[must_use]
pub fn serialize_object(object: &Object) -> Vec<u8> {
    let mut out = Vec::new();
    write_object(&mut out, object);
    out
}

fn write_object(out: &mut Vec<u8>, object: &Object) {
    match object {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Bool(true) => out.extend_from_slice(b"true"),
        Object::Bool(false) => out.extend_from_slice(b"false"),
        Object::Integer(value) => out.extend_from_slice(value.to_string().as_bytes()),
        Object::Real(value) => {
            let mut text = format!("{value:.10}");
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
            if text.is_empty() || text == "-0" {
                text = "0".to_owned();
            }
            out.extend_from_slice(text.as_bytes());
        }
        Object::Name(name) => write_name(out, name),
        Object::String(bytes) => write_string(out, bytes),
        Object::HexString(bytes) => {
            out.push(b'<');
            for byte in bytes {
                out.extend_from_slice(format!("{byte:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Object::Reference((number, generation)) => {
            out.extend_from_slice(format!("{number} {generation} R").as_bytes());
        }
        Object::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                write_object(out, item);
            }
            out.push(b']');
        }
        Object::Dict(dict) => write_dict(out, dict),
        Object::Stream(stream) => {
            let mut dict = stream.dict.clone();
            dict.insert("Length", Object::Integer(stream.data.len() as i64));
            write_dict(out, &dict);
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(&stream.data);
            out.extend_from_slice(b"\nendstream");
        }
    }
}

fn write_dict(out: &mut Vec<u8>, dict: &Dict) {
    out.extend_from_slice(b"<<");
    for (key, value) in dict.entries() {
        out.push(b' ');
        write_name(out, key);
        out.push(b' ');
        write_object(out, value);
    }
    out.extend_from_slice(b" >>");
}

fn write_name(out: &mut Vec<u8>, name: &str) {
    out.push(b'/');
    for &byte in name.as_bytes() {
        let regular = byte > b' '
            && byte < 127
            && !matches!(
                byte,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' | b'#'
            );
        if regular {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
}

fn write_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'(');
    for &byte in bytes {
        match byte {
            b'(' => out.extend_from_slice(b"\\("),
            b')' => out.extend_from_slice(b"\\)"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            8 => out.extend_from_slice(b"\\b"),
            12 => out.extend_from_slice(b"\\f"),
            32..=126 => out.push(byte),
            _ => out.extend_from_slice(format!("\\{byte:03o}").as_bytes()),
        }
    }
    out.push(b')');
}

/// Returns the next unused object number.
#[must_use]
pub fn next_object_number(document: &Document) -> u32 {
    document
        .object_numbers()
        .into_iter()
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

fn trailer_size(document: &Document, updates: &[ObjectUpdate]) -> u32 {
    let old_size = document
        .trailer
        .get_int("Size")
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0);
    let old_max = document.object_numbers().into_iter().max().unwrap_or(0);
    let update_max = updates
        .iter()
        .map(|update| update.number)
        .max()
        .unwrap_or(0);
    old_size
        .max(old_max.saturating_add(1))
        .max(update_max.saturating_add(1))
}

/// Appends an incremental update preserving the original file bytes.
///
/// `trailer_overrides` is merged into the new trailer (for example `/Info`).
/// Existing `/Root`, `/Info`, and `/ID` entries are retained unless overridden.
pub fn incremental_save(
    document: &Document,
    updates: &[ObjectUpdate],
    trailer_overrides: &Dict,
) -> Result<Vec<u8>, WriteError> {
    if updates.iter().any(|update| update.number == 0) {
        return Err(WriteError::Invalid(
            "object number 0 is reserved for the free list".to_owned(),
        ));
    }

    let mut output = document.data().to_vec();
    if !output.ends_with(b"\n") {
        output.push(b'\n');
    }

    let mut ordered: Vec<&ObjectUpdate> = updates.iter().collect();
    ordered.sort_by_key(|update| update.number);
    let mut unique: Vec<&ObjectUpdate> = Vec::with_capacity(ordered.len());
    for update in ordered {
        if let Some(last) = unique.last_mut() {
            if last.number == update.number {
                *last = update;
                continue;
            }
        }
        unique.push(update);
    }

    let mut entries: Vec<(u32, u16, usize)> = Vec::with_capacity(unique.len());
    for update in unique {
        let offset = output.len();
        output
            .extend_from_slice(format!("{} {} obj\n", update.number, update.generation).as_bytes());
        let mut object = update.object.clone();
        if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
            document.reencrypt_object(update.number, update.generation, &mut object);
        }
        write_object(&mut output, &object);
        output.extend_from_slice(b"\nendobj\n");
        entries.push((update.number, update.generation, offset));
    }

    let xref_offset = output.len();
    output.extend_from_slice(b"xref\n");
    for (number, generation, offset) in entries {
        output
            .extend_from_slice(format!("{number} 1\n{offset:010} {generation:05} n \n").as_bytes());
    }

    let mut trailer = document.trailer.clone();
    for key in ["Size", "Prev", "XRefStm"] {
        trailer.remove(key);
    }
    if !document.is_encrypted() {
        trailer.remove("Encrypt");
    }
    for (key, value) in trailer_overrides.entries() {
        trailer.insert(key.clone(), value.clone());
    }
    trailer.insert(
        "Size",
        Object::Integer(i64::from(trailer_size(document, updates))),
    );
    trailer.insert("Prev", Object::Integer(document.startxref as i64));
    if trailer.get("Root").is_none() {
        return Err(WriteError::Invalid(
            "document trailer has no /Root catalog".to_owned(),
        ));
    }

    output.extend_from_slice(b"trailer\n");
    write_dict(&mut output, &trailer);
    output.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
    Ok(output)
}

/// Rebuilds a complete PDF with a classic cross-reference table.
///
/// Encrypted documents are rejected because the writer cannot yet re-encrypt
/// rewritten objects.
pub fn rebuild_save(document: &Document) -> Result<Vec<u8>, WriteError> {
    if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
        return Err(WriteError::Unsupported(
            "rebuild save of encrypted documents is not supported yet".to_owned(),
        ));
    }

    let version = if document.version.is_empty() {
        "1.7"
    } else {
        document.version.as_str()
    };
    let mut output = Vec::new();
    output.extend_from_slice(format!("%PDF-{version}\n").as_bytes());
    output.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");

    let mut max_number = document.object_numbers().into_iter().max().unwrap_or(0);
    let mut entries: Vec<Option<(usize, u16)>> = vec![None; max_number as usize + 1];
    for number in document.object_numbers() {
        let Ok(object) = document.get_object(number) else {
            continue;
        };
        let skip = object
            .as_dict_like()
            .is_some_and(|dict| matches!(dict.get_name("Type"), Some("XRef" | "ObjStm")));
        if skip || number == 0 {
            continue;
        }
        let generation = document.object_generation(number).unwrap_or(0);
        let offset = output.len();
        output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
        write_object(&mut output, &object);
        output.extend_from_slice(b"\nendobj\n");
        let index = number as usize;
        if index >= entries.len() {
            entries.resize(index + 1, None);
            max_number = number;
        }
        entries[index] = Some((offset, generation));
    }

    let xref_offset = output.len();
    output.extend_from_slice(format!("xref\n0 {}\n", max_number + 1).as_bytes());
    output.extend_from_slice(b"0000000000 65535 f \n");
    for number in 1..=max_number {
        match entries.get(number as usize).copied().flatten() {
            Some((offset, generation)) => {
                output.extend_from_slice(format!("{offset:010} {generation:05} n \n").as_bytes());
            }
            None => output.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }

    let mut trailer = document.trailer.clone();
    for key in ["Size", "Prev", "XRefStm", "Encrypt"] {
        trailer.remove(key);
    }
    trailer.insert("Size", Object::Integer(i64::from(max_number + 1)));
    if trailer.get("Root").is_none() {
        return Err(WriteError::Invalid(
            "document trailer has no /Root catalog".to_owned(),
        ));
    }
    output.extend_from_slice(b"trailer\n");
    write_dict(&mut output, &trailer);
    output.extend_from_slice(format!("\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
    Ok(output)
}

/// Rebuilds a PDF using an object stream and a cross-reference stream.
///
/// Non-stream objects are packed into one `/ObjStm`; all cross-reference
/// entries are stored in a `/Type /XRef` stream using `/W [1 4 2]`.
pub fn rebuild_save_with_object_streams(document: &Document) -> Result<Vec<u8>, WriteError> {
    if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
        return Err(WriteError::Unsupported(
            "rebuild save of encrypted documents is not supported yet".to_owned(),
        ));
    }

    let mut output = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut max_number = document.object_numbers().into_iter().max().unwrap_or(0);
    let object_stream_number = max_number.saturating_add(1);
    let xref_stream_number = max_number.saturating_add(2);
    let size = xref_stream_number.saturating_add(1);
    let mut entries: Vec<Option<XrefWriteEntry>> = vec![None; size as usize];

    let mut packed: Vec<(u32, Object)> = Vec::new();
    let mut ordinary: Vec<(u32, u16, Object)> = Vec::new();
    for number in document.object_numbers() {
        if number == 0 {
            continue;
        }
        let Ok(object) = document.get_object(number) else {
            continue;
        };
        let skip = object
            .as_dict_like()
            .is_some_and(|dict| matches!(dict.get_name("Type"), Some("XRef" | "ObjStm")));
        if skip {
            continue;
        }
        let generation = document.object_generation(number).unwrap_or(0);
        if !matches!(object, Object::Stream(_)) && generation == 0 {
            packed.push((number, object));
        } else {
            ordinary.push((number, generation, object));
        }
        max_number = max_number.max(number);
    }

    ordinary.sort_by_key(|(number, _, _)| *number);
    for (number, generation, object) in ordinary {
        let offset = output.len();
        output.extend_from_slice(format!("{number} {generation} obj\n").as_bytes());
        write_object(&mut output, &object);
        output.extend_from_slice(b"\nendobj\n");
        entries[number as usize] = Some(XrefWriteEntry::InUse { offset, generation });
    }

    if !packed.is_empty() {
        packed.sort_by_key(|(number, _)| *number);
        let mut header = String::new();
        let mut body = Vec::new();
        for (index, (number, object)) in packed.iter().enumerate() {
            let _ = index;
            header.push_str(&format!("{number} {} ", body.len()));
            write_object(&mut body, object);
            body.push(b'\n');
        }
        let first = header.len();
        let mut data = header.into_bytes();
        data.extend_from_slice(&body);
        let mut dict = Dict::new();
        dict.insert("Type", Object::Name("ObjStm".to_owned()));
        dict.insert("N", Object::Integer(packed.len() as i64));
        dict.insert("First", Object::Integer(first as i64));
        let offset = output.len();
        output.extend_from_slice(format!("{object_stream_number} 0 obj\n").as_bytes());
        write_object(&mut output, &stream_object(dict, data));
        output.extend_from_slice(b"\nendobj\n");
        entries[object_stream_number as usize] = Some(XrefWriteEntry::InUse {
            offset,
            generation: 0,
        });
        for (index, (number, _)) in packed.iter().enumerate() {
            entries[*number as usize] = Some(XrefWriteEntry::Compressed {
                object_stream: object_stream_number,
                index: index as u16,
            });
        }
    }

    let xref_offset = output.len();
    entries[xref_stream_number as usize] = Some(XrefWriteEntry::InUse {
        offset: xref_offset,
        generation: 0,
    });

    let mut xref_data = Vec::with_capacity(size as usize * 7);
    for number in 0..size {
        match entries.get(number as usize).copied().flatten() {
            None if number == 0 => {
                xref_data.push(0);
                xref_data.extend_from_slice(&0u32.to_be_bytes());
                xref_data.extend_from_slice(&65535u16.to_be_bytes());
            }
            None => {
                xref_data.push(0);
                xref_data.extend_from_slice(&0u32.to_be_bytes());
                xref_data.extend_from_slice(&65535u16.to_be_bytes());
            }
            Some(XrefWriteEntry::InUse { offset, generation }) => {
                xref_data.push(1);
                xref_data.extend_from_slice(&(offset as u32).to_be_bytes());
                xref_data.extend_from_slice(&generation.to_be_bytes());
            }
            Some(XrefWriteEntry::Compressed {
                object_stream,
                index,
            }) => {
                xref_data.push(2);
                xref_data.extend_from_slice(&object_stream.to_be_bytes());
                xref_data.extend_from_slice(&index.to_be_bytes());
            }
        }
    }

    let mut xref_dict = document.trailer.clone();
    for key in [
        "Size",
        "Prev",
        "XRefStm",
        "Encrypt",
        "Length",
        "Filter",
        "DecodeParms",
    ] {
        xref_dict.remove(key);
    }
    xref_dict.insert("Type", Object::Name("XRef".to_owned()));
    xref_dict.insert("Size", Object::Integer(i64::from(size)));
    xref_dict.insert(
        "W",
        Object::Array(vec![
            Object::Integer(1),
            Object::Integer(4),
            Object::Integer(2),
        ]),
    );
    xref_dict.insert(
        "Index",
        Object::Array(vec![Object::Integer(0), Object::Integer(i64::from(size))]),
    );
    if xref_dict.get("Root").is_none() {
        return Err(WriteError::Invalid(
            "document trailer has no /Root catalog".to_owned(),
        ));
    }
    output.extend_from_slice(format!("{xref_stream_number} 0 obj\n").as_bytes());
    write_object(&mut output, &stream_object(xref_dict, xref_data));
    output.extend_from_slice(b"\nendobj\n");
    output.extend_from_slice(format!("startxref\n{xref_offset}\n%%EOF\n").as_bytes());
    Ok(output)
}

#[derive(Debug, Clone, Copy)]
enum XrefWriteEntry {
    InUse { offset: usize, generation: u16 },
    Compressed { object_stream: u32, index: u16 },
}

/// Builds object updates applying absolute page rotations.
///
/// `rotations` is indexed by zero-based page order. `None` leaves a page
/// unchanged; numeric values must be multiples of 90 degrees.
pub fn rotate_pages(
    document: &Document,
    rotations: &[Option<i32>],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let pages = document.pages_with_refs()?;
    if rotations.len() != pages.len() {
        return Err(WriteError::Invalid(format!(
            "rotate expects {} per-page entries, got {}",
            pages.len(),
            rotations.len()
        )));
    }
    let mut updates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, ((reference, _page), rotation)) in
        pages.into_iter().zip(rotations.iter()).enumerate()
    {
        let Some(rotation) = rotation else {
            continue;
        };
        if rotation % 90 != 0 {
            return Err(WriteError::Invalid(format!(
                "page {} rotation {rotation} is not a multiple of 90",
                index + 1
            )));
        }
        let normalized = ((rotation % 360) + 360) % 360;
        let (number, generation) = reference.ok_or_else(|| {
            WriteError::Invalid(format!(
                "page {} has no indirect object reference",
                index + 1
            ))
        })?;
        if !seen.insert(number) {
            continue;
        }
        let object = document.get_object(number)?;
        let mut dict = object
            .as_dict_like()
            .ok_or_else(|| WriteError::Invalid(format!("page {number} is not a dictionary")))?
            .clone();
        dict.insert("Rotate", Object::Integer(i64::from(normalized)));
        updates.push(ObjectUpdate {
            number,
            generation,
            object: Object::Dict(dict),
        });
    }
    Ok((updates, Dict::new()))
}

/// Rewrites the page tree to contain `selection` (zero-based indices) in order.
///
/// This supports page reordering and deletion. Selected pages are flattened to
/// the root page-tree node with inherited attributes materialized.
pub fn select_pages(
    document: &Document,
    selection: &[usize],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let pages = document.pages_with_refs()?;
    if selection.is_empty() {
        return Err(WriteError::Invalid(
            "page selection must not be empty".to_owned(),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for &index in selection {
        if index >= pages.len() {
            return Err(WriteError::Invalid(format!(
                "page index {} is out of range (1..={})",
                index + 1,
                pages.len()
            )));
        }
        if !seen.insert(index) {
            return Err(WriteError::Invalid(format!(
                "page index {} is selected more than once",
                index + 1
            )));
        }
    }

    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let catalog = document.get_object(root_ref.0)?;
    let pages_reference = catalog
        .as_dict_like()
        .and_then(|dict| dict.get("Pages"))
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Pages must be indirect".to_owned()))?;
    let pages_object = document.get_object(pages_reference.0)?;
    let mut pages_dict = pages_object
        .as_dict_like()
        .ok_or_else(|| WriteError::Invalid("page tree root is not a dictionary".to_owned()))?
        .clone();

    let mut kids = Vec::with_capacity(selection.len());
    let mut updates = Vec::new();
    for &index in selection {
        let (reference, page) = &pages[index];
        let (number, generation) = reference.ok_or_else(|| {
            WriteError::Invalid(format!("page {} has no indirect reference", index + 1))
        })?;
        kids.push(Object::Reference((number, generation)));
        let object = document.get_object(number)?;
        let mut dict = object
            .as_dict_like()
            .ok_or_else(|| WriteError::Invalid(format!("page {} is not a dictionary", index + 1)))?
            .clone();
        dict.insert("Parent", Object::Reference(pages_reference));
        dict.insert(
            "MediaBox",
            Object::Array(
                page.media_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert(
            "CropBox",
            Object::Array(
                page.crop_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert("Rotate", Object::Integer(i64::from(page.rotate)));
        dict.insert("Resources", Object::Dict(page.resources.clone()));
        updates.push(ObjectUpdate {
            number,
            generation,
            object: Object::Dict(dict),
        });
    }
    pages_dict.insert("Kids", Object::Array(kids));
    pages_dict.insert("Count", Object::Integer(selection.len() as i64));
    pages_dict.insert("Type", Object::Name("Pages".to_owned()));
    updates.push(ObjectUpdate {
        number: pages_reference.0,
        generation: pages_reference.1,
        object: Object::Dict(pages_dict),
    });
    Ok((updates, Dict::new()))
}

/// Inserts all pages of `source` after `after` pages of `document`.
///
/// `after` is a zero-based insertion point (`0` inserts at the beginning,
/// the base page count appends at the end). The root page tree is flattened so
/// inserted pages and existing pages remain directly reachable from `/Pages`.
pub fn insert_pages_after(
    document: &Document,
    source: &Document,
    after: usize,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if source.is_encrypted() || source.trailer.get("Encrypt").is_some() {
        return Err(WriteError::Unsupported(
            "inserting pages from encrypted documents is not supported yet".to_owned(),
        ));
    }
    let base_pages = document.pages_with_refs()?;
    if after > base_pages.len() {
        return Err(WriteError::Invalid(format!(
            "insertion point {after} is out of range (0..={})",
            base_pages.len()
        )));
    }
    let source_pages = source.pages_with_refs()?;
    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let catalog = document.get_object(root_ref.0)?;
    let pages_reference = catalog
        .as_dict_like()
        .and_then(|dict| dict.get("Pages"))
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Pages must be indirect".to_owned()))?;
    let pages_object = document.get_object(pages_reference.0)?;
    let mut pages_dict = pages_object
        .as_dict_like()
        .ok_or_else(|| WriteError::Invalid("page tree root is not a dictionary".to_owned()))?
        .clone();

    let mut cloner = ObjectCloner {
        document: source,
        mapping: HashMap::new(),
        updates: Vec::new(),
        next_number: next_object_number(document),
    };
    let mut inserted_kids = Vec::with_capacity(source_pages.len());
    for (reference, page) in &source_pages {
        let (number, generation) = reference.ok_or_else(|| {
            WriteError::Invalid("source page has no indirect reference".to_owned())
        })?;
        let new_number = cloner.next_number;
        cloner.next_number = cloner.next_number.saturating_add(1);
        cloner.mapping.insert((number, generation), (new_number, 0));
        let object = source.get_object(number)?;
        let source_dict = object
            .as_dict_like()
            .ok_or_else(|| WriteError::Invalid("source page is not a dictionary".to_owned()))?
            .clone();
        let mut dict = Dict::new();
        for (key, value) in source_dict.entries() {
            if key == "Parent" {
                continue;
            }
            dict.insert(key.clone(), cloner.clone_object(value, 1)?);
        }
        dict.insert("Parent", Object::Reference(pages_reference));
        dict.insert(
            "MediaBox",
            Object::Array(
                page.media_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert(
            "CropBox",
            Object::Array(
                page.crop_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert("Rotate", Object::Integer(i64::from(page.rotate)));
        dict.insert(
            "Resources",
            cloner.clone_object(&Object::Dict(page.resources.clone()), 1)?,
        );
        cloner.updates.push(ObjectUpdate {
            number: new_number,
            generation: 0,
            object: Object::Dict(dict),
        });
        inserted_kids.push(Object::Reference((new_number, 0)));
    }

    let mut kids = Vec::with_capacity(base_pages.len() + inserted_kids.len());
    let mut updates = Vec::new();
    for (index, (reference, page)) in base_pages.iter().enumerate() {
        if index == after {
            kids.extend(inserted_kids.iter().cloned());
        }
        let (number, generation) = reference.ok_or_else(|| {
            WriteError::Invalid(format!("page {} has no indirect reference", index + 1))
        })?;
        kids.push(Object::Reference((number, generation)));
        let object = document.get_object(number)?;
        let mut dict = object
            .as_dict_like()
            .ok_or_else(|| WriteError::Invalid(format!("page {} is not a dictionary", index + 1)))?
            .clone();
        dict.insert("Parent", Object::Reference(pages_reference));
        dict.insert(
            "MediaBox",
            Object::Array(
                page.media_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert(
            "CropBox",
            Object::Array(
                page.crop_box
                    .iter()
                    .map(|value| Object::Real(*value))
                    .collect(),
            ),
        );
        dict.insert("Rotate", Object::Integer(i64::from(page.rotate)));
        dict.insert("Resources", Object::Dict(page.resources.clone()));
        updates.push(ObjectUpdate {
            number,
            generation,
            object: Object::Dict(dict),
        });
    }
    if after == base_pages.len() {
        kids.extend(inserted_kids);
    }
    updates.extend(cloner.updates);
    pages_dict.insert("Kids", Object::Array(kids));
    pages_dict.insert(
        "Count",
        Object::Integer((base_pages.len() + source_pages.len()) as i64),
    );
    pages_dict.insert("Type", Object::Name("Pages".to_owned()));
    updates.push(ObjectUpdate {
        number: pages_reference.0,
        generation: pages_reference.1,
        object: Object::Dict(pages_dict),
    });
    Ok((updates, Dict::new()))
}

/// Merges the pages of several PDFs into one output PDF.
///
/// The first document supplies the catalog, trailer metadata, and existing
/// objects; pages and their reachable object graphs from later documents are
/// cloned with fresh object numbers and appended to the root page tree.
pub fn merge_documents(documents: &[&Document]) -> Result<Vec<u8>, WriteError> {
    let Some(base) = documents.first().copied() else {
        return Err(WriteError::Invalid(
            "merge requires at least one input document".to_owned(),
        ));
    };
    if documents
        .iter()
        .any(|document| document.is_encrypted() || document.trailer.get("Encrypt").is_some())
    {
        return Err(WriteError::Unsupported(
            "merge of encrypted documents is not supported yet".to_owned(),
        ));
    }
    let root_ref = base
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let catalog = base.get_object(root_ref.0)?;
    let pages_reference = catalog
        .as_dict_like()
        .and_then(|dict| dict.get("Pages"))
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Pages must be indirect".to_owned()))?;
    let pages_object = base.get_object(pages_reference.0)?;
    let mut pages_dict = pages_object
        .as_dict_like()
        .ok_or_else(|| WriteError::Invalid("page tree root is not a dictionary".to_owned()))?
        .clone();
    let mut kids = pages_dict
        .get("Kids")
        .and_then(Object::as_array)
        .map(<[Object]>::to_vec)
        .unwrap_or_default();
    let base_page_count = base.pages()?.len();

    let mut next_number = next_object_number(base);
    let mut updates = Vec::new();
    let mut added_pages = 0usize;
    for document in &documents[1..] {
        let source_pages = document.pages_with_refs()?;
        let mut cloner = ObjectCloner {
            document,
            mapping: HashMap::new(),
            updates: Vec::new(),
            next_number,
        };
        for (reference, page) in source_pages {
            let (number, generation) = reference.ok_or_else(|| {
                WriteError::Invalid("source page has no indirect reference".to_owned())
            })?;
            let new_number = cloner.next_number;
            cloner.next_number = cloner.next_number.saturating_add(1);
            cloner.mapping.insert((number, generation), (new_number, 0));
            let object = document.get_object(number)?;
            let source_dict = object
                .as_dict_like()
                .ok_or_else(|| WriteError::Invalid("source page is not a dictionary".to_owned()))?
                .clone();
            let mut dict = Dict::new();
            for (key, value) in source_dict.entries() {
                if key == "Parent" {
                    continue;
                }
                dict.insert(key.clone(), cloner.clone_object(value, 1)?);
            }
            dict.insert("Parent", Object::Reference(pages_reference));
            dict.insert(
                "MediaBox",
                Object::Array(
                    page.media_box
                        .iter()
                        .map(|value| Object::Real(*value))
                        .collect(),
                ),
            );
            dict.insert(
                "CropBox",
                Object::Array(
                    page.crop_box
                        .iter()
                        .map(|value| Object::Real(*value))
                        .collect(),
                ),
            );
            dict.insert("Rotate", Object::Integer(i64::from(page.rotate)));
            dict.insert(
                "Resources",
                cloner.clone_object(&Object::Dict(page.resources), 1)?,
            );
            cloner.updates.push(ObjectUpdate {
                number: new_number,
                generation: 0,
                object: Object::Dict(dict),
            });
            kids.push(Object::Reference((new_number, 0)));
            added_pages += 1;
        }
        updates.extend(cloner.updates);
        next_number = cloner.next_number;
    }

    pages_dict.insert("Kids", Object::Array(kids));
    pages_dict.insert(
        "Count",
        Object::Integer((base_page_count + added_pages) as i64),
    );
    pages_dict.insert("Type", Object::Name("Pages".to_owned()));
    updates.push(ObjectUpdate {
        number: pages_reference.0,
        generation: pages_reference.1,
        object: Object::Dict(pages_dict),
    });
    incremental_save(base, &updates, &Dict::new())
}

struct ObjectCloner<'a> {
    document: &'a Document,
    mapping: HashMap<(u32, u16), (u32, u16)>,
    updates: Vec<ObjectUpdate>,
    next_number: u32,
}

impl ObjectCloner<'_> {
    fn clone_object(&mut self, object: &Object, depth: usize) -> Result<Object, WriteError> {
        if depth > 64 {
            return Err(WriteError::Invalid(
                "object graph recursion too deep while merging".to_owned(),
            ));
        }
        match object {
            Object::Reference((number, generation)) => {
                let key = (*number, *generation);
                if let Some(mapped) = self.mapping.get(&key) {
                    return Ok(Object::Reference(*mapped));
                }
                if *number == 0 {
                    return Ok(Object::Null);
                }
                let new_number = self.next_number;
                self.next_number = self.next_number.saturating_add(1);
                let mapped = (new_number, 0);
                self.mapping.insert(key, mapped);
                let source = self.document.get_object(*number)?;
                let cloned = self.clone_object(&source, depth + 1)?;
                self.updates.push(ObjectUpdate {
                    number: new_number,
                    generation: 0,
                    object: cloned.clone(),
                });
                Ok(Object::Reference(mapped))
            }
            Object::Array(items) => {
                let mut cloned = Vec::with_capacity(items.len());
                for item in items {
                    cloned.push(self.clone_object(item, depth + 1)?);
                }
                Ok(Object::Array(cloned))
            }
            Object::Dict(dict) => Ok(Object::Dict(self.clone_dict_entries(dict, depth)?)),
            Object::Stream(stream) => Ok(Object::Stream(pagella_pdf::object::Stream {
                dict: self.clone_dict_entries(&stream.dict, depth + 1)?,
                data: stream.data.clone(),
            })),
            other => Ok(other.clone()),
        }
    }

    fn clone_dict_entries(&mut self, dict: &Dict, depth: usize) -> Result<Dict, WriteError> {
        let mut cloned = Dict::new();
        for (key, value) in dict.entries() {
            cloned.insert(key.clone(), self.clone_object(value, depth + 1)?);
        }
        Ok(cloned)
    }
}

/// Metadata edit plan for `/Info`.
#[derive(Debug, Clone, Default)]
pub struct InfoEdit {
    /// Entries to set (`Title`, `Author`, ...).
    pub entries: Vec<(String, String)>,
    /// Entries to remove.
    pub remove: Vec<String>,
}

/// Builds object and trailer updates applying an `/Info` metadata edit.
pub fn update_info(
    document: &Document,
    edit: &InfoEdit,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let mut info = Dict::new();
    let mut existing: Option<(u32, u16)> = None;
    match document.trailer.get("Info") {
        Some(Object::Reference((number, generation))) => {
            existing = Some((*number, *generation));
            if let Ok(object) = document.get_object(*number) {
                if let Some(dict) = object.as_dict_like() {
                    info = dict.clone();
                }
            }
        }
        Some(Object::Dict(dict)) => info = dict.clone(),
        _ => {}
    }
    for key in &edit.remove {
        info.remove(key);
    }
    for (key, value) in &edit.entries {
        info.insert(key.clone(), Object::String(pdf_text_string(value)));
    }
    let (number, generation) = existing.unwrap_or((next_object_number(document), 0));
    let mut trailer = Dict::new();
    trailer.insert("Info", Object::Reference((number, generation)));
    Ok((
        vec![ObjectUpdate {
            number,
            generation,
            object: Object::Dict(info),
        }],
        trailer,
    ))
}

fn pdf_text_string(value: &str) -> Vec<u8> {
    if value.bytes().all(|byte| (32..=126).contains(&byte)) {
        value.as_bytes().to_vec()
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in value.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes
    }
}

/// Convenience wrapper returning a serialized stream object value.
#[must_use]
pub fn stream_object(dict: Dict, data: Vec<u8>) -> Object {
    Object::Stream(Stream { dict, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_pdf::object::Object;

    fn sample_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    fn three_page_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn serializes_objects_with_escapes_and_stream_length() {
        let mut dict = Dict::new();
        dict.insert("Name", Object::Name("A#B C".to_owned()));
        dict.insert("Text", Object::String(b"a(b)\\c\n\xFF".to_vec()));
        dict.insert("Ref", Object::Reference((7, 2)));
        dict.insert(
            "Items",
            Object::Array(vec![Object::Integer(1), Object::Bool(true)]),
        );
        let mut stream_dict = dict.clone();
        stream_dict.insert("Length", Object::Integer(999));
        let stream = stream_object(stream_dict, b"hello".to_vec());
        let text = String::from_utf8_lossy(&serialize_object(&stream)).to_string();
        assert!(text.contains("/Name /A#23B#20C"));
        assert!(text.contains("/Text (a\\(b\\)\\\\c\\n\\377)"));
        assert!(text.contains("/Ref 7 2 R"));
        assert!(text.contains("/Length 5"));
        assert!(text.contains("stream\nhello\nendstream"));
    }

    #[test]
    fn incremental_save_preserves_prefix_and_reopens() {
        let original = sample_pdf();
        let document = Document::open(original.clone()).expect("open sample pdf");
        let page = document.get_object(3).expect("page object");
        let mut dict = page.as_dict_like().expect("page dict").clone();
        dict.insert("Rotate", Object::Integer(90));
        let update = ObjectUpdate {
            number: 3,
            generation: 0,
            object: Object::Dict(dict),
        };
        let saved = incremental_save(&document, &[update], &Dict::new()).expect("save");
        assert!(saved.starts_with(&original));
        let reopened = Document::open(saved).expect("reopen incremental pdf");
        let updated = reopened.get_object(3).expect("updated page");
        assert_eq!(
            updated.as_dict_like().and_then(|d| d.get_int("Rotate")),
            Some(90)
        );
        assert_eq!(reopened.page_count().expect("page count"), 1);
    }

    #[test]
    fn rebuild_save_produces_clean_classic_xref() {
        let original = sample_pdf();
        let document = Document::open(original).expect("open sample pdf");
        let rebuilt = rebuild_save(&document).expect("rebuild");
        assert!(rebuilt.starts_with(b"%PDF-1.4\n"));
        assert!(rebuilt.ends_with(b"%%EOF\n"));
        let reopened = Document::open(rebuilt).expect("reopen rebuilt pdf");
        assert_eq!(reopened.page_count().expect("page count"), 1);
    }

    #[test]
    fn update_info_creates_and_replaces_info_dictionary() {
        let document = Document::open(sample_pdf()).expect("open sample pdf");
        let edit = InfoEdit {
            entries: vec![("Title".to_owned(), "测试标题".to_owned())],
            remove: Vec::new(),
        };
        let (updates, trailer) = update_info(&document, &edit).expect("info update");
        assert_eq!(updates.len(), 1);
        assert!(matches!(trailer.get("Info"), Some(Object::Reference(_))));
        let saved = incremental_save(&document, &updates, &trailer).expect("save info");
        let reopened = Document::open(saved).expect("reopen info update");
        let Object::Reference((number, _)) =
            reopened.trailer.get("Info").expect("info ref").clone()
        else {
            panic!("info should be indirect");
        };
        let info = reopened.get_object(number).expect("info object");
        let title = info
            .as_dict_like()
            .and_then(|dict| dict.get("Title"))
            .and_then(Object::as_bytes)
            .expect("title bytes");
        assert_eq!(&title[..2], &[0xFE, 0xFF]);
    }

    #[test]
    fn rebuild_with_object_streams_reopens_compressed_pages() {
        let document = Document::open(sample_pdf()).expect("open sample pdf");
        let rebuilt = rebuild_save_with_object_streams(&document).expect("rebuild objstm");
        assert!(rebuilt.starts_with(b"%PDF-1.7\n"));
        let text = String::from_utf8_lossy(&rebuilt);
        assert!(text.contains("/Type /ObjStm"));
        assert!(text.contains("/Type /XRef"));
        assert!(text.contains("startxref"));
        let reopened = Document::open(rebuilt).expect("reopen objstm pdf");
        assert_eq!(reopened.page_count().expect("page count"), 1);
        assert_eq!(
            reopened
                .get_object(3)
                .expect("page")
                .as_dict_like()
                .and_then(|dict| dict.get_name("Type")),
            Some("Page")
        );
    }

    #[test]
    fn rotate_pages_updates_page_dictionary_and_reopens() {
        let document = Document::open(sample_pdf()).expect("open sample pdf");
        let (updates, trailer) = rotate_pages(&document, &[Some(90)]).expect("rotate update");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].number, 3);
        assert!(trailer.is_empty());
        let saved = incremental_save(&document, &updates, &trailer).expect("save rotation");
        let reopened = Document::open(saved).expect("reopen rotated pdf");
        let pages = reopened.pages().expect("pages");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].rotate, 90);
        assert!(rotate_pages(&document, &[Some(45)]).is_err());
        assert!(rotate_pages(&document, &[Some(90), None]).is_err());
    }

    #[test]
    fn select_pages_reorders_and_deletes_pages() {
        let document = Document::open(three_page_pdf()).expect("open three page pdf");
        assert_eq!(document.pages().expect("pages").len(), 3);
        let (updates, trailer) = select_pages(&document, &[2, 0]).expect("select pages");
        let saved = incremental_save(&document, &updates, &trailer).expect("save selection");
        let reopened = Document::open(saved).expect("reopen selected pdf");
        let pages = reopened.pages().expect("pages");
        assert_eq!(pages.len(), 2);
        assert!((pages[0].media_box[2] - 300.0).abs() < 0.01);
        assert!((pages[1].media_box[2] - 100.0).abs() < 0.01);
        assert!(select_pages(&document, &[]).is_err());
        assert!(select_pages(&document, &[0, 0]).is_err());
        assert!(select_pages(&document, &[3]).is_err());
    }

    #[test]
    fn insert_pages_after_preserves_order_and_flattens_tree() {
        let first = Document::open(three_page_pdf()).expect("open base");
        let source = Document::open(sample_pdf()).expect("open source");
        let (updates, trailer) = insert_pages_after(&first, &source, 1).expect("insert");
        let saved = incremental_save(&first, &updates, &trailer).expect("save inserted");
        let reopened = Document::open(saved).expect("reopen inserted");
        let widths: Vec<f64> = reopened
            .pages()
            .expect("pages")
            .iter()
            .map(|page| page.media_box[2] - page.media_box[0])
            .collect();
        assert_eq!(widths, vec![100.0, 100.0, 200.0, 300.0]);
        assert!(insert_pages_after(&first, &source, 4).is_err());
    }

    #[test]
    fn merge_documents_appends_pages_with_cloned_resources() {
        let first = Document::open(three_page_pdf()).expect("open first pdf");
        let second = Document::open(sample_pdf()).expect("open second pdf");
        let merged = merge_documents(&[&first, &second]).expect("merge");
        let reopened = Document::open(merged).expect("reopen merged pdf");
        let pages = reopened.pages().expect("pages");
        assert_eq!(pages.len(), 4);
        assert!((pages[3].media_box[2] - 100.0).abs() < 0.01);
    }
}
