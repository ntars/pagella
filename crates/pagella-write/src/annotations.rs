//! Annotation addition and deletion with generated appearances.

use std::collections::BTreeMap;

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, ObjRef, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number};

/// Kind of annotation supported by the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationKind {
    /// Sticky note (`/Subtype /Text`).
    Text,
    /// Free text box (`/Subtype /FreeText`).
    FreeText,
    /// Highlight rectangle (`/Subtype /Highlight`).
    Highlight,
    /// Stamp annotation (`/Subtype /Stamp`).
    Stamp,
}

/// A new annotation to append to a page.
#[derive(Debug, Clone, PartialEq)]
pub struct AddAnnotation {
    /// Zero-based page index.
    pub page: usize,
    /// Annotation kind.
    pub kind: AnnotationKind,
    /// Rectangle in page user space `[x0, y0, x1, y1]`.
    pub rect: [f64; 4],
    /// Text contents.
    pub contents: String,
    /// Optional RGB color (components 0..=1).
    pub color: Option<[f64; 3]>,
}

/// One annotation edit operation.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationEdit {
    /// Add a generated annotation to a page.
    Add(AddAnnotation),
    /// Delete an entry from a page's `/Annots` array by zero-based index.
    Delete {
        /// Zero-based page index.
        page: usize,
        /// Zero-based `/Annots` array index.
        index: usize,
    },
    /// Update contents, rectangle, or color of an existing annotation.
    Update {
        /// Zero-based page index.
        page: usize,
        /// Zero-based `/Annots` array index.
        index: usize,
        /// Replacement rectangle `[x0, y0, x1, y1]`, if provided.
        rect: Option<[f64; 4]>,
        /// Replacement contents, if provided.
        contents: Option<String>,
        /// Replacement RGB color, if provided.
        color: Option<[f64; 3]>,
    },
}

struct PageAnnots {
    reference: ObjRef,
    dict: Dict,
    annots: Vec<Object>,
}

