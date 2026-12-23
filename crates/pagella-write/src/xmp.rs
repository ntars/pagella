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

/// Summary of common XMP fields used by `pagella info` and validation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmpSummary {
    /// `dc:title` text (first `rdf:li` value).
    pub title: Option<String>,
    /// `dc:creator` text.
    pub creator: Option<String>,
    /// `dc:language` text.
    pub language: Option<String>,
    /// `pdfaid:part` attribute value.
    pub pdfa_part: Option<String>,
    /// `pdfaid:conformance` attribute value.
    pub pdfa_conformance: Option<String>,
    /// `xmp:CreatorTool` text.
    pub creator_tool: Option<String>,
    /// `pdf:Producer` text.
    pub producer: Option<String>,
}

fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after = &xml[start + open.len()..];
    let close = format!("</{tag}>");
    let end = after.find(&close)?;
    let inner = &after[..end];
    let li_start = inner.find("<rdf:li");
    let text = if let Some(index) = li_start {
        let rest = &inner[index + "<rdf:li".len()..];
        let gt = rest.find('>')? + 1;
        let body = &rest[gt..];
        let li_end = body.find("</rdf:li>")?;
        body[..li_end].trim().to_owned()
    } else {
        let body = inner.strip_prefix('>').unwrap_or(inner);
        body.trim().to_owned()
    };
    if text.is_empty() { None } else { Some(text) }
}

fn attribute_value(xml: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = xml.find(&needle)? + needle.len();
    let end = xml[start..].find('"')?;
    let value = xml[start..start + end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// Extracts a small subset of XMP metadata fields by tag/attribute scanning.
///
/// This is deliberately a tolerant text scan rather than a full XML parser,
/// matching the existing XMP handling which accepts arbitrary producer packets.
#[must_use]
pub fn summarize_xmp(packet: &[u8]) -> XmpSummary {
    let Ok(xml) = std::str::from_utf8(packet) else {
        return XmpSummary::default();
    };
    XmpSummary {
        title: tag_text(xml, "dc:title"),
        creator: tag_text(xml, "dc:creator"),
        language: tag_text(xml, "dc:language"),
        pdfa_part: attribute_value(xml, "pdfaid:part"),
        pdfa_conformance: attribute_value(xml, "pdfaid:conformance"),
        creator_tool: tag_text(xml, "xmp:CreatorTool"),
        producer: tag_text(xml, "pdf:Producer"),
    }
}

/// Replaces the catalog `/Metadata` stream with a new uncompressed XMP packet./// Replaces the catalog `/Metadata` stream with a new uncompressed XMP packet.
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

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn summarizes_common_xmp_fields() {
        let packet = r#"<?xpacket begin=""?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:pdf="http://ns.adobe.com/pdf/1.3/" pdfaid:part="1" pdfaid:conformance="B"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">示例标题</rdf:li></rdf:Alt></dc:title><dc:creator><rdf:Seq><rdf:li>张三</rdf:li></rdf:Seq></dc:creator><dc:language><rdf:Bag><rdf:li>zh-CN</rdf:li></rdf:Bag></dc:language><xmp:CreatorTool>Pagella Writer</xmp:CreatorTool><pdf:Producer>Pagella 1.0</pdf:Producer></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;
        let summary = summarize_xmp(packet.as_bytes());
        assert_eq!(summary.title.as_deref(), Some("示例标题"));
        assert_eq!(summary.creator.as_deref(), Some("张三"));
        assert_eq!(summary.language.as_deref(), Some("zh-CN"));
        assert_eq!(summary.pdfa_part.as_deref(), Some("1"));
        assert_eq!(summary.pdfa_conformance.as_deref(), Some("B"));
        assert_eq!(summary.creator_tool.as_deref(), Some("Pagella Writer"));
        assert_eq!(summary.producer.as_deref(), Some("Pagella 1.0"));
        assert_eq!(summarize_xmp(b"not utf8 \xff"), XmpSummary::default());
    }
}
