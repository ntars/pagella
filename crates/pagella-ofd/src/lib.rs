//! Pagella OFD crate — OFD package reading and basic content-to-IR conversion.

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Color, Document as IrDocument, Glyph, Line, Page, Point, Rect, ResourceKind,
    ResourceRef, Style,
};
use std::collections::HashMap;
use std::io::{Cursor, Read};

/// Human-readable status of the OFD crate.
pub const OFD_STATUS: &str = "M3 in progress: OFD package reader and basic content IR";

/// Errors returned while reading an OFD package or converting it to IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfdError {
    /// The ZIP container could not be opened or an entry failed to read.
    Zip(String),
    /// A required package part was missing.
    MissingPart(String),
    /// A text part was not valid UTF-8.
    Encoding(String),
    /// An XML part could not be parsed.
    Xml(String),
    /// `OFD.xml` lacked a DocRoot.
    MissingDocRoot,
    /// Signing failed (key/certificate).
    Signing(String),
}

impl core::fmt::Display for OfdError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "OFD zip error: {error}"),
            Self::MissingPart(part) => write!(f, "OFD package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "OFD text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "OFD XML error: {error}"),
            Self::MissingDocRoot => f.write_str("OFD.xml has no DocRoot"),
            Self::Signing(message) => write!(f, "OFD signing error: {message}"),
        }
    }
}

impl std::error::Error for OfdError {}

/// A page reference from Document.xml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfdPageRef {
    /// Page ID.
    pub id: String,
    /// Resolved content path relative to the package root.
    pub content_path: String,
}

/// A font resource entry from Document.xml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfdFont {
    /// Font resource ID.
    pub id: String,
    /// Optional display name.
    pub name: Option<String>,
    /// Optional font file path.
    pub font_file: Option<String>,
}

/// A signature entry referenced from Document.xml.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfdSignature {
    /// Signature ID.
    pub id: String,
    /// Resolved signature XML path.
    pub path: String,
    /// Raw signature XML text.
    pub xml: String,
    /// Resolved seal XML path (if any).
    pub seal_path: Option<String>,
    /// Raw seal XML text (if any).
    pub seal_xml: Option<String>,
    /// Resolved signed value path (if any).
    pub signed_value_path: Option<String>,
    /// Raw signed value bytes (if any).
    pub signed_value: Option<Vec<u8>>,
    /// Parsed SignedInfo fields.
    pub signed_info: Option<OfdSignedInfo>,
    /// Concatenated bytes of the signed scope (referenced files), or the
    /// document XML when no references are declared.
    pub signed_scope_data: Vec<u8>,
}

/// Parsed OFD SignedInfo fields (digest method, digest value, signer id, sign time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfdSignedInfo {
    /// Digest method (e.g. "SM3").
    pub digest_method: String,
    /// Digest value (hex).
    pub digest_value: String,
    /// Signer identifier.
    pub signer_id: Option<String>,
    /// Sign time string.
    pub sign_time: Option<String>,
    /// Signed scope (file paths) for digest coverage.
    pub signed_scopes: Vec<String>,
}

/// Result of verifying an OFD signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfdSignatureStatus {
    /// Signature verified successfully.
    Valid,
    /// Signature digest does not match SignedInfo.
    DigestMismatch,
    /// SM2 signature verification failed.
    SignatureMismatch,
    /// Certificate mismatch or missing.
    CertificateMismatch,
    /// Seal signature verification failed.
    InvalidSeal,
    /// No signature data found.
    MissingSignature,
}

/// Parsed OFD package structure.
#[derive(Debug, Clone, PartialEq)]
pub struct OfdPackage {
    /// Raw `OFD.xml`.
    pub ofd_xml: String,
    /// Resolved `DocRoot` path (for example `Doc_0/Document.xml`).
    pub doc_root: String,
    /// Raw root document XML.
    pub document_xml: String,
    /// Pages in document order.
    pub pages: Vec<OfdPageRef>,
    /// Font resources declared by the document.
    pub fonts: Vec<OfdFont>,
    /// Signature entries read from referenced signature files.
    pub signatures: Vec<OfdSignature>,
    /// Page width in points derived from `PageArea/PhysicalBox`.
    pub page_width: f64,
    /// Page height in points derived from `PageArea/PhysicalBox`.
    pub page_height: f64,
    /// Binary multimedia resources keyed by resource ID.
    pub images: HashMap<String, Vec<u8>>,
}

impl OfdPackage {
    /// Parses an OFD package from ZIP bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, OfdError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| OfdError::Zip(error.to_string()))?;
        let ofd_xml = read_part(&mut archive, "OFD.xml")?;
        let ofd_doc = roxmltree::Document::parse(&ofd_xml)
            .map_err(|error| OfdError::Xml(error.to_string()))?;
        let doc_root = ofd_doc
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "DocRoot")
            .and_then(|node| node.text())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .ok_or(OfdError::MissingDocRoot)?;
        let document_xml = read_part(&mut archive, &doc_root)?;
        let document = roxmltree::Document::parse(&document_xml)
            .map_err(|error| OfdError::Xml(error.to_string()))?;
        let doc_dir = doc_root
            .rsplit_once('/')
            .map(|(directory, _)| directory.to_owned())
            .unwrap_or_default();
        let mut pages = Vec::new();
        for page in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "Page")
        {
            let Some(id) = attr_local(page, "ID") else {
                continue;
            };
            let Some(base_loc) = attr_local(page, "BaseLoc") else {
                continue;
            };
            pages.push(OfdPageRef {
                id,
                content_path: resolve_path(&doc_dir, &base_loc),
            });
        }
        let mut fonts = Vec::new();
        for font in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "Font")
        {
            if let Some(id) = attr_local(font, "ID") {
                fonts.push(OfdFont {
                    id,
                    name: attr_local(font, "FontName"),
                    font_file: attr_local(font, "FontFile"),
                });
            }
        }
        let mut signatures = Vec::new();
        for signature in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "Signature")
        {
            let Some(id) = attr_local(signature, "ID") else {
                continue;
            };
            let Some(base_loc) = attr_local(signature, "BaseLoc") else {
                continue;
            };
            let path = resolve_path(&doc_dir, &base_loc);
            let xml = read_part(&mut archive, &path)?;
            // SignedInfo / Seal / SignedValue live inside Signature.xml.
            let sig_doc = roxmltree::Document::parse(&xml)
                .map_err(|error| OfdError::Xml(error.to_string()))?;
            let sig_root = sig_doc.root_element();
            let seal_path = sig_root
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "Seal")
                .and_then(|node| node.attribute("BaseLoc"))
                .map(|loc| resolve_path(&doc_dir, loc));
            let seal_xml = seal_path
                .as_ref()
                .and_then(|p| read_part(&mut archive, p).ok());
            let signed_value_path = sig_root
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "SignedValue")
                .and_then(|node| node.attribute("BaseLoc"))
                .map(|loc| resolve_path(&doc_dir, loc));
            let signed_value = signed_value_path
                .as_ref()
                .and_then(|p| read_part_bytes(&mut archive, p).ok());
            let signed_info = parse_signed_info(sig_root);
            let mut signed_scope_data = Vec::new();
            if let Some(info) = &signed_info {
                if info.signed_scopes.is_empty() {
                    signed_scope_data.extend_from_slice(document_xml.as_bytes());
                } else {
                    for scope in &info.signed_scopes {
                        let scope_path = resolve_path(&doc_dir, scope);
                        if let Ok(bytes) = read_part_bytes(&mut archive, &scope_path) {
                            signed_scope_data.extend_from_slice(&bytes);
                        }
                    }
                }
            }
            signatures.push(OfdSignature {
                id,
                path,
                xml,
                seal_path,
                seal_xml,
                signed_value_path,
                signed_value,
                signed_info,
                signed_scope_data,
            });
        }
        let (page_width, page_height) = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "PhysicalBox")
            .and_then(|box_node| box_node.text())
            .and_then(parse_physical_box)
            .unwrap_or((595.0, 842.0));
        let mut images = HashMap::new();
        for multimedia in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "MultiMedia")
        {
            let Some(id) = attr_local(multimedia, "ID") else {
                continue;
            };
            let Some(base_loc) = attr_local(multimedia, "BaseLoc") else {
                continue;
            };
            let path = resolve_path(&doc_dir, &base_loc);
            match archive.by_name(&path) {
                Ok(mut entry) => {
                    let mut bytes = Vec::new();
                    entry
                        .read_to_end(&mut bytes)
                        .map_err(|error| OfdError::Zip(error.to_string()))?;
                    images.insert(id, bytes);
                }
                Err(zip::result::ZipError::FileNotFound) => {}
                Err(error) => return Err(OfdError::Zip(error.to_string())),
            }
        }
        Ok(Self {
            ofd_xml,
            doc_root,
            document_xml,
            pages,
            fonts,
            signatures,
            page_width,
            page_height,
            images,
        })
    }

    /// Verifies each signature entry referenced by the document.
    ///
    /// Returns a list of `(signature_id, status)` pairs. The status is
    /// `Valid` when the SignedInfo digest equals the SM3 digest of the
    /// referenced signed scopes and the SM2 signature in `SignedValue.dat`
    /// verifies against the signer certificate embedded in the package.
    pub fn verify_signatures(&self) -> Vec<(String, OfdSignatureStatus)> {
        self.signatures
            .iter()
            .map(|signature| {
                let id = signature.id.clone();
                let Some(signed_info) = &signature.signed_info else {
                    return (id, OfdSignatureStatus::MissingSignature);
                };
                let Some(signed_value) = &signature.signed_value else {
                    return (id, OfdSignatureStatus::MissingSignature);
                };
                let computed = pagella_gm::sm3(&signature.signed_scope_data);
                let expected = hex_decode(&signed_info.digest_value);
                if !expected.is_empty() && expected != computed {
                    return (id, OfdSignatureStatus::DigestMismatch);
                }
                // Without a signer certificate we cannot verify the SM2 signature.
                let Some(cert) = signature
                    .seal_xml
                    .as_ref()
                    .and_then(|xml| extract_cert_from_seal(xml))
                else {
                    return (id, OfdSignatureStatus::CertificateMismatch);
                };
                match pagella_gm::public_key_from_certificate(&cert) {
                    Ok(public) => {
                        if pagella_gm::verify(
                            public,
                            &computed,
                            pagella_gm::DEFAULT_ID,
                            signed_value,
                        )
                        .is_ok()
                        {
                            (id, OfdSignatureStatus::Valid)
                        } else {
                            (id, OfdSignatureStatus::SignatureMismatch)
                        }
                    }
                    Err(_) => (id, OfdSignatureStatus::CertificateMismatch),
                }
            })
            .collect()
    }
}

