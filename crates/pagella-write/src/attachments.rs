//! Embedded file attachments (`/Names /EmbeddedFiles`).

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, ObjRef, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number};

/// One embedded file entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    /// Name-tree key (the attachment name).
    pub name: String,
    /// Optional `/Desc` description.
    pub description: String,
    /// Uncompressed stream length when available.
    pub size: usize,
}

/// Lists embedded file attachments from the catalog `/Names /EmbeddedFiles`.
pub fn list_attachments(document: &Document) -> Result<Vec<AttachmentInfo>, WriteError> {
    let entries = collect_entries(document)?;
    let mut attachments = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        let resolved = document.resolve(&value);
        let Some(spec) = resolved.as_dict_like() else {
            continue;
        };
        let description = spec.get("Desc").and_then(decode_text).unwrap_or_default();
        let size = spec
            .get("EF")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|ef| ef.get("F").cloned())
            .and_then(|value| {
                let resolved = document.resolve(&value);
                let dict = resolved.as_dict_like()?;
                let declared = dict
                    .get("Params")
                    .map(|value| document.resolve(value))
                    .and_then(|object| object.as_dict_like().cloned())
                    .and_then(|params| params.get_int("Size"));
                if let Some(size) = declared {
                    return usize::try_from(size).ok();
                }
                document
                    .decode_stream_object(&value)
                    .ok()
                    .map(|data| data.len())
            })
            .unwrap_or(0);
        attachments.push(AttachmentInfo {
            name,
            description,
            size,
        });
    }
    attachments.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(attachments)
}

/// Adds or replaces an embedded file attachment.
///
/// Returns object updates for the embedded stream, file specification, and
/// catalog. The caller saves them with [`crate::incremental_save`].
pub fn add_attachment(
    document: &Document,
    name: &str,
    data: &[u8],
    description: &str,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if name.is_empty() {
        return Err(WriteError::Invalid(
            "attachment name must not be empty".to_owned(),
        ));
    }
    let catalog_reference = catalog_reference(document)?;
    let mut catalog = document.catalog()?;
    let mut entries = collect_entries(document)?;
    entries.retain(|(entry_name, _)| entry_name != name);
    let mut next_number = next_object_number(document);
    let stream_number = allocate(&mut next_number);
    let spec_number = allocate(&mut next_number);

    let mut stream_dict = Dict::new();
    stream_dict.insert("Type", Object::Name("EmbeddedFile".to_owned()));
    let mut params = Dict::new();
    params.insert("Size", Object::Integer(data.len() as i64));
    stream_dict.insert("Params", Object::Dict(params));
    stream_dict.insert("Length", Object::Integer(data.len() as i64));

    let mut spec_dict = Dict::new();
    spec_dict.insert("Type", Object::Name("Filespec".to_owned()));
    spec_dict.insert("F", Object::String(pdf_text_bytes(name)));
    spec_dict.insert("UF", Object::String(pdf_text_bytes(name)));
    if !description.is_empty() {
        spec_dict.insert("Desc", Object::String(pdf_text_bytes(description)));
    }
    let mut ef = Dict::new();
    ef.insert("F", Object::Reference((stream_number, 0)));
    spec_dict.insert("EF", Object::Dict(ef));

    entries.push((name.to_owned(), Object::Reference((spec_number, 0))));
    let catalog_update = rebuild_catalog_names(document, &mut catalog, entries, true)?;

    let updates = vec![
        ObjectUpdate {
            number: stream_number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: stream_dict,
                data: data.to_vec(),
            }),
        },
        ObjectUpdate {
            number: spec_number,
            generation: 0,
            object: Object::Dict(spec_dict),
        },
        ObjectUpdate {
            number: catalog_reference.0,
            generation: catalog_reference.1,
            object: Object::Dict(catalog_update),
        },
    ];
    Ok((updates, Dict::new()))
}

/// Removes an embedded file attachment by name.
pub fn remove_attachment(
    document: &Document,
    name: &str,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let catalog_reference = catalog_reference(document)?;
    let mut catalog = document.catalog()?;
    let mut entries = collect_entries(document)?;
    let before = entries.len();
    entries.retain(|(entry_name, _)| entry_name != name);
    if entries.len() == before {
        return Err(WriteError::Invalid(format!(
            "attachment `{name}` was not found"
        )));
    }
    let catalog_update = rebuild_catalog_names(document, &mut catalog, entries, false)?;
    let updates = vec![ObjectUpdate {
        number: catalog_reference.0,
        generation: catalog_reference.1,
        object: Object::Dict(catalog_update),
    }];
    Ok((updates, Dict::new()))
}