/// Applies annotation additions and deletions, generating appearance streams.
pub fn edit_annotations(
    document: &Document,
    edits: &[AnnotationEdit],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let pages = document.pages_with_refs()?;
    let mut states: BTreeMap<usize, PageAnnots> = BTreeMap::new();
    let mut updates = Vec::new();
    let mut next_number = next_object_number(document);
    for edit in edits {
        match edit {
            AnnotationEdit::Add(add) => {
                if add.page >= pages.len() {
                    return Err(WriteError::Invalid(format!(
                        "annotation page {} is out of range (1..={})",
                        add.page + 1,
                        pages.len()
                    )));
                }
                let state = ensure_page_state(document, &pages, &mut states, add.page)?;
                let page_reference = state.reference;
                let annotation =
                    build_annotation(add, page_reference, &mut updates, &mut next_number);
                state.annots.push(Object::Reference(annotation));
            }
            AnnotationEdit::Delete { page, index } => {
                if *page >= pages.len() {
                    return Err(WriteError::Invalid(format!(
                        "annotation page {} is out of range (1..={})",
                        page + 1,
                        pages.len()
                    )));
                }
                let state = ensure_page_state(document, &pages, &mut states, *page)?;
                if *index >= state.annots.len() {
                    return Err(WriteError::Invalid(format!(
                        "annotation index {} is out of range on page {} (count {})",
                        index,
                        page + 1,
                        state.annots.len()
                    )));
                }
                state.annots.remove(*index);
            }
            AnnotationEdit::Update {
                page,
                index,
                rect,
                contents,
                color,
            } => {
                if *page >= pages.len() {
                    return Err(WriteError::Invalid(format!(
                        "annotation page {} is out of range (1..={})",
                        page + 1,
                        pages.len()
                    )));
                }
                let state = ensure_page_state(document, &pages, &mut states, *page)?;
                let Some(annotation_object) = state.annots.get(*index).cloned() else {
                    return Err(WriteError::Invalid(format!(
                        "annotation index {} is out of range on page {} (count {})",
                        index,
                        page + 1,
                        state.annots.len()
                    )));
                };
                let annotation_ref = annotation_object.as_ref().ok_or_else(|| {
                    WriteError::Unsupported(
                        "updating direct annotation dictionaries is not supported".to_owned(),
                    )
                })?;
                let object = document.get_object(annotation_ref.0)?;
                let mut dict = object
                    .as_dict_like()
                    .ok_or_else(|| {
                        WriteError::Invalid("annotation is not a dictionary".to_owned())
                    })?
                    .clone();
                let kind = annotation_kind_from_dict(&dict)?;
                let old_rect = dict
                    .get("Rect")
                    .map(|value| document.resolve(value))
                    .and_then(|object| object.as_array().map(<[Object]>::to_vec))
                    .and_then(|items| {
                        items
                            .iter()
                            .map(|item| document.resolve(item).as_f64())
                            .collect::<Option<Vec<f64>>>()
                    })
                    .and_then(|values| <[f64; 4]>::try_from(values).ok())
                    .ok_or_else(|| WriteError::Invalid("annotation /Rect is invalid".to_owned()))?;
                let new_rect = rect.unwrap_or(old_rect);
                let new_contents = contents.clone().unwrap_or_else(|| {
                    dict.get("Contents")
                        .map(|value| document.resolve(value))
                        .and_then(|object| match object {
                            Object::String(bytes) => Some(decode_text_bytes(&bytes)),
                            Object::Name(name) => Some(name),
                            _ => None,
                        })
                        .unwrap_or_default()
                });
                let old_color = dict
                    .get("C")
                    .map(|value| document.resolve(value))
                    .and_then(|object| object.as_array().map(<[Object]>::to_vec))
                    .and_then(|items| {
                        items
                            .iter()
                            .map(|item| document.resolve(item).as_f64())
                            .collect::<Option<Vec<f64>>>()
                    })
                    .and_then(|values| <[f64; 3]>::try_from(values).ok());
                let new_color = color.or(old_color).unwrap_or(match kind {
                    AnnotationKind::Highlight => [1.0, 0.92, 0.2],
                    AnnotationKind::FreeText => [1.0, 0.95, 0.6],
                    AnnotationKind::Stamp => [0.2, 0.4, 0.8],
                    AnnotationKind::Text => [1.0, 0.9, 0.3],
                });
                let (x0, y0, x1, y1, width, height) = normalized_rect(new_rect);
                let appearance = append_appearance(
                    kind,
                    x0,
                    y0,
                    x1,
                    y1,
                    width,
                    height,
                    new_contents.trim(),
                    new_color,
                    &mut updates,
                    &mut next_number,
                );
                dict.insert(
                    "Rect",
                    Object::Array(vec![
                        Object::Real(x0),
                        Object::Real(y0),
                        Object::Real(x1),
                        Object::Real(y1),
                    ]),
                );
                dict.insert("Contents", Object::String(pdf_text_bytes(&new_contents)));
                dict.insert(
                    "C",
                    Object::Array(new_color.iter().map(|value| Object::Real(*value)).collect()),
                );
                let mut ap = dict
                    .get("AP")
                    .and_then(Object::as_dict)
                    .cloned()
                    .unwrap_or_default();
                ap.insert("N", Object::Reference(appearance));
                dict.insert("AP", Object::Dict(ap));
                if kind == AnnotationKind::Highlight {
                    dict.insert(
                        "QuadPoints",
                        Object::Array(vec![
                            Object::Real(x0),
                            Object::Real(y1),
                            Object::Real(x1),
                            Object::Real(y1),
                            Object::Real(x1),
                            Object::Real(y0),
                            Object::Real(x0),
                            Object::Real(y0),
                        ]),
                    );
                }
                updates.push(ObjectUpdate {
                    number: annotation_ref.0,
                    generation: annotation_ref.1,
                    object: Object::Dict(dict),
                });
            }
        }
    }
    for (page_index, state) in states {
        let _ = page_index;
        let mut dict = state.dict;
        dict.insert("Annots", Object::Array(state.annots));
        updates.push(ObjectUpdate {
            number: state.reference.0,
            generation: state.reference.1,
            object: Object::Dict(dict),
        });
    }
    Ok((updates, Dict::new()))
}