fn hex_decode(text: &str) -> Vec<u8> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return Vec::new();
    }
    (0..text.len())
        .step_by(2)
        .filter_map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

fn extract_cert_from_seal(xml: &str) -> Option<Vec<u8>> {
    // Seal.esl is a base64-encoded DER certificate in OFD.
    let start = xml.find("<Cert>")?;
    let end = xml.find("</Cert>")?;
    let b64 = xml[start + 6..end].trim();
    base64_decode(b64)
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    // Minimal base64 decoder for certificate extraction.
    const TABLE: [i8; 128] = [
        -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
        -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 62, -1, -1,
        -1, 63, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, -1, -1, -1, -1, -1, -1, -1, 0, 1, 2, 3, 4,
        5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, -1, -1, -1,
        -1, -1, -1, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45,
        46, 47, 48, 49, 50, 51, -1, -1, -1, -1, -1,
    ];
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u8;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        if byte >= 128 {
            return None;
        }
        let value = TABLE[byte as usize];
        if value < 0 {
            continue;
        }
        buf = (buf << 6) | (value as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn parse_physical_box(text: &str) -> Option<(f64, f64)> {
    let values: Vec<f64> = text
        .split_whitespace()
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let width = values[2].abs() * 72.0 / 25.4;
    let height = values[3].abs() * 72.0 / 25.4;
    if width > 0.0 && height > 0.0 {
        Some((width, height))
    } else {
        None
    }
}

fn parse_rgb_color(text: &str) -> Option<Color> {
    let values: Vec<f64> = text
        .split_whitespace()
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    if values.len() < 3 {
        return None;
    }
    Some(Color {
        red: (values[0] / 255.0).clamp(0.0, 1.0),
        green: (values[1] / 255.0).clamp(0.0, 1.0),
        blue: (values[2] / 255.0).clamp(0.0, 1.0),
    })
}

fn parse_signed_info(signature: roxmltree::Node<'_, '_>) -> Option<OfdSignedInfo> {
    let signed_info = signature
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "SignedInfo")?;
    let digest_method = signed_info
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "DigestMethod")
        .and_then(|node| node.attribute("Algorithm"))
        .unwrap_or("SM3")
        .to_owned();
    let digest_value = signed_info
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "DigestValue")
        .and_then(|node| node.text())
        .unwrap_or("")
        .trim()
        .to_owned();
    let signer_id = signed_info
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "SignerID")
        .and_then(|node| node.text())
        .map(str::trim)
        .map(str::to_owned);
    let sign_time = signed_info
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "SignTime")
        .and_then(|node| node.text())
        .map(str::trim)
        .map(str::to_owned);
    let mut signed_scopes = Vec::new();
    for node in signed_info
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Reference")
    {
        if let Some(loc) = node.attribute("FileRef") {
            signed_scopes.push(loc.to_owned());
        }
    }
    Some(OfdSignedInfo {
        digest_method,
        digest_value,
        signer_id,
        sign_time,
        signed_scopes,
    })
}

fn read_part_bytes(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Vec<u8>, OfdError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    Ok(bytes)
}

fn read_part(archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, OfdError> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(OfdError::MissingPart(name.to_owned()));
        }
        Err(error) => return Err(OfdError::Zip(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    String::from_utf8(bytes).map_err(|error| OfdError::Encoding(error.to_string()))
}

fn attr_local(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_owned())
}

