//! XMP metadata stream reading and replacement.

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number};

/// Reads the decoded catalog `/Metadata` XMP packet, if present.
pub fn read_xmp(document: &Document) -> Result<Option<Vec<u8>>, WriteError> {
    let catalog = document
        .catalog()
        .map_err(|error| WriteError::Invalid(format!("catalog cannot be read: {error}")))?;
    let Some(metadata) = catalog.get("Metadata") else {
        return Ok(None);
    };
    match document.resolve(metadata) {
        Object::Stream(_) => document
            .decode_stream_object(metadata)
            .map(Some)
            .map_err(|error| WriteError::Invalid(format!("XMP stream cannot be decoded: {error}"))),
        _ => Err(WriteError::Invalid(
            "catalog /Metadata is not a stream".to_owned(),
        )),
    }
}

/// Replaces the catalog `/Metadata` stream with a new uncompressed XMP packet.
pub fn update_xmp(
    document: &Document,
    packet: &[u8],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if packet.is_empty() {
        return Err(WriteError::Invalid(
            "XMP metadata packet must not be empty".to_owned(),
        ));
    }
    if std::str::from_utf8(packet).is_err() {
        return Err(WriteError::Invalid(
            "XMP metadata packet must be valid UTF-8".to_owned(),
        ));
    }
    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let mut catalog = document
        .get_object(root_ref.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;
    let number = next_object_number(document);
    let mut stream_dict = Dict::new();
    stream_dict.insert("Type", Object::Name("Metadata".to_owned()));
    stream_dict.insert("Subtype", Object::Name("XML".to_owned()));
    catalog.insert("Metadata", Object::Reference((number, 0)));
    let updates = vec![
        ObjectUpdate {
            number,
            generation: 0,
            object: Object::Stream(Stream {
                dict: stream_dict,
                data: packet.to_vec(),
            }),
        },
        ObjectUpdate {
            number: root_ref.0,
            generation: root_ref.1,
            object: Object::Dict(catalog),
        },
    ];
    Ok((updates, Dict::new()))
}

/// Removes the catalog `/Metadata` entry while preserving all other objects.
pub fn remove_xmp(document: &Document) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let root_ref = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let mut catalog = document
        .get_object(root_ref.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;
    catalog.remove("Metadata");
    let updates = vec![ObjectUpdate {
        number: root_ref.0,
        generation: root_ref.1,
        object: Object::Dict(catalog),
    }];
    Ok((updates, Dict::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn updates_and_removes_xmp_metadata() {
        let document = Document::open(sample_pdf()).expect("open sample");
        assert_eq!(read_xmp(&document).expect("read empty"), None);
        let packet = b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/></x:xmpmeta>";
        let (updates, trailer) = update_xmp(&document, packet).expect("update xmp");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save xmp");
        assert!(saved.starts_with(sample_pdf().as_slice()));
        let reopened = Document::open(saved).expect("reopen xmp");
        let read = read_xmp(&reopened).expect("read xmp").expect("xmp present");
        assert_eq!(read, packet);
        let (remove_updates, remove_trailer) = remove_xmp(&reopened).expect("remove xmp");
        let saved = crate::incremental_save(&reopened, &remove_updates, &remove_trailer)
            .expect("save remove");
        let reopened = Document::open(saved).expect("reopen removed xmp");
        assert_eq!(read_xmp(&reopened).expect("read removed xmp"), None);
        assert!(update_xmp(&reopened, b"").is_err());
        assert!(update_xmp(&reopened, &[0xff]).is_err());
    }
}