fn ensure_page_state<'a>(
    document: &Document,
    pages: &[(Option<ObjRef>, pagella_pdf::Page)],
    states: &'a mut BTreeMap<usize, PageAnnots>,
    page_index: usize,
) -> Result<&'a mut PageAnnots, WriteError> {
    if let std::collections::btree_map::Entry::Vacant(entry) = states.entry(page_index) {
        let reference = pages[page_index].0.ok_or_else(|| {
            WriteError::Invalid(format!("page {} has no indirect reference", page_index + 1))
        })?;
        let object = document.get_object(reference.0)?;
        let dict = object
            .as_dict_like()
            .ok_or_else(|| {
                WriteError::Invalid(format!("page {} is not a dictionary", page_index + 1))
            })?
            .clone();
        let annots = dict
            .get("Annots")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default();
        entry.insert(PageAnnots {
            reference,
            dict,
            annots,
        });
    }
    states
        .get_mut(&page_index)
        .ok_or_else(|| WriteError::Invalid("internal page annotation state missing".to_owned()))
}

fn build_annotation(
    add: &AddAnnotation,
    page_reference: ObjRef,
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> ObjRef {
    let x0 = add.rect[0].min(add.rect[2]);
    let y0 = add.rect[1].min(add.rect[3]);
    let x1 = add.rect[0].max(add.rect[2]);
    let y1 = add.rect[1].max(add.rect[3]);
    let width = (x1 - x0).abs().max(1.0);
    let height = (y1 - y0).abs().max(1.0);
    let color = add.color.unwrap_or(match add.kind {
        AnnotationKind::Highlight => [1.0, 0.92, 0.2],
        AnnotationKind::FreeText => [1.0, 0.95, 0.6],
        AnnotationKind::Stamp => [0.2, 0.4, 0.8],
        AnnotationKind::Text => [1.0, 0.9, 0.3],
    });
    let subtype = match add.kind {
        AnnotationKind::Text => "Text",
        AnnotationKind::FreeText => "FreeText",
        AnnotationKind::Highlight => "Highlight",
        AnnotationKind::Stamp => "Stamp",
    };
    let appearance_reference = append_appearance(
        add.kind,
        x0,
        y0,
        x1,
        y1,
        width,
        height,
        add.contents.trim(),
        color,
        updates,
        next_number,
    );
    let annotation_number = allocate(next_number);
    let mut dict = Dict::new();
    dict.insert("Type", Object::Name("Annot".to_owned()));
    dict.insert("Subtype", Object::Name(subtype.to_owned()));
    dict.insert(
        "Rect",
        Object::Array(vec![
            Object::Real(x0),
            Object::Real(y0),
            Object::Real(x1),
            Object::Real(y1),
        ]),
    );
    dict.insert("P", Object::Reference(page_reference));
    dict.insert("F", Object::Integer(4));
    dict.insert("Contents", Object::String(pdf_text_bytes(&add.contents)));
    dict.insert(
        "C",
        Object::Array(color.iter().map(|value| Object::Real(*value)).collect()),
    );
    let mut ap = Dict::new();
    ap.insert("N", Object::Reference(appearance_reference));
    dict.insert("AP", Object::Dict(ap));
    match add.kind {
        AnnotationKind::Highlight => {
            dict.insert("CA", Object::Real(0.5));
            dict.insert(
                "QuadPoints",
                Object::Array(vec![
                    Object::Real(x0),
                    Object::Real(y1),
                    Object::Real(x1),
                    Object::Real(y1),
                    Object::Real(x1),
                    Object::Real(y0),
                    Object::Real(x0),
                    Object::Real(y0),
                ]),
            );
        }
        AnnotationKind::Text => {
            dict.insert("Name", Object::Name("Note".to_owned()));
            dict.insert("Open", Object::Bool(false));
        }
        AnnotationKind::FreeText => {
            dict.insert("DA", Object::String(b"/Helv 10 Tf 0 g".to_vec()));
        }
        AnnotationKind::Stamp => {
            dict.insert("Name", Object::Name("Approved".to_owned()));
        }
    }
    updates.push(ObjectUpdate {
        number: annotation_number,
        generation: 0,
        object: Object::Dict(dict),
    });
    (annotation_number, 0)
}

#[allow(clippy::too_many_arguments)]
fn append_appearance(
    kind: AnnotationKind,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    width: f64,
    height: f64,
    text: &str,
    color: [f64; 3],
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> ObjRef {
    let needs_font = !matches!(kind, AnnotationKind::Highlight);
    let font_number = if needs_font {
        let number = allocate(next_number);
        let mut font = Dict::new();
        font.insert("Type", Object::Name("Font".to_owned()));
        font.insert("Subtype", Object::Name("Type1".to_owned()));
        font.insert("BaseFont", Object::Name("Helvetica".to_owned()));
        updates.push(ObjectUpdate {
            number,
            generation: 0,
            object: Object::Dict(font),
        });
        Some(number)
    } else {
        None
    };
    let _ = (x0, y0, x1, y1);
    let visible_text = match kind {
        AnnotationKind::Stamp if text.is_empty() => "APPROVED",
        AnnotationKind::Text if text.is_empty() => "Note",
        _ => text,
    };
    let content = match kind {
        AnnotationKind::Highlight => format!(
            "q {:.3} {:.3} {:.3} rg 0 0 {:.2} {:.2} re f Q",
            color[0], color[1], color[2], width, height
        ),
        AnnotationKind::Text => format!(
            "q {:.3} {:.3} {:.3} rg 0 0 {:.2} {:.2} re f Q BT /Helv 9 Tf 3 {:.2} Td ({}) Tj ET",
            color[0],
            color[1],
            color[2],
            width,
            height,
            (height - 12.0).max(2.0),
            escape_pdf_string(&pdf_text_bytes(visible_text))
        ),
        AnnotationKind::FreeText => format!(
            "q {:.3} {:.3} {:.3} rg 0 0 {:.2} {:.2} re f Q BT /Helv 10 Tf 4 {:.2} Td ({}) Tj ET",
            color[0],
            color[1],
            color[2],
            width,
            height,
            (height - 14.0).max(2.0),
            escape_pdf_string(&pdf_text_bytes(visible_text))
        ),
        AnnotationKind::Stamp => format!(
            "q {:.3} {:.3} {:.3} RG 1.5 w 1 1 {:.2} {:.2} re S Q BT /Helv 12 Tf 4 {:.2} Td ({}) Tj ET",
            color[0],
            color[1],
            color[2],
            (width - 2.0).max(1.0),
            (height - 2.0).max(1.0),
            (height - 16.0).max(2.0),
            escape_pdf_string(&pdf_text_bytes(visible_text))
        ),
    }
    .into_bytes();
    let appearance_number = allocate(next_number);
    let mut stream_dict = Dict::new();
    stream_dict.insert("Type", Object::Name("XObject".to_owned()));
    stream_dict.insert("Subtype", Object::Name("Form".to_owned()));
    stream_dict.insert(
        "BBox",
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(width),
            Object::Real(height),
        ]),
    );
    if let Some(font_number) = font_number {
        let mut font_resources = Dict::new();
        font_resources.insert("Helv", Object::Reference((font_number, 0)));
        let mut resources = Dict::new();
        resources.insert("Font", Object::Dict(font_resources));
        stream_dict.insert("Resources", Object::Dict(resources));
    }
    updates.push(ObjectUpdate {
        number: appearance_number,
        generation: 0,
        object: Object::Stream(Stream {
            dict: stream_dict,
            data: content,
        }),
    });
    (appearance_number, 0)
}