fn resolve_path(base_dir: &str, href: &str) -> String {
    let raw = if href.starts_with('/') {
        href.trim_start_matches('/').to_owned()
    } else if base_dir.is_empty() {
        href.to_owned()
    } else {
        format!("{base_dir}/{href}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for segment in raw.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn intern_font(resources: &mut Vec<ResourceRef>, name: &str) -> ResourceRef {
    if let Some(existing) = resources
        .iter()
        .find(|resource| resource.kind == ResourceKind::Font && resource.name == name)
    {
        return existing.clone();
    }
    let resource = ResourceRef {
        kind: ResourceKind::Font,
        name: name.to_owned(),
        ..Default::default()
    };
    resources.push(resource.clone());
    resource
}

fn parse_boundary(node: roxmltree::Node<'_, '_>) -> Option<Rect> {
    let boundary = attr_local(node, "Boundary")?;
    let values: Vec<f64> = boundary
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() < 4 || values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    Some(Rect::new(values[0], values[1], values[2], values[3]))
}

/// Converts OFD bytes into the document IR.
///
/// Each page content document becomes one A4 IR page. `TextObject` nodes
/// become text blocks with glyph runs (Font/Size attributes resolved to a
/// font resource), and `ImageObject` nodes become image blocks with a
/// resource reference. Page resizing, color, and path objects are not yet
/// converted.
pub fn ofd_to_ir(bytes: &[u8]) -> Result<IrDocument, OfdError> {
    let package = OfdPackage::parse(bytes)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    let mut resources = Vec::new();
    let mut pages = Vec::new();
    for page_ref in &package.pages {
        let content_xml = read_part(&mut archive, &page_ref.content_path)?;
        let content = roxmltree::Document::parse(&content_xml)
            .map_err(|error| OfdError::Xml(error.to_string()))?;
        let mut blocks = Vec::new();
        let mut cursor_y = 0.0;
        for node in content.descendants().filter(|node| node.is_element()) {
            match node.tag_name().name() {
                "TextObject" => {
                    let text = node
                        .descendants()
                        .filter(|descendant| {
                            descendant.is_element() && descendant.tag_name().name() == "TextCode"
                        })
                        .filter_map(|code| code.text())
                        .collect::<String>();
                    if text.is_empty() {
                        continue;
                    }
                    let font_size = attr_local(node, "Size")
                        .and_then(|value| value.parse::<f64>().ok())
                        .filter(|value| value.is_finite() && *value > 0.0)
                        .unwrap_or(12.0);
                    let bbox = parse_boundary(node).unwrap_or_else(|| {
                        let width = font_size * 0.5 * text.chars().count() as f64;
                        let rect = Rect::new(0.0, cursor_y, width, font_size);
                        cursor_y += font_size * 1.2;
                        rect
                    });
                    let font_name = attr_local(node, "Font")
                        .map(|font_id| {
                            package
                                .fonts
                                .iter()
                                .find(|font| font.id == font_id)
                                .and_then(|font| font.name.clone())
                                .unwrap_or_else(|| format!("Font{font_id}"))
                        })
                        .map(|name| intern_font(&mut resources, &name));
                    let advance = bbox.width / text.chars().count().max(1) as f64;
                    let glyphs = text
                        .chars()
                        .enumerate()
                        .map(|(index, character)| Glyph {
                            bbox: Rect::new(
                                bbox.x + index as f64 * advance,
                                bbox.y,
                                advance,
                                bbox.height,
                            ),
                            origin: Point {
                                x: bbox.x + index as f64 * advance,
                                y: bbox.y + bbox.height * 0.8,
                            },
                            character,
                            advance,
                            resource: font_name.clone(),
                        })
                        .collect();
                    blocks.push(Block {
                        bbox,
                        kind: BlockKind::Text(text.clone()),
                        lines: vec![Line {
                            bbox,
                            baseline: bbox.y + bbox.height * 0.8,
                            glyphs,
                            text,
                            style: Style {
                                font: font_name,
                                font_size,
                                color: attr_local(node, "FillColor")
                                    .as_deref()
                                    .and_then(parse_rgb_color)
                                    .unwrap_or_default(),
                                ..Style::default()
                            },
                        }],
                        reading_order: blocks.len() as u32,
                    });
                }
                "ImageObject" => {
                    let bbox = parse_boundary(node).unwrap_or_default();
                    let resource = attr_local(node, "ResourceID").map(|id| {
                        if let Some(existing) = resources.iter().find(|resource: &&ResourceRef| {
                            resource.kind == ResourceKind::Image && resource.name == id
                        }) {
                            return existing.clone();
                        }
                        let resource = ResourceRef {
                            kind: ResourceKind::Image,
                            bytes: package
                                .images
                                .get(&id)
                                .map(|data| data.to_vec())
                                .unwrap_or_default(),
                            name: id,
                        };
                        resources.push(resource.clone());
                        resource
                    });
                    blocks.push(Block {
                        bbox,
                        kind: BlockKind::Image {
                            resource,
                            alt: None,
                        },
                        lines: Vec::new(),
                        reading_order: blocks.len() as u32,
                    });
                }
                _ => {}
            }
        }
        let reading_order = (0..blocks.len() as u32).collect();
        pages.push(Page {
            width: package.page_width,
            height: package.page_height,
            blocks,
            reading_order,
        });
    }
    Ok(IrDocument {
        pages,
        resources,
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Ofd,
        losses: pagella_ir::source::ConversionLoss::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn ofd_archive() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("OFD.xml", options).expect("start ofd");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016" Version="1.0"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>"#,
                )
                .expect("write ofd");
            writer
                .start_file("Doc_0/Document.xml", options)
                .expect("start document");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><ofd:Document xmlns:ofd="http://www.ofdspec.org/2016"><ofd:CommonData><ofd:PageArea><ofd:PhysicalBox>0 0 210 297</ofd:PhysicalBox></ofd:PageArea><ofd:PageCount>1</ofd:PageCount></ofd:CommonData><ofd:Pages><ofd:Page ID="1" BaseLoc="Pages/Page_0/Content.xml"/></ofd:Pages><ofd:Resources><ofd:Fonts><ofd:Font ID="1" FontName="SimSun"/></ofd:Fonts><ofd:MultiMedias><ofd:MultiMedia ID="4" Type="Image" Format="PNG" BaseLoc="Res/pic.png"/></ofd:MultiMedias></ofd:Resources><ofd:Signatures><ofd:Signature ID="5" BaseLoc="Signs/Sign_0/Signature.xml"/></ofd:Signatures></ofd:Document>"#,
                )
                .expect("write document");
            writer
                .start_file("Doc_0/Pages/Page_0/Content.xml", options)
                .expect("start content");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><ofd:Page xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Content><ofd:Layer><ofd:TextObject ID="2" Boundary="10 20 60 12" Font="1" Size="12" FillColor="255 0 0"><ofd:TextCode X="10" Y="32">Hello</ofd:TextCode></ofd:TextObject><ofd:ImageObject ID="3" Boundary="80 20 40 30" ResourceID="4"/></ofd:Layer></ofd:Content></ofd:Page>"#,
                )
                .expect("write content");
            writer
                .start_file("Doc_0/Res/pic.png", options)
                .expect("start image");
            writer.write_all(b"PNGDATA").expect("write image");
            writer
                .start_file("Doc_0/Signs/Sign_0/Signature.xml", options)
                .expect("start signature");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><ofd:Signature xmlns:ofd="http://www.ofdspec.org/2016"><ofd:SignedInfo/></ofd:Signature>"#,
                )
                .expect("write signature");
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_ofd_package_pages_fonts_and_signatures() {
        let bytes = ofd_archive();
        let package = OfdPackage::parse(&bytes).expect("parse ofd");
        assert_eq!(package.doc_root, "Doc_0/Document.xml");
        assert_eq!(package.pages.len(), 1);
        assert_eq!(
            package.pages[0].content_path,
            "Doc_0/Pages/Page_0/Content.xml"
        );
        assert_eq!(package.fonts.len(), 1);
        assert_eq!(package.fonts[0].id, "1");
        assert_eq!(package.fonts[0].name.as_deref(), Some("SimSun"));
        assert_eq!(
            package.images.get("4").map(Vec::as_slice),
            Some(b"PNGDATA".as_slice())
        );
        assert_eq!(package.signatures.len(), 1);
        assert_eq!(package.signatures[0].id, "5");
        assert_eq!(
            package.signatures[0].path,
            "Doc_0/Signs/Sign_0/Signature.xml"
        );
    }

    #[test]
    fn converts_ofd_text_and_image_objects_to_ir() {
        let bytes = ofd_archive();
        let ir = ofd_to_ir(&bytes).expect("convert ofd");
        assert_eq!(ir.pages.len(), 1);
        assert!((ir.pages[0].width - 595.2756).abs() < 0.01);
        assert!((ir.pages[0].height - 841.8898).abs() < 0.01);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        let text = &ir.pages[0].blocks[0];
        assert_eq!(text.kind, BlockKind::Text("Hello".to_owned()));
        assert_eq!(text.bbox, Rect::new(10.0, 20.0, 60.0, 12.0));
        assert_eq!(text.lines[0].glyphs.len(), 5);
        assert_eq!(
            text.lines[0].style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "SimSun".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(text.lines[0].style.color.red, 1.0);
        assert_eq!(text.lines[0].style.color.green, 0.0);
        assert_eq!(text.lines[0].style.color.blue, 0.0);
        match &ir.pages[0].blocks[1].kind {
            BlockKind::Image { resource, .. } => {
                assert_eq!(
                    resource,
                    &Some(ResourceRef {
                        kind: ResourceKind::Image,
                        name: "4".to_owned(),
                        bytes: b"PNGDATA".to_vec(),
                    })
                );
            }
            other => panic!("expected image block, got {other:?}"),
        }
        assert_eq!(ir.resources.len(), 2);
    }
}

/// One OFD 1.1 compliance finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfdComplianceIssue {
    /// Stable issue code.
    pub code: String,
    /// Human-readable description.
    pub message: String,
}