fn catalog_reference(document: &Document) -> Result<ObjRef, WriteError> {
    document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root is not an indirect reference".to_owned()))
}

fn collect_entries(document: &Document) -> Result<Vec<(String, Object)>, WriteError> {
    let catalog = document.catalog()?;
    let Some(names) = catalog
        .get("Names")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        return Ok(Vec::new());
    };
    let Some(embedded) = names.get("EmbeddedFiles").cloned() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    collect_name_tree(document, &embedded, 0, &mut out)?;
    out.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(out)
}

fn collect_name_tree(
    document: &Document,
    node: &Object,
    depth: usize,
    out: &mut Vec<(String, Object)>,
) -> Result<(), WriteError> {
    if depth >= 16 {
        return Ok(());
    }
    let resolved = document.resolve(node);
    let Some(dict) = resolved.as_dict_like() else {
        return Ok(());
    };
    if let Some(names) = dict
        .get("Names")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
    {
        let mut index = 0;
        while index + 1 < names.len() {
            let key = document.resolve(&names[index]);
            let value = names[index + 1].clone();
            if let Some(name) = decode_text(&key) {
                out.push((name, value));
            }
            index += 2;
        }
    }
    if let Some(kids) = dict
        .get("Kids")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
    {
        for kid in kids {
            collect_name_tree(document, &kid, depth + 1, out)?;
        }
    }
    Ok(())
}

fn rebuild_catalog_names(
    document: &Document,
    catalog: &mut Dict,
    mut entries: Vec<(String, Object)>,
    keep_empty: bool,
) -> Result<Dict, WriteError> {
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut names = catalog
        .get("Names")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    if entries.is_empty() && !keep_empty {
        names.remove("EmbeddedFiles");
        if names.is_empty() {
            catalog.remove("Names");
        } else {
            catalog.insert("Names", Object::Dict(names));
        }
        return Ok(catalog.clone());
    }
    let mut pairs = Vec::with_capacity(entries.len() * 2);
    for (name, value) in entries {
        pairs.push(Object::String(pdf_text_bytes(&name)));
        pairs.push(value);
    }
    let mut tree = Dict::new();
    tree.insert("Names", Object::Array(pairs));
    names.insert("EmbeddedFiles", Object::Dict(tree));
    catalog.insert("Names", Object::Dict(names));
    Ok(catalog.clone())
}

fn allocate(next_number: &mut u32) -> u32 {
    let number = *next_number;
    *next_number = next_number.saturating_add(1);
    number
}

fn decode_text(object: &Object) -> Option<String> {
    let bytes = match object {
        Object::String(bytes) => bytes,
        Object::Name(name) => return Some(name.clone()),
        _ => return None,
    };
    Some(decode_text_bytes(bytes))
}

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Names << /Dests << /Names [(p) 3 0 R] >> >> >>",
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

    #[test]
    fn adds_lists_and_removes_attachments_preserving_names_tree() {
        let document = Document::open(sample_pdf()).expect("open");
        assert!(list_attachments(&document).expect("list empty").is_empty());
        let (updates, trailer) =
            add_attachment(&document, "notes.txt", b"hello", "greeting").expect("add notes");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let list = list_attachments(&reopened).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "notes.txt");
        assert_eq!(list[0].description, "greeting");
        assert_eq!(list[0].size, 5);

        let (updates, trailer) =
            add_attachment(&reopened, "报告.bin", &[1, 2, 3, 4], "").expect("add second");
        let saved = crate::incremental_save(&reopened, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let list = list_attachments(&reopened).expect("list");
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .any(|item| item.name == "报告.bin" && item.size == 4)
        );
        let catalog = reopened.catalog().expect("catalog");
        let names = catalog
            .get("Names")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .expect("Names");
        assert!(names.get("Dests").is_some());

        let (updates, trailer) = remove_attachment(&reopened, "notes.txt").expect("remove notes");
        let saved = crate::incremental_save(&reopened, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let list = list_attachments(&reopened).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "报告.bin");
        let (updates, trailer) = remove_attachment(&reopened, "报告.bin").expect("remove last");
        let saved = crate::incremental_save(&reopened, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        assert!(list_attachments(&reopened).expect("list empty").is_empty());
        let catalog = reopened.catalog().expect("catalog");
        let names = catalog
            .get("Names")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .expect("Names with Dests");
        assert!(names.get("EmbeddedFiles").is_none());
        assert!(names.get("Dests").is_some());
        assert!(remove_attachment(&reopened, "missing").is_err());
        assert!(add_attachment(&reopened, "", b"x", "").is_err());
    }
}