fn normalized_rect(rect: [f64; 4]) -> (f64, f64, f64, f64, f64, f64) {
    let x0 = rect[0].min(rect[2]);
    let y0 = rect[1].min(rect[3]);
    let x1 = rect[0].max(rect[2]);
    let y1 = rect[1].max(rect[3]);
    (
        x0,
        y0,
        x1,
        y1,
        (x1 - x0).abs().max(1.0),
        (y1 - y0).abs().max(1.0),
    )
}

fn annotation_kind_from_dict(dict: &Dict) -> Result<AnnotationKind, WriteError> {
    match dict.get_name("Subtype") {
        Some("Text") => Ok(AnnotationKind::Text),
        Some("FreeText") => Ok(AnnotationKind::FreeText),
        Some("Highlight") => Ok(AnnotationKind::Highlight),
        Some("Stamp") => Ok(AnnotationKind::Stamp),
        other => Err(WriteError::Unsupported(format!(
            "updating annotation subtype `{}` is not supported yet",
            other.unwrap_or("")
        ))),
    }
}

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let mut units = Vec::new();
        for chunk in bytes[2..].chunks_exact(2) {
            units.push(u16::from_be_bytes([chunk[0], chunk[1]]));
        }
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn allocate(next_number: &mut u32) -> u32 {
    let number = *next_number;
    *next_number = next_number.saturating_add(1);
    number
}