/// Validates an OFD package against OFD 1.1 structural requirements.
pub fn validate_ofd11(bytes: &[u8]) -> Vec<OfdComplianceIssue> {
    let mut issues = Vec::new();
    match OfdPackage::parse(bytes) {
        Ok(package) => {
            if package.pages.is_empty() {
                issues.push(OfdComplianceIssue {
                    code: "ofd11.pages".to_owned(),
                    message: "document declares no pages".to_owned(),
                });
            }
            if package.ofd_xml.trim().is_empty() {
                issues.push(OfdComplianceIssue {
                    code: "ofd11.ofd_xml".to_owned(),
                    message: "OFD.xml is empty".to_owned(),
                });
            }
            if package.document_xml.trim().is_empty() {
                issues.push(OfdComplianceIssue {
                    code: "ofd11.document_xml".to_owned(),
                    message: "Document.xml is empty".to_owned(),
                });
            }
        }
        Err(error) => issues.push(OfdComplianceIssue {
            code: "ofd11.package".to_owned(),
            message: error.to_string(),
        }),
    }
    issues
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b[1] & 0x0F) << 2) | (b[2] >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b[2] & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn hex_encode(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// Adds an SM2 signature entry to an OFD package.
///
/// The digest is SM3 over the referenced `Document.xml` bytes and the
/// signature (`SignedValue.dat`) is the SM2 signature of that digest.
pub fn sign_ofd(
    bytes: &[u8],
    cert_der: &[u8],
    secret: &[u8; 32],
    sign_time: &str,
) -> Result<Vec<u8>, OfdError> {
    use std::io::Write as _;
    let key = pagella_gm::KeyPair::from_secret(secret)
        .map_err(|error| OfdError::Signing(error.to_string()))?;
    let package = OfdPackage::parse(bytes)?;
    let doc_root = package.doc_root.clone();

    // Insert the Signature reference into Document.xml if it isn't there yet.
    let mut document_xml = package.document_xml.clone();
    if !document_xml.contains("Sign_0/Signature.xml") {
        let signature_ref = r#"<ofd:Signature ID="100" BaseLoc="Signs/Sign_0/Signature.xml"/>"#;
        if let Some(pos) = document_xml.rfind("</ofd:Document>") {
            document_xml.insert_str(pos, signature_ref);
        } else {
            return Err(OfdError::Xml(
                "Document.xml has no closing </ofd:Document>".to_owned(),
            ));
        }
    }
    let digest = pagella_gm::sm3(document_xml.as_bytes());
    let signature = pagella_gm::sign(&key, &digest, pagella_gm::DEFAULT_ID)
        .map_err(|error| OfdError::Signing(error.to_string()))?;

    let digest_hex = hex_encode(&digest);
    let signature_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:Signature xmlns:ofd="http://www.ofdspec.org/2016">
  <ofd:SignedInfo>
    <ofd:DigestMethod Algorithm="SM3"/>
    <ofd:DigestValue>{digest_hex}</ofd:DigestValue>
    <ofd:SignerID>pagella</ofd:SignerID>
    <ofd:SignTime>{sign_time}</ofd:SignTime>
    <ofd:References><ofd:Reference FileRef="Document.xml"/></ofd:References>
  </ofd:SignedInfo>
  <ofd:Seal BaseLoc="Signs/Sign_0/Seal.esl"/>
  <ofd:SignedValue BaseLoc="Signs/Sign_0/SignedValue.dat"/>
</ofd:Signature>"#
    );
    let seal_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:Seal xmlns:ofd="http://www.ofdspec.org/2016"><Cert>{}</Cert></ofd:Seal>"#,
        base64_encode(cert_der)
    );

    let doc_dir = doc_root
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned())
        .unwrap_or_default();
    let prefix = |name: &str| -> String {
        if doc_dir.is_empty() {
            name.to_owned()
        } else {
            format!("{doc_dir}/{name}")
        }
    };

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    let mut output = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(Cursor::new(&mut output));
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            let name = entry.name().to_owned();
            let mut data = Vec::new();
            entry
                .read_to_end(&mut data)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            let options = if name == "OFD.xml" || name.ends_with(".xml") {
                deflated
            } else {
                stored
            };
            writer
                .start_file(name.clone(), options)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            if name == doc_root {
                writer
                    .write_all(document_xml.as_bytes())
                    .map_err(|error| OfdError::Zip(error.to_string()))?;
            } else {
                writer
                    .write_all(&data)
                    .map_err(|error| OfdError::Zip(error.to_string()))?;
            }
        }
        for (name, data) in [
            (
                prefix("Signs/Sign_0/Signature.xml"),
                signature_xml.into_bytes(),
            ),
            (prefix("Signs/Sign_0/Seal.esl"), seal_xml.into_bytes()),
            (prefix("Signs/Sign_0/SignedValue.dat"), signature.to_vec()),
        ] {
            writer
                .start_file(name, deflated)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            writer
                .write_all(&data)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
        }
        writer
            .finish()
            .map_err(|error| OfdError::Zip(error.to_string()))?;
    }
    Ok(output)
}

