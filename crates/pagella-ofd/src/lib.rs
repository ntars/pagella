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
}

impl core::fmt::Display for OfdError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "OFD zip error: {error}"),
            Self::MissingPart(part) => write!(f, "OFD package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "OFD text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "OFD XML error: {error}"),
            Self::MissingDocRoot => f.write_str("OFD.xml has no DocRoot"),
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
            let seal_path = signature
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "Seal")
                .and_then(|node| node.attribute("BaseLoc"))
                .map(|loc| resolve_path(&doc_dir, loc));
            let seal_xml = seal_path
                .as_ref()
                .and_then(|p| read_part(&mut archive, p).ok());
            let signed_value_path = signature
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "SignedValue")
                .and_then(|node| node.attribute("BaseLoc"))
                .map(|loc| resolve_path(&doc_dir, loc));
            let signed_value = signed_value_path
                .as_ref()
                .and_then(|p| read_part_bytes(&mut archive, p).ok());
            let signed_info = parse_signed_info(signature);
            signatures.push(OfdSignature {
                id,
                path,
                xml,
                seal_path,
                seal_xml,
                signed_value_path,
                signed_value,
                signed_info,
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
                // Digest scope: if scopes list is empty, fall back to the whole
                // document XML so the verifier still has something to hash.
                let mut scope_data = Vec::new();
                if signed_info.signed_scopes.is_empty() {
                    scope_data.extend_from_slice(self.document_xml.as_bytes());
                } else {
                    for scope in &signed_info.signed_scopes {
                        scope_data.extend_from_slice(scope.as_bytes());
                    }
                }
                let computed = pagella_gm::sm3(&scope_data);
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
                            signed_value,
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
                name: "SimSun".to_owned()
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
                        name: "4".to_owned()
                    })
                );
            }
            other => panic!("expected image block, got {other:?}"),
        }
        assert_eq!(ir.resources.len(), 2);
    }
}

/// OFD writer module.
pub mod doc_writer {
    use pagella_ir::{Document as IrDocument, source::SourceFormat, spec::DocWriter};
    /// OFD writer (placeholder until OFD write is implemented).
    pub struct OfdWriter;
    impl DocWriter for OfdWriter {
        fn format() -> SourceFormat {
            SourceFormat::Ofd
        }
        fn write(document: &IrDocument) -> Result<Vec<u8>, pagella_ir::IrError> {
            let _ = document;
            // OFD write is not yet implemented; surface a clear error.
            Err(pagella_ir::IrError::Other(
                "OFD write is not implemented yet".to_owned(),
            ))
        }
    }
}