fn pdf_text_bytes(value: &str) -> Vec<u8> {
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

fn escape_pdf_string(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            32..=126 => out.push(char::from(byte)),
            _ => out.push_str(&format!("\\{byte:03o}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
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

    fn annots(document: &Document) -> Vec<Object> {
        let page = document.get_object(3).expect("page");
        page.as_dict_like()
            .and_then(|dict| dict.get("Annots"))
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default()
    }

    #[test]
    fn adds_and_deletes_highlight_and_free_text_annotations() {
        let document = Document::open(sample_pdf()).expect("open sample");
        let edits = vec![
            AnnotationEdit::Add(AddAnnotation {
                page: 0,
                kind: AnnotationKind::Highlight,
                rect: [10.0, 20.0, 80.0, 32.0],
                contents: "important".to_owned(),
                color: None,
            }),
            AnnotationEdit::Add(AddAnnotation {
                page: 0,
                kind: AnnotationKind::FreeText,
                rect: [100.0, 40.0, 180.0, 70.0],
                contents: "note here".to_owned(),
                color: Some([1.0, 1.0, 0.7]),
            }),
        ];
        let (updates, trailer) = edit_annotations(&document, &edits).expect("add annotations");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let list = annots(&reopened);
        assert_eq!(list.len(), 2);
        let first = reopened.resolve(&list[0]);
        let first_dict = first.as_dict_like().expect("first annotation");
        assert_eq!(first_dict.get_name("Subtype"), Some("Highlight"));
        assert!(first_dict.get("QuadPoints").is_some());
        assert_eq!(first_dict.get_int("CA"), None);
        let second = reopened.resolve(&list[1]);
        let second_dict = second.as_dict_like().expect("second annotation");
        assert_eq!(second_dict.get_name("Subtype"), Some("FreeText"));
        let appearance = second_dict
            .get("AP")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|ap| ap.get("N").cloned())
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(&appearance) else {
            panic!("annotation appearance should be a stream");
        };
        assert!(String::from_utf8_lossy(&stream.data).contains("(note here)"));

        let (update_updates, update_trailer) = edit_annotations(
            &reopened,
            &[AnnotationEdit::Update {
                page: 0,
                index: 1,
                rect: Some([120.0, 45.0, 190.0, 75.0]),
                contents: Some("updated note".to_owned()),
                color: Some([1.0, 1.0, 1.0]),
            }],
        )
        .expect("update annotation");
        let saved = crate::incremental_save(&reopened, &update_updates, &update_trailer)
            .expect("save update");
        let reopened = Document::open(saved).expect("reopen update");
        let list = annots(&reopened);
        let updated = reopened.resolve(&list[1]);
        let updated_dict = updated.as_dict_like().expect("updated annotation");
        assert_eq!(
            updated_dict.get("Contents").and_then(|value| match value {
                Object::String(bytes) => Some(decode_text_bytes(bytes)),
                _ => None,
            }),
            Some("updated note".to_owned())
        );
        let updated_ap = updated_dict
            .get("AP")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|ap| ap.get("N").cloned())
            .expect("updated AP N");
        let Object::Stream(updated_stream) = reopened.resolve(&updated_ap) else {
            panic!("updated appearance stream");
        };
        assert!(String::from_utf8_lossy(&updated_stream.data).contains("(updated note)"));

        let (delete_updates, delete_trailer) =
            edit_annotations(&reopened, &[AnnotationEdit::Delete { page: 0, index: 0 }])
                .expect("delete annotation");
        let saved = crate::incremental_save(&reopened, &delete_updates, &delete_trailer)
            .expect("save delete");
        let reopened = Document::open(saved).expect("reopen delete");
        let list = annots(&reopened);
        assert_eq!(list.len(), 1);
        assert_eq!(
            reopened
                .resolve(&list[0])
                .as_dict_like()
                .and_then(|dict| dict.get_name("Subtype")),
            Some("FreeText")
        );
    }

    #[test]
    fn rejects_bad_annotation_page_and_index() {
        let document = Document::open(sample_pdf()).expect("open sample");
        assert!(
            edit_annotations(&document, &[AnnotationEdit::Delete { page: 0, index: 0 }],).is_err()
        );
        assert!(
            edit_annotations(
                &document,
                &[AnnotationEdit::Add(AddAnnotation {
                    page: 2,
                    kind: AnnotationKind::Text,
                    rect: [0.0, 0.0, 10.0, 10.0],
                    contents: String::new(),
                    color: None,
                })],
            )
            .is_err()
        );
    }
}