/// Adds a cross-page seam seal (骑缝章) SM2 signature over Document.xml and all
/// page content streams.
///
/// The digest is SM3 over the concatenation of `Document.xml` followed by each
/// page content file in page order; the signature is recorded in
/// `Signs/Sign_1/Signature.xml` with a `<ofd:Seam>` marker carrying the page
/// count. Verification reuses [`OfdPackage::verify_signatures`].
pub fn sign_ofd_seam(
    bytes: &[u8],
    cert_der: &[u8],
    secret: &[u8; 32],
    sign_time: &str,
) -> Result<Vec<u8>, OfdError> {
    use std::io::Write as _;
    let key = pagella_gm::KeyPair::from_secret(secret)
        .map_err(|error| OfdError::Signing(error.to_string()))?;
    let package = OfdPackage::parse(bytes)?;
    let doc_root = package.doc_root.clone();
    let doc_dir = doc_root
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned())
        .unwrap_or_default();
    let prefix = |name: &str| -> String {
        if doc_dir.is_empty() {
            name.to_owned()
        } else {
            format!("{doc_dir}/{name}")
        }
    };
    let relative = |name: &str| -> String {
        if doc_dir.is_empty() {
            name.to_owned()
        } else {
            name.strip_prefix(&format!("{doc_dir}/"))
                .unwrap_or(name)
                .to_owned()
        }
    };

    // Page content paths relative to the document root directory.
    let page_scopes: Vec<String> = package
        .pages
        .iter()
        .map(|page| relative(&page.content_path))
        .collect();
    if page_scopes.is_empty() {
        return Err(OfdError::Xml(
            "OFD package has no pages to seam-seal".to_owned(),
        ));
    }

    // Insert the seam signature reference into Document.xml.
    let mut document_xml = package.document_xml.clone();
    if !document_xml.contains("Sign_1/Signature.xml") {
        let signature_ref = r#"<ofd:Signature ID="101" BaseLoc="Signs/Sign_1/Signature.xml"/>"#;
        if let Some(pos) = document_xml.rfind("</ofd:Document>") {
            document_xml.insert_str(pos, signature_ref);
        } else {
            return Err(OfdError::Xml(
                "Document.xml has no closing </ofd:Document>".to_owned(),
            ));
        }
    }

    // Concatenate Document.xml + each page content (page order) for SM3.
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    let mut scope_data = document_xml.as_bytes().to_vec();
    for page_path in &package.pages {
        match archive.by_name(&page_path.content_path) {
            Ok(mut entry) => {
                let mut data = Vec::new();
                entry
                    .read_to_end(&mut data)
                    .map_err(|error| OfdError::Zip(error.to_string()))?;
                scope_data.extend_from_slice(&data);
            }
            Err(zip::result::ZipError::FileNotFound) => {}
            Err(error) => return Err(OfdError::Zip(error.to_string())),
        }
    }
    let digest = pagella_gm::sm3(&scope_data);
    let signature = pagella_gm::sign(&key, &digest, pagella_gm::DEFAULT_ID)
        .map_err(|error| OfdError::Signing(error.to_string()))?;
    let digest_hex = hex_encode(&digest);

    let mut references = String::from(r#"<ofd:Reference FileRef="Document.xml"/>"#);
    for scope in &page_scopes {
        references.push_str(&format!(r#"<ofd:Reference FileRef="{scope}"/>"#));
    }
    let signature_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:Signature xmlns:ofd="http://www.ofdspec.org/2016">
  <ofd:SignedInfo>
    <ofd:DigestMethod Algorithm="SM3"/>
    <ofd:DigestValue>{digest_hex}</ofd:DigestValue>
    <ofd:SignerID>pagella-seam</ofd:SignerID>
    <ofd:SignTime>{sign_time}</ofd:SignTime>
    <ofd:Seam Pages="{pages}" Offset="0"/>
    <ofd:References>{references}</ofd:References>
  </ofd:SignedInfo>
  <ofd:Seal BaseLoc="Signs/Sign_1/Seal.esl"/>
  <ofd:SignedValue BaseLoc="Signs/Sign_1/SignedValue.dat"/>
</ofd:Signature>"#,
        pages = page_scopes.len()
    );
    let seal_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<ofd:Seal xmlns:ofd="http://www.ofdspec.org/2016"><Cert>{}</Cert></ofd:Seal>"#,
        base64_encode(cert_der)
    );

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| OfdError::Zip(error.to_string()))?;
    let mut output = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(Cursor::new(&mut output));
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            let name = entry.name().to_owned();
            let mut data = Vec::new();
            entry
                .read_to_end(&mut data)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            let options = if name == "OFD.xml" || name.ends_with(".xml") {
                deflated
            } else {
                stored
            };
            writer
                .start_file(name.clone(), options)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            if name == doc_root {
                writer
                    .write_all(document_xml.as_bytes())
                    .map_err(|error| OfdError::Zip(error.to_string()))?;
            } else {
                writer
                    .write_all(&data)
                    .map_err(|error| OfdError::Zip(error.to_string()))?;
            }
        }
        for (name, data) in [
            (
                prefix("Signs/Sign_1/Signature.xml"),
                signature_xml.into_bytes(),
            ),
            (prefix("Signs/Sign_1/Seal.esl"), seal_xml.into_bytes()),
            (prefix("Signs/Sign_1/SignedValue.dat"), signature.to_vec()),
        ] {
            writer
                .start_file(name, deflated)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            writer
                .write_all(&data)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
        }
        writer
            .finish()
            .map_err(|error| OfdError::Zip(error.to_string()))?;
    }
    Ok(output)
}

fn ofd_xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn pt_to_mm(value: f64) -> f64 {
    value * 25.4 / 72.0
}

/// Detects the `Format` attribute for an OFD `MultiMedia` entry from image
/// bytes. Returns `Some("PNG")` or `Some("JPEG")` for recognized magic
/// numbers; `None` for anything else (those resources are not embedded).
fn image_format(bytes: &[u8]) -> Option<&'static str> {
    const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.starts_with(PNG_SIGNATURE) {
        Some("PNG")
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some("JPEG")
    } else {
        None
    }
}

/// Sanitizes a resource name for use as a package file name under `Doc_0/Res/`.
///
/// Non-ASCII and path-separator characters are mapped to `_`, and the result
/// is guaranteed to be a single safe path segment.
fn safe_res_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_owned()
}

/// Writes an IR document to a minimal OFD package.
///
/// Produces `OFD.xml`, `Doc_0/Document.xml`, and one `Content.xml` per IR
/// page. Text blocks become `TextObject`/`TextCode` entries.
pub fn ir_to_ofd(document: &IrDocument) -> Result<Vec<u8>, OfdError> {
    use std::io::Write as _;

    let running = pagella_ir::docx_running_aux(document);
    let output_pages = pagella_ir::docx_output_pages(document);
    let total_pages = output_pages.len().max(1);

    // Collect embeddable image resources (PNG/JPEG, non-empty bytes),
    // deduplicated by resource name.
    let mut image_resources: Vec<(String, String, Vec<u8>)> = Vec::new();
    for resource in &document.resources {
        if resource.kind != ResourceKind::Image || resource.bytes.is_empty() {
            continue;
        }
        if image_format(&resource.bytes).is_none() {
            continue;
        };
        let file_name = safe_res_name(&resource.name);
        if file_name.is_empty() {
            continue;
        }
        if image_resources
            .iter()
            .any(|(name, _, _)| name == &resource.name)
        {
            continue;
        }
        image_resources.push((resource.name.clone(), file_name, resource.bytes.clone()));
    }

    // Maps a resource name to its OFD resource ID.
    let image_id = |name: &str| -> usize {
        100 + image_resources
            .iter()
            .position(|(resource_name, _, _)| resource_name == name)
            .unwrap_or(0)
    };

    let mut multimediad_xml = String::new();
    for (index, (_, file_name, bytes)) in image_resources.iter().enumerate() {
        let format = image_format(bytes).unwrap_or("PNG");
        multimediad_xml.push_str(&format!(
            "      <ofd:MultiMedia ID=\"{id}\" Type=\"Image\" Format=\"{format}\" BaseLoc=\"Res/{file_name}\"/>\n",
            id = 100 + index
        ));
    }

    let mut res_parts: Vec<(String, Vec<u8>)> = Vec::new();
    for (_, file_name, bytes) in &image_resources {
        res_parts.push((format!("Doc_0/Res/{file_name}"), bytes.clone()));
    }

    let mut page_parts: Vec<(String, String)> = Vec::new();
    let mut page_entries = String::new();
    for (index, output_page) in output_pages.iter().enumerate() {
        let page_number = index + 1;
        let page_width = output_page.width;
        let page_height = output_page.height;
        let mut text_objects = String::new();
        let mut image_objects = String::new();
        let mut next_id = 1usize;
        let header = running.headers.get(index).cloned().unwrap_or_default();
        if !header.trim().is_empty() {
            let text =
                pagella_ir::render_text_placeholders_for_page(&header, page_number, total_pages);
            let boundary = format!(
                "{:.2} {:.2} {:.2} {:.2}",
                pt_to_mm(36.0),
                pt_to_mm(16.0),
                pt_to_mm((page_width - 72.0).max(40.0)),
                pt_to_mm(16.0)
            );
            text_objects.push_str(&format!(
                "    <ofd:TextObject ID=\"{id}\" Boundary=\"{boundary}\" Font=\"1\" Size=\"10.00\"><ofd:TextCode X=\"{x:.2}\" Y=\"{y:.2}\">{escaped}</ofd:TextCode></ofd:TextObject>\n",
                id = next_id,
                x = pt_to_mm(36.0),
                y = pt_to_mm(16.0),
                escaped = ofd_xml_escape(&text),
            ));
            next_id += 1;
        }
        for source_index in &output_page.sources {
            let page = &document.pages[*source_index];
            for (block_index, block) in page.blocks.iter().enumerate() {
                if running
                    .skip_blocks
                    .contains(&(*source_index, block_index as u32))
                {
                    continue;
                }
                if let BlockKind::Image { resource, .. } = &block.kind {
                    if let Some(resource) = resource {
                        if image_format(&resource.bytes).is_some() {
                            let id = image_id(&resource.name);
                            let boundary = format!(
                                "{:.2} {:.2} {:.2} {:.2}",
                                pt_to_mm(block.bbox.x),
                                pt_to_mm(block.bbox.y),
                                pt_to_mm(block.bbox.width),
                                pt_to_mm(block.bbox.height)
                            );
                            image_objects.push_str(&format!(
                                "    <ofd:ImageObject ID=\"{id}\" Boundary=\"{boundary}\" ResourceID=\"{resource_id}\"/>\n",
                                id = next_id,
                                resource_id = id
                            ));
                            next_id += 1;
                        }
                    }
                    continue;
                }
                let text = match &block.kind {
                    BlockKind::Text(text) => text.clone(),
                    _ => block
                        .lines
                        .iter()
                        .map(|line| line.text.clone())
                        .collect::<Vec<_>>()
                        .join(" "),
                };
                let text = pagella_ir::render_text_placeholders_for_page_with_aux(
                    &text,
                    page_number,
                    total_pages,
                    &running,
                    index,
                );
                if text.trim().is_empty() {
                    continue;
                }
                let font_size = block
                    .lines
                    .first()
                    .map(|line| line.style.font_size)
                    .filter(|size| size.is_finite() && *size > 0.0)
                    .unwrap_or(12.0);
                let boundary = format!(
                    "{:.2} {:.2} {:.2} {:.2}",
                    pt_to_mm(block.bbox.x),
                    pt_to_mm(block.bbox.y),
                    pt_to_mm(block.bbox.width),
                    pt_to_mm(block.bbox.height)
                );
                text_objects.push_str(&format!(
                    "    <ofd:TextObject ID=\"{id}\" Boundary=\"{boundary}\" Font=\"1\" Size=\"{size:.2}\"><ofd:TextCode X=\"{x:.2}\" Y=\"{y:.2}\">{escaped}</ofd:TextCode></ofd:TextObject>\n",
                    id = next_id,
                    size = font_size,
                    x = pt_to_mm(block.bbox.x),
                    y = pt_to_mm(block.bbox.y),
                    escaped = ofd_xml_escape(&text),
                ));
                next_id += 1;
            }
        }
        if let Some(notes) = running.notes.get(index) {
            let mut note_y = (page_height - 52.0).max(0.0);
            for note in notes {
                let text =
                    pagella_ir::render_text_placeholders_for_page(note, page_number, total_pages);
                if text.trim().is_empty() {
                    continue;
                }
                let boundary = format!(
                    "{:.2} {:.2} {:.2} {:.2}",
                    pt_to_mm(36.0),
                    pt_to_mm(note_y),
                    pt_to_mm((page_width - 72.0).max(40.0)),
                    pt_to_mm(14.0)
                );
                text_objects.push_str(&format!(
                    "    <ofd:TextObject ID=\"{id}\" Boundary=\"{boundary}\" Font=\"1\" Size=\"9.00\"><ofd:TextCode X=\"{x:.2}\" Y=\"{y:.2}\">{escaped}</ofd:TextCode></ofd:TextObject>\n",
                    id = next_id,
                    x = pt_to_mm(36.0),
                    y = pt_to_mm(note_y),
                    escaped = ofd_xml_escape(&text),
                ));
                next_id += 1;
                note_y = (note_y - 12.0).max(0.0);
            }
        }
        let footer = running.footers.get(index).cloned().unwrap_or_default();
        if !footer.trim().is_empty() {
            let text =
                pagella_ir::render_text_placeholders_for_page(&footer, page_number, total_pages);
            let y = (page_height - 32.0).max(0.0);
            let boundary = format!(
                "{:.2} {:.2} {:.2} {:.2}",
                pt_to_mm(36.0),
                pt_to_mm(y),
                pt_to_mm((page_width - 72.0).max(40.0)),
                pt_to_mm(16.0)
            );
            text_objects.push_str(&format!(
                "    <ofd:TextObject ID=\"{id}\" Boundary=\"{boundary}\" Font=\"1\" Size=\"10.00\"><ofd:TextCode X=\"{x:.2}\" Y=\"{y:.2}\">{escaped}</ofd:TextCode></ofd:TextObject>\n",
                id = next_id,
                x = pt_to_mm(36.0),
                y = pt_to_mm(y),
                escaped = ofd_xml_escape(&text),
            ));
        }
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ofd:Page xmlns:ofd=\"http://www.ofdspec.org/2016\">\n<ofd:Content><ofd:Layer>\n{text_objects}{image_objects}</ofd:Layer></ofd:Content>\n</ofd:Page>"
        );
        page_parts.push((format!("Doc_0/Pages/Page_{index}/Content.xml"), content));
        page_entries.push_str(&format!(
            "      <ofd:Page ID=\"{id}\" BaseLoc=\"Pages/Page_{index}/Content.xml\"/>\n",
            id = index + 1
        ));
    }
    let first_page = output_pages.first();
    let width_mm = first_page.map(|page| pt_to_mm(page.width)).unwrap_or(210.0);
    let height_mm = first_page
        .map(|page| pt_to_mm(page.height))
        .unwrap_or(297.0);
    let resources_xml = if multimediad_xml.is_empty() {
        String::new()
    } else {
        format!(
            "  <ofd:Resources>\n    <ofd:MultiMedias>\n{multimediad_xml}    </ofd:MultiMedias>\n  </ofd:Resources>\n"
        )
    };
    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ofd:Document xmlns:ofd=\"http://www.ofdspec.org/2016\">\n  <ofd:CommonData>\n    <ofd:PageArea>\n      <ofd:PhysicalBox>0 0 {width_mm:.2} {height_mm:.2}</ofd:PhysicalBox>\n    </ofd:PageArea>\n    <ofd:Font ID=\"1\" FontName=\"SimSun\"/>\n  </ofd:CommonData>\n  <ofd:Pages>\n{page_entries}  </ofd:Pages>\n{resources_xml}</ofd:Document>"
    );
    let ofd_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ofd:OFD xmlns:ofd=\"http://www.ofdspec.org/2016\" Version=\"1.1\">\n  <ofd:DocBody>\n    <ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot>\n  </ofd:DocBody>\n</ofd:OFD>";

    let mut buffer = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut buffer));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("OFD.xml", stored)
            .map_err(|error| OfdError::Zip(error.to_string()))?;
        zip.write_all(ofd_xml.as_bytes())
            .map_err(|error| OfdError::Zip(error.to_string()))?;
        zip.start_file("Doc_0/Document.xml", deflated)
            .map_err(|error| OfdError::Zip(error.to_string()))?;
        zip.write_all(document_xml.as_bytes())
            .map_err(|error| OfdError::Zip(error.to_string()))?;
        for (name, content) in &page_parts {
            zip.start_file(name.as_str(), deflated)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|error| OfdError::Zip(error.to_string()))?;
        }
        for (name, data) in &res_parts {
            zip.start_file(name.as_str(), stored)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
            zip.write_all(data)
                .map_err(|error| OfdError::Zip(error.to_string()))?;
        }
        zip.finish()
            .map_err(|error| OfdError::Zip(error.to_string()))?;
    }
    Ok(buffer)
}

/// OFD writer module.
pub mod doc_writer {
    use pagella_ir::{Document as IrDocument, source::SourceFormat, spec::DocWriter};
    /// OFD writer (minimal OFD 1.1 package).
    pub struct OfdWriter;
    impl DocWriter for OfdWriter {
        fn format() -> SourceFormat {
            SourceFormat::Ofd
        }
        fn write(document: &IrDocument) -> Result<Vec<u8>, pagella_ir::IrError> {
            crate::ir_to_ofd(document)
                .map_err(|error| pagella_ir::IrError::Other(error.to_string()))
        }
    }
}

#[cfg(test)]
mod writer_tests {
    use super::*;

    fn sample_ir() -> pagella_ir::Document {
        pagella_ir::Document {
            pages: vec![pagella_ir::Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![pagella_ir::Block {
                    bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 20.0),
                    kind: pagella_ir::BlockKind::Text("OFD 写入测试".to_owned()),
                    lines: vec![pagella_ir::Line {
                        bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 20.0),
                        baseline: 88.0,
                        glyphs: Vec::new(),
                        text: "OFD 写入测试".to_owned(),
                        style: pagella_ir::Style::default(),
                    }],
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Ofd,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_image_resource_into_ofd_package_and_reads_back() {
        // 1x1 PNG (signature + IHDR + IEND, all deflate-friendly).
        let png_1x1 = build_png_1x1();
        let document = image_sample_ir(&png_1x1);
        let bytes = ir_to_ofd(&document).expect("write ofd");

        // The package ZIP must carry the raw image under Doc_0/Res/.
        fn zip_entry(bytes: &[u8], name: &str) -> Vec<u8> {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip open");
            let mut entry = archive
                .by_name(name)
                .unwrap_or_else(|_| panic!("entry {name} missing in zip"));
            let mut data = Vec::new();
            entry.read_to_end(&mut data).expect("read entry");
            data
        }
        let data = {
            let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).expect("zip open");
            let found = (0..archive.len()).find(|i| {
                archive
                    .by_index(*i)
                    .map(|e| e.name() == "Doc_0/Res/img1.png")
                    .unwrap_or(false)
            });
            match found {
                Some(index) => {
                    let mut entry = archive.by_index(index).expect("entry");
                    let mut data = Vec::new();
                    entry.read_to_end(&mut data).expect("read entry");
                    data
                }
                None => {
                    let mut names: Vec<String> = Vec::new();
                    for index in 0..archive.len() {
                        let entry = archive.by_index(index).expect("entry");
                        names.push(entry.name().to_owned());
                    }
                    panic!("Doc_0/Res/img1.png missing; zip entries: {names:?}")
                }
            }
        };
        assert_eq!(data, png_1x1, "image bytes must roundtrip byte-for-byte");

        // Document.xml must declare a MultiMedia entry (PNG format).
        fn has_substring(haystack: &[u8], needle: &[u8]) -> bool {
            haystack
                .windows(needle.len())
                .any(|window| window == needle)
        }
        let document_xml = zip_entry(&bytes, "Doc_0/Document.xml");
        assert!(
            has_substring(&document_xml, b"<ofd:MultiMedia"),
            "Document.xml must declare <ofd:MultiMedia> for image resources: {document_xml:?}"
        );
        assert!(
            has_substring(&document_xml, b"Format=\"PNG\""),
            "MultiMedia must carry Format=PNG: {document_xml:?}"
        );
        assert!(
            has_substring(&document_xml, b"BaseLoc=\"Res/img1.png\""),
            "MultiMedia BaseLoc must point at Res/img1.png: {document_xml:?}"
        );

        // Page content must reference the resource through an ImageObject.
        let content = zip_entry(&bytes, "Doc_0/Pages/Page_0/Content.xml");
        assert!(
            has_substring(&content, b"<ofd:ImageObject"),
            "page content must contain <ofd:ImageObject>: {content:?}"
        );
        assert!(
            has_substring(&content, b"<ofd:Layer>"),
            "page content must wrap objects in <ofd:Layer>: {content:?}"
        );

        // Read back through ofd_to_ir: the image block must survive with its bytes.
        let back = ofd_to_ir(&bytes).expect("read ofd");
        assert_eq!(back.pages.len(), 1);
        let image_blocks: Vec<_> = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                pagella_ir::BlockKind::Image { resource, .. } => resource.clone(),
                _ => None,
            })
            .collect();
        assert_eq!(image_blocks.len(), 1, "image block lost on OFD roundtrip");
        let resource = &image_blocks[0];
        assert_eq!(resource.kind, pagella_ir::ResourceKind::Image);
        assert_eq!(
            resource.bytes, png_1x1,
            "image bytes must survive OFD roundtrip"
        );
        // Boundary roundtrip: input bbox 72pt → 25.4mm wide (x=72, y=72, w=200, h=20 pt).
        let rect = &back.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(&block.kind, pagella_ir::BlockKind::Image { .. }))
            .unwrap()
            .bbox;
        let expect = pagella_ir::Rect::new(25.4, 35.28, 70.56, 7.06);
        assert!(
            (rect.x - expect.x).abs() < 0.1
                && (rect.y - expect.y).abs() < 0.1
                && (rect.width - expect.width).abs() < 0.1
                && (rect.height - expect.height).abs() < 0.1,
            "image bbox must roundtrip in mm, got {rect:?}"
        );
    }

    fn build_png_1x1() -> Vec<u8> {
        let mut data = vec![
            0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', // signature
            0x00, 0x00, 0x00, 0x0D, // IHDR length
            b'I', b'H', b'D', b'R', 0x00, 0x00, 0x00, 0x01, // width = 1
            0x00, 0x00, 0x00, 0x01, // height = 1
            0x08, 0x02, 0x00, 0x00, 0x00, // 8-bit RGB, no interlace
            0x90, 0x77, 0x53, 0xDE, // (valid CRC for these fields)
            0x00, 0x00, 0x00, 0x04, // IDAT length
            b'I', b'D', b'A', b'T', 0x01, 0x00, 0x00,
            0xFF, // 1-byte filter + 3-byte deflate (0xff.. valid)
            0xFF, b'A', 0xA2, 0x30, 0x00, 0x00, 0x00, 0x00, // IEND length
            b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
        ];
        data.shrink_to_fit();
        data
    }

    fn image_sample_ir(png: &[u8]) -> pagella_ir::Document {
        let resource = pagella_ir::ResourceRef {
            kind: pagella_ir::ResourceKind::Image,
            name: "img1.png".to_owned(),
            bytes: png.to_vec(),
        };
        pagella_ir::Document {
            pages: vec![pagella_ir::Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    pagella_ir::Block {
                        bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 20.0),
                        kind: pagella_ir::BlockKind::Text("含图测试".to_owned()),
                        lines: vec![pagella_ir::Line {
                            bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 20.0),
                            baseline: 88.0,
                            glyphs: Vec::new(),
                            text: "含图测试".to_owned(),
                            style: pagella_ir::Style::default(),
                        }],
                        reading_order: 0,
                    },
                    pagella_ir::Block {
                        bbox: pagella_ir::Rect::new(72.0, 100.0, 200.0, 20.0),
                        kind: pagella_ir::BlockKind::Image {
                            resource: Some(resource.clone()),
                            alt: None,
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                ],
                reading_order: vec![0, 1],
            }],
            resources: vec![resource],
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Ofd,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_ofd_and_reads_back() {
        let document = sample_ir();
        let bytes = ir_to_ofd(&document).expect("write ofd");
        let package = OfdPackage::parse(&bytes).expect("parse ofd");
        assert_eq!(package.pages.len(), 1);
        assert!(!package.fonts.is_empty());
        let back = ofd_to_ir(&bytes).expect("read ofd");
        let texts: Vec<String> = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                pagella_ir::BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("OFD 写入测试")),
            "{texts:?}"
        );
        assert!(validate_ofd11(&bytes).is_empty());
    }
}

#[cfg(test)]
mod signing_tests {
    use super::*;

    fn sample_ir() -> pagella_ir::Document {
        pagella_ir::Document {
            pages: vec![pagella_ir::Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![pagella_ir::Block {
                    bbox: pagella_ir::Rect::new(72.0, 72.0, 200.0, 20.0),
                    kind: pagella_ir::BlockKind::Text("OFD 签章测试".to_owned()),
                    lines: vec![],
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Ofd,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    fn rewrite_zip_entry(bytes: &[u8], name: &str, new_data: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
        let mut pkg = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut pkg));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).expect("entry");
                let entry_name = entry.name().to_owned();
                let mut data = Vec::new();
                entry.read_to_end(&mut data).expect("read");
                writer
                    .start_file(entry_name.clone(), options)
                    .expect("start");
                if entry_name == name {
                    writer.write_all(new_data).expect("write");
                } else {
                    writer.write_all(&data).expect("write");
                }
            }
            writer.finish().expect("finish");
        }
        pkg
    }

    #[test]
    fn signs_ofd_and_verifies() {
        let bytes = ir_to_ofd(&sample_ir()).expect("ofd");
        let secret = [7u8; 32];
        let key = pagella_gm::KeyPair::from_secret(&secret).expect("key");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "pagella").expect("cert");
        let signed = sign_ofd(&bytes, &cert, &secret, "2026-12-26T00:00:00Z").expect("sign");
        let package = OfdPackage::parse(&signed).expect("parse signed");
        let statuses = package.verify_signatures();
        assert_eq!(statuses.len(), 1, "{statuses:?}");
        assert_eq!(statuses[0].1, OfdSignatureStatus::Valid, "{statuses:?}");
    }

    #[test]
    fn detects_tampered_document() {
        let bytes = ir_to_ofd(&sample_ir()).expect("ofd");
        let secret = [7u8; 32];
        let key = pagella_gm::KeyPair::from_secret(&secret).expect("key");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "pagella").expect("cert");
        let signed = sign_ofd(&bytes, &cert, &secret, "2026-12-26T00:00:00Z").expect("sign");
        let package = OfdPackage::parse(&signed).expect("parse");
        let tampered_document = format!("{} ", package.document_xml);
        let tampered =
            rewrite_zip_entry(&signed, "Doc_0/Document.xml", tampered_document.as_bytes());
        let package = OfdPackage::parse(&tampered).expect("parse tampered");
        let statuses = package.verify_signatures();
        assert_eq!(
            statuses[0].1,
            OfdSignatureStatus::DigestMismatch,
            "{statuses:?}"
        );
    }
    #[test]
    fn seam_seal_signs_all_pages_and_detects_tamper() {
        // Two-page document.
        let mut document = sample_ir();
        let second = document.pages[0].clone();
        document.pages.push(second);
        let bytes = ir_to_ofd(&document).expect("ofd");
        let secret = [9u8; 32];
        let key = pagella_gm::KeyPair::from_secret(&secret).expect("key");
        let cert = pagella_gm::self_signed_certificate(&key, 1, "pagella").expect("cert");
        let signed = sign_ofd_seam(&bytes, &cert, &secret, "2026-12-28T00:00:00Z").expect("seam");
        let package = OfdPackage::parse(&signed).expect("parse seam");
        let statuses = package.verify_signatures();
        assert_eq!(statuses.len(), 1, "{statuses:?}");
        assert_eq!(statuses[0].1, OfdSignatureStatus::Valid, "{statuses:?}");
        assert!(
            package.signatures[0].xml.contains("ofd:Seam"),
            "seam marker missing"
        );

        // Tampering with the second page content must break the seam digest.
        let second_page = package.pages[1].content_path.clone();
        let tampered_page = rewrite_zip_entry(
            &signed,
            &second_page,
            b"<ofd:Page xmlns:ofd=\"http://www.ofdspec.org/2016\"/>" as &[u8],
        );
        let tampered = OfdPackage::parse(&tampered_page).expect("parse tampered");
        let statuses = tampered.verify_signatures();
        assert_eq!(
            statuses[0].1,
            OfdSignatureStatus::DigestMismatch,
            "{statuses:?}"
        );
    }
}

#[cfg(test)]
mod ofd_coverage_tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn error_display_and_debug() {
        let cases: Vec<(OfdError, &str)> = vec![
            (OfdError::Zip("bad".into()), "OFD zip error: bad"),
            (
                OfdError::MissingPart("x".into()),
                "OFD package is missing required part: x",
            ),
            (
                OfdError::Encoding("e".into()),
                "OFD text part is not UTF-8: e",
            ),
            (OfdError::Xml("x".into()), "OFD XML error: x"),
            (OfdError::MissingDocRoot, "OFD.xml has no DocRoot"),
            (OfdError::Signing("s".into()), "OFD signing error: s"),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), *expected);
            assert!(!format!("{error:?}").is_empty());
        }
    }

    #[test]
    fn error_is_std_error() {
        use std::error::Error;
        let error = OfdError::Zip("z".into());
        let boxed: Box<dyn Error> = Box::new(error);
        assert!(boxed.to_string().contains("z"));
        assert!(boxed.source().is_none());
    }

    #[test]
    fn parse_rejects_non_zip_bytes() {
        let result = OfdPackage::parse(b"not a zip at all");
        assert!(matches!(result, Err(OfdError::Zip(_))));
    }

    #[test]
    fn parse_rejects_missing_ofd_xml() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("Doc_0/Document.xml", options)
                .expect("start");
            writer
                .write_all(b"<?xml version=\"1.0\"?><ofd:Document/>")
                .expect("write");
            writer.finish().expect("finish");
        }
        let bytes = cursor.into_inner();
        let result = OfdPackage::parse(&bytes);
        assert!(matches!(result, Err(OfdError::MissingPart(part)) if part == "OFD.xml"));
    }

    #[test]
    fn parse_rejects_missing_doc_root() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("OFD.xml", options).expect("start");
            writer
                .write_all(
                    b"<?xml version=\"1.0\"?><ofd:OFD xmlns:ofd=\"http://www.ofdspec.org/2016\"/>",
                )
                .expect("write");
            writer.finish().expect("finish");
        }
        let bytes = cursor.into_inner();
        assert!(matches!(
            OfdPackage::parse(&bytes),
            Err(OfdError::MissingDocRoot)
        ));
    }

    #[test]
    fn parse_rejects_missing_document_part() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("OFD.xml", options).expect("start");
            writer
                .write_all(
                    b"<?xml version=\"1.0\"?><ofd:OFD xmlns:ofd=\"http://www.ofdspec.org/2016\"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>",
                )
                .expect("write");
            writer.finish().expect("finish");
        }
        let bytes = cursor.into_inner();
        let result = OfdPackage::parse(&bytes);
        assert!(matches!(result, Err(OfdError::MissingPart(part)) if part == "Doc_0/Document.xml"));
    }

    #[test]
    fn parse_rejects_non_utf8_part() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("OFD.xml", options).expect("start");
            let mut data = b"<?xml version=\"1.0\"?><ofd:OFD xmlns:ofd=\"http://www.ofdspec.org/2016\"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>".to_vec();
            data.extend_from_slice(&[0xFF, 0xFE]);
            writer.write_all(&data).expect("write");
            writer.finish().expect("finish");
        }
        let bytes = cursor.into_inner();
        assert!(matches!(
            OfdPackage::parse(&bytes),
            Err(OfdError::Encoding(_))
        ));
    }

    #[test]
    fn validate_flags_malformed_package() {
        let issues = validate_ofd11(b"garbage");
        assert!(issues.iter().any(|issue| issue.code == "ofd11.package"));
    }
}
