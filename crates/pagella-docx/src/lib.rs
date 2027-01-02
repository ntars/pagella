//! Pagella DOCX crate — WordprocessingML package reading and basic IR conversion.

#![forbid(unsafe_code)]

use pagella_ir::{
    Annotation, AnnotationKind, Block, BlockKind, Color, Document as IrDocument, FormulaNode,
    FormulaSource, Glyph, Line, Page, Point, Rect, ResourceKind, ResourceRef, Style,
};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

pub mod write;

/// Human-readable status of the DOCX crate.
pub const DOCX_STATUS: &str = "M3 in progress: ZIP package, styles inheritance, and paragraph IR";

/// Errors returned while reading a DOCX package or converting it to IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocxError {
    /// The ZIP container could not be opened or an entry failed to read.
    Zip(String),
    /// A required package part was missing.
    MissingPart(String),
    /// A text part was not valid UTF-8.
    Encoding(String),
    /// An XML part could not be parsed.
    Xml(String),
    /// The main document XML had no body element.
    MissingBody,
    /// A package part could not be written.
    Write(String),
    /// An invalid value was encountered.
    Invalid(String),
}

impl core::fmt::Display for DocxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "DOCX zip error: {error}"),
            Self::MissingPart(part) => write!(f, "DOCX package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "DOCX text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "DOCX XML error: {error}"),
            Self::MissingBody => f.write_str("DOCX document.xml has no w:body element"),
            Self::Write(error) => write!(f, "DOCX write error: {error}"),
            Self::Invalid(error) => write!(f, "DOCX invalid value: {error}"),
        }
    }
}

impl std::error::Error for DocxError {}

/// Warning produced while converting DOCX content into IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocxWarning {
    /// An unsupported direct element was skipped in `w:body` while preserving
    /// the surrounding document.
    UnknownBodyElement(String),
    /// An unsupported child element inside a `w:r` run was skipped.
    UnsupportedRunChild(String),
}

/// One auxiliary WordprocessingML part (header, footer, footnote, endnote, or comment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocxPart {
    /// Part path inside the ZIP package.
    pub name: String,
    /// Raw XML text of the part.
    pub xml: String,
}

/// The minimal OPC package parts needed by the DOCX reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocxPackage {
    /// `[Content_Types].xml` text.
    pub content_types: String,
    /// `_rels/.rels` relationship text.
    pub rels: String,
    /// `word/document.xml` main document text.
    pub document_xml: String,
    /// Optional `word/styles.xml` text.
    pub styles_xml: Option<String>,
    /// Optional `word/numbering.xml` text.
    pub numbering_xml: Option<String>,
    /// Optional `word/theme/theme1.xml` text.
    pub theme_xml: Option<String>,
    /// Optional `word/_rels/document.xml.rels` text.
    pub document_rels_xml: Option<String>,
    /// Header parts discovered under `word/header*.xml`.
    pub headers: Vec<DocxPart>,
    /// Footer parts discovered under `word/footer*.xml`.
    pub footers: Vec<DocxPart>,
    /// Footnote part (`word/footnotes.xml`) when present.
    pub footnotes: Option<DocxPart>,
    /// Endnote part (`word/endnotes.xml`) when present.
    pub endnotes: Option<DocxPart>,
    /// Comment part (`word/comments.xml`) when present.
    pub comments: Option<DocxPart>,
    /// Binary media parts keyed by package path (for example `word/media/pic.png`).
    pub media: HashMap<String, Vec<u8>>,
    /// Whether `word/settings.xml` enables `w:evenAndOddHeaders`.
    pub even_and_odd_headers: bool,
}

impl DocxPackage {
    /// Parses a DOCX package from ZIP bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, DocxError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| DocxError::Zip(error.to_string()))?;
        let content_types = read_part(&mut archive, "[Content_Types].xml")?;
        let rels = read_part(&mut archive, "_rels/.rels")?;
        let document_xml = read_part(&mut archive, "word/document.xml")?;
        let styles_xml = read_optional_part(&mut archive, "word/styles.xml")?;
        let numbering_xml = read_optional_part(&mut archive, "word/numbering.xml")?;
        let theme_xml = read_optional_part(&mut archive, "word/theme/theme1.xml")?;
        let document_rels_xml = read_optional_part(&mut archive, "word/_rels/document.xml.rels")?;
        let settings_xml = read_optional_part(&mut archive, "word/settings.xml")?;
        let even_and_odd_headers = settings_xml
            .as_deref()
            .is_some_and(|xml| xml.contains("evenAndOddHeaders"));
        let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        let mut headers = Vec::new();
        let mut footers = Vec::new();
        for name in &names {
            if name.starts_with("word/header") && name.ends_with(".xml") {
                headers.push(DocxPart {
                    name: name.clone(),
                    xml: read_part(&mut archive, name)?,
                });
            } else if name.starts_with("word/footer") && name.ends_with(".xml") {
                footers.push(DocxPart {
                    name: name.clone(),
                    xml: read_part(&mut archive, name)?,
                });
            }
        }
        headers.sort_by(|left, right| left.name.cmp(&right.name));
        footers.sort_by(|left, right| left.name.cmp(&right.name));
        let read_named_part = |archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str| {
            read_optional_part(archive, name)
        };
        let footnotes = read_named_part(&mut archive, "word/footnotes.xml")?.map(|xml| DocxPart {
            name: "word/footnotes.xml".to_owned(),
            xml,
        });
        let endnotes = read_named_part(&mut archive, "word/endnotes.xml")?.map(|xml| DocxPart {
            name: "word/endnotes.xml".to_owned(),
            xml,
        });
        let comments = read_named_part(&mut archive, "word/comments.xml")?.map(|xml| DocxPart {
            name: "word/comments.xml".to_owned(),
            xml,
        });
        let mut media = HashMap::new();
        for name in &names {
            if name.starts_with("word/media/") {
                media.insert(name.clone(), read_binary_part(&mut archive, name)?);
            }
        }
        Ok(Self {
            content_types,
            rels,
            document_xml,
            styles_xml,
            numbering_xml,
            theme_xml,
            document_rels_xml,
            headers,
            footers,
            footnotes,
            endnotes,
            comments,
            media,
            even_and_odd_headers,
        })
    }

    /// Extracts paragraph text from headers, footers, footnotes, endnotes, and comments.
    #[must_use]
    pub fn auxiliary_paragraphs(&self) -> Vec<(String, String)> {
        self.auxiliary_paragraphs_with_meta()
            .into_iter()
            .map(|paragraph| (paragraph.part, paragraph.text))
            .collect()
    }

    /// Extracts auxiliary paragraphs together with footnote/comment metadata.
    pub(crate) fn auxiliary_paragraphs_with_meta(&self) -> Vec<AuxParagraph> {
        let mut losses = Vec::new();
        self.auxiliary_paragraphs_with_meta_recording(&mut losses)
    }

    pub(crate) fn auxiliary_paragraphs_with_meta_recording(
        &self,
        losses: &mut Vec<(String, String, String)>,
    ) -> Vec<AuxParagraph> {
        let mut paragraphs = Vec::new();
        for part in &self.headers {
            paragraphs.extend(extract_aux_paragraphs(part, None, losses));
        }
        for part in &self.footers {
            paragraphs.extend(extract_aux_paragraphs(part, None, losses));
        }
        for (part, container_tag) in [
            (self.footnotes.as_ref(), "footnote"),
            (self.endnotes.as_ref(), "endnote"),
            (self.comments.as_ref(), "comment"),
        ] {
            let Some(part) = part else {
                continue;
            };
            paragraphs.extend(extract_aux_paragraphs(part, Some(container_tag), losses));
        }
        paragraphs
    }
}

fn run_text_with_references(run: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    for descendant in run.descendants().filter(|node| {
        node.is_element() && is_wordprocessingml(*node) && !is_inside_textbox(*node, run)
    }) {
        match descendant.tag_name().name() {
            "t" => {
                if let Some(text) = descendant.text() {
                    out.push_str(text);
                }
            }
            "footnoteReference" => {
                if let Some(id) = attr_value(descendant, "id") {
                    out.push_str(&format!("{{{{FN:{id}}}}}"));
                }
            }
            "endnoteReference" => {
                if let Some(id) = attr_value(descendant, "id") {
                    out.push_str(&format!("{{{{EN:{id}}}}}"));
                }
            }
            "commentReference" => {
                if let Some(id) = attr_value(descendant, "id") {
                    out.push_str(&format!("{{{{CM:{id}}}}}"));
                }
            }
            _ => {}
        }
    }
    out
}

fn field_kind_for(instr: &str) -> Option<&'static str> {
    let first = instr.split_whitespace().next()?.to_ascii_uppercase();
    match first.as_str() {
        "TOC" => Some("TOC"),
        "REF" => Some("REF"),
        "HYPERLINK" => Some("HYPERLINK"),
        "SEQ" => Some("SEQ"),
        "DATE" => Some("DATE"),
        "IF" => Some("IF"),
        _ => None,
    }
}

fn encode_field_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '|' => out.push_str("%7C"),
            '}' => out.push_str("%7D"),
            '{' => out.push_str("%7B"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(ch),
        }
    }
    out
}

fn field_token(kind: &str, instr: &str, display: &str) -> String {
    format!(
        "{{{{FLD:{kind}|{}|{}}}}}",
        encode_field_component(instr),
        encode_field_component(display)
    )
}

fn ancestor_run<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.ancestors().find(|ancestor| {
        ancestor.is_element() && ancestor.tag_name().name() == "r" && is_wordprocessingml(*ancestor)
    })
}

fn descendant_text(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|descendant| descendant.is_element() && descendant.tag_name().name() == "t")
        .filter_map(|text_node| text_node.text())
        .collect()
}

fn attribute_points(attributes: &[(String, String)], name: &str) -> Option<f64> {
    attributes
        .iter()
        .find(|(key, _)| key.strip_prefix("w:").unwrap_or(key) == name)
        .and_then(|(_, value)| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value / 20.0)
}

fn section_page_size(section: &DocxSection) -> (f64, f64) {
    let width = attribute_points(&section.pg_sz, "w");
    let height = attribute_points(&section.pg_sz, "h");
    match (width, height) {
        (Some(width), Some(height)) => (width.round(), height.round()),
        _ => (595.0, 842.0),
    }
}

fn element_attributes(node: roxmltree::Node<'_, '_>) -> Vec<(String, String)> {
    node.attributes()
        .map(|attribute| {
            let name = if attribute
                .namespace()
                .is_some_and(|namespace| namespace.contains("wordprocessingml"))
            {
                format!("w:{}", attribute.name())
            } else {
                attribute.name().to_owned()
            };
            (name, attribute.value().to_owned())
        })
        .collect()
}

fn field_marker(instr: &str) -> Option<&'static str> {
    let first = instr.split_whitespace().next()?.to_ascii_uppercase();
    match first.as_str() {
        "PAGE" => Some("{{PAGE}}"),
        "NUMPAGES" => Some("{{NUMPAGES}}"),
        _ => None,
    }
}

fn extract_aux_paragraphs(
    part: &DocxPart,
    container_tag: Option<&str>,
    losses: &mut Vec<(String, String, String)>,
) -> Vec<AuxParagraph> {
    let Ok(xml) = roxmltree::Document::parse(&part.xml) else {
        return Vec::new();
    };
    let mut state = FieldEvalState::default();
    let mut paragraphs = Vec::new();
    match container_tag {
        None => {
            for paragraph in xml
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "p")
            {
                let text = auxiliary_paragraph_text_with_state(paragraph, &mut state);
                if !text.is_empty() {
                    paragraphs.push(AuxParagraph {
                        part: part.name.clone(),
                        text,
                        info: None,
                    });
                }
            }
        }
        Some(container_tag) => {
            for container in xml
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == container_tag)
            {
                let info = DocxAuxInfo {
                    id: attr_value(container, "id"),
                    author: attr_value(container, "author"),
                    date: attr_value(container, "date"),
                    initials: attr_value(container, "initials"),
                };
                let info = (!info.is_empty()).then_some(info);
                for paragraph in container
                    .descendants()
                    .filter(|node| node.is_element() && node.tag_name().name() == "p")
                {
                    let text = auxiliary_paragraph_text_with_state(paragraph, &mut state);
                    if !text.is_empty() {
                        paragraphs.push(AuxParagraph {
                            part: part.name.clone(),
                            text,
                            info: info.clone(),
                        });
                    }
                }
            }
        }
    }
    losses.extend(state.losses);
    paragraphs
}

fn evaluate_aux_field(instr: &str, cached: &str, state: &mut FieldEvalState) -> String {
    let trimmed = instr.trim();
    if let Some(marker) = field_marker(trimmed) {
        return marker.to_owned();
    }
    if let Some(kind) = field_kind_for(trimmed) {
        return evaluate_field_token(kind, trimmed, cached, state);
    }
    cached.to_owned()
}

fn auxiliary_paragraph_text_with_state(
    paragraph: roxmltree::Node<'_, '_>,
    state: &mut FieldEvalState,
) -> String {
    let mut out = String::new();
    let mut skip_until = 0usize;
    let mut active: Option<(String, String, bool)> = None;
    for node in paragraph.descendants().filter(|node| node.is_element()) {
        if node.range().start < skip_until {
            continue;
        }
        let name = node.tag_name().name();
        if name == "fldSimple" {
            let instr = attr_value(node, "instr").unwrap_or_default();
            let display = descendant_text(node);
            out.push_str(&evaluate_aux_field(&instr, &display, state));
            skip_until = node.range().end;
            continue;
        }
        match name {
            "fldChar" => match attr_value(node, "fldCharType").as_deref() {
                Some("begin") => {
                    active = Some((String::new(), String::new(), false));
                }
                Some("separate") => {
                    if let Some(entry) = &mut active {
                        entry.2 = true;
                    }
                }
                Some("end") => {
                    if let Some((instr, display, _)) = active.take() {
                        out.push_str(&evaluate_aux_field(&instr, &display, state));
                    }
                }
                _ => {}
            },
            "instrText" => {
                if let Some(entry) = &mut active
                    && let Some(text) = node.text()
                {
                    entry.0.push_str(text);
                }
            }
            "t" => {
                if let Some(entry) = &mut active {
                    if entry.2
                        && let Some(text) = node.text()
                    {
                        entry.1.push_str(text);
                    }
                } else if let Some(text) = node.text() {
                    out.push_str(text);
                }
            }
            _ => {}
        }
    }
    out
}

fn read_part(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<String, DocxError> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(DocxError::MissingPart(name.to_owned()));
        }
        Err(error) => return Err(DocxError::Zip(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| DocxError::Zip(error.to_string()))?;
    String::from_utf8(bytes).map_err(|error| DocxError::Encoding(error.to_string()))
}

fn read_binary_part(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Vec<u8>, DocxError> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(DocxError::MissingPart(name.to_owned()));
        }
        Err(error) => return Err(DocxError::Zip(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| DocxError::Zip(error.to_string()))?;
    Ok(bytes)
}

fn read_optional_part(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Option<String>, DocxError> {
    match archive.by_name(name) {
        Ok(mut entry) => {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .map_err(|error| DocxError::Zip(error.to_string()))?;
            let text =
                String::from_utf8(bytes).map_err(|error| DocxError::Encoding(error.to_string()))?;
            Ok(Some(text))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(DocxError::Zip(error.to_string())),
    }
}

#[derive(Debug, Clone, Default)]
struct RunProps {
    size_half_points: Option<f64>,
    color: Option<(f64, f64, f64)>,
    font_family: Option<String>,
    font_theme: Option<String>,
}

impl RunProps {
    fn merge(&self, overrides: &Self) -> Self {
        let (font_family, font_theme) = if overrides.font_family.is_some() {
            (overrides.font_family.clone(), None)
        } else if overrides.font_theme.is_some() {
            (None, overrides.font_theme.clone())
        } else {
            (self.font_family.clone(), self.font_theme.clone())
        };
        Self {
            size_half_points: overrides.size_half_points.or(self.size_half_points),
            color: overrides.color.or(self.color),
            font_family,
            font_theme,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ThemeFonts {
    major_latin: Option<String>,
    minor_latin: Option<String>,
    major_ea: Option<String>,
    minor_ea: Option<String>,
    major_cs: Option<String>,
    minor_cs: Option<String>,
}

impl ThemeFonts {
    fn resolve(&self, token: &str) -> Option<String> {
        let lower = token.to_ascii_lowercase();
        let major = lower.starts_with("major");
        let latin = if major {
            &self.major_latin
        } else {
            &self.minor_latin
        };
        let selected = if lower.contains("eastasia") {
            if major {
                &self.major_ea
            } else {
                &self.minor_ea
            }
        } else if lower.contains("bidi") || lower.contains("cs") {
            if major {
                &self.major_cs
            } else {
                &self.minor_cs
            }
        } else {
            latin
        };
        selected.clone().or_else(|| latin.clone())
    }
}

fn parse_theme(xml: &str) -> Result<ThemeFonts, DocxError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| DocxError::Xml(error.to_string()))?;
    let mut theme = ThemeFonts::default();
    for (name, major) in [("majorFont", true), ("minorFont", false)] {
        let Some(font_node) = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
        else {
            continue;
        };
        let slot = |tag: &str| -> Option<String> {
            child_element(font_node, tag)
                .and_then(|node| attr_value(node, "typeface"))
                .filter(|value| !value.is_empty())
        };
        if major {
            theme.major_latin = slot("latin");
            theme.major_ea = slot("ea");
            theme.major_cs = slot("cs");
        } else {
            theme.minor_latin = slot("latin");
            theme.minor_ea = slot("ea");
            theme.minor_cs = slot("cs");
        }
    }
    Ok(theme)
}

fn attr_value(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_owned())
}

fn child_element<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn parse_run_props(rpr: roxmltree::Node<'_, '_>) -> RunProps {
    let mut props = RunProps::default();
    for child in rpr.children().filter(|child| child.is_element()) {
        match child.tag_name().name() {
            "sz" => {
                if let Some(value) = child
                    .attributes()
                    .find(|attribute| attribute.name() == "val")
                    .and_then(|attribute| attribute.value().parse::<f64>().ok())
                {
                    if value.is_finite() && value >= 0.0 {
                        props.size_half_points = Some(value);
                    }
                }
            }
            "color" => {
                if let Some(value) = child
                    .attributes()
                    .find(|attribute| attribute.name() == "val")
                    .map(|attribute| attribute.value())
                {
                    if let Some(color) = parse_hex_color(value) {
                        props.color = Some(color);
                    }
                }
            }
            "rFonts" => {
                if let Some(value) = child
                    .attributes()
                    .find(|attribute| attribute.name() == "ascii")
                    .or_else(|| {
                        child
                            .attributes()
                            .find(|attribute| attribute.name() == "eastAsia")
                    })
                    .map(|attribute| attribute.value())
                    .filter(|value| !value.is_empty())
                {
                    props.font_family = Some(value.to_owned());
                    props.font_theme = None;
                } else if let Some(value) = child
                    .attributes()
                    .find(|attribute| attribute.name() == "asciiTheme")
                    .or_else(|| {
                        child
                            .attributes()
                            .find(|attribute| attribute.name() == "eastAsiaTheme")
                    })
                    .map(|attribute| attribute.value())
                    .filter(|value| !value.is_empty())
                {
                    props.font_family = None;
                    props.font_theme = Some(value.to_owned());
                }
            }
            _ => {}
        }
    }
    props
}

fn parse_hex_color(value: &str) -> Option<(f64, f64, f64)> {
    if value.len() != 6 || !value.is_ascii() {
        return None;
    }
    let red = u8::from_str_radix(&value[0..2], 16).ok()?;
    let green = u8::from_str_radix(&value[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&value[4..6], 16).ok()?;
    Some((
        f64::from(red) / 255.0,
        f64::from(green) / 255.0,
        f64::from(blue) / 255.0,
    ))
}

#[derive(Debug, Clone, Default)]
struct Styles {
    defaults: RunProps,
    props: HashMap<String, RunProps>,
    numbering: HashMap<String, (String, String)>,
    outline_levels: HashMap<String, usize>,
    based_on: HashMap<String, String>,
    theme: ThemeFonts,
}

impl Styles {
    fn chain(&self, style_id: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut current = Some(style_id.to_owned());
        while let Some(id) = current {
            if chain.len() >= 32 || chain.iter().any(|seen| seen == &id) {
                break;
            }
            chain.push(id.clone());
            current = self.based_on.get(&id).cloned();
        }
        chain.reverse();
        chain
    }

    fn resolved_props(&self, style_id: &str) -> RunProps {
        let mut props = RunProps::default();
        for id in self.chain(style_id) {
            if let Some(style) = self.props.get(&id) {
                props = props.merge(style);
            }
        }
        props
    }

    fn resolved_numbering(&self, style_id: &str) -> Option<(String, String)> {
        for id in self.chain(style_id).into_iter().rev() {
            if let Some(link) = self.numbering.get(&id) {
                return Some(link.clone());
            }
        }
        None
    }

    fn resolved_outline_level(&self, style_id: &str) -> Option<usize> {
        for id in self.chain(style_id).into_iter().rev() {
            if let Some(level) = self.outline_levels.get(&id) {
                return Some(*level);
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
struct NumberingLevel {
    num_format: String,
    level_text: String,
    start: u64,
}

#[derive(Debug, Clone, Default)]
struct Numbering {
    levels: HashMap<(String, String), NumberingLevel>,
    nums: HashMap<String, String>,
}

fn parse_num_pr(node: roxmltree::Node<'_, '_>) -> Option<(String, String)> {
    let num_id = child_element(node, "numId").and_then(|child| attr_value(child, "val"))?;
    let ilvl = child_element(node, "ilvl")
        .and_then(|child| attr_value(child, "val"))
        .unwrap_or_else(|| "0".to_owned());
    Some((num_id, ilvl))
}

fn parse_styles(xml: &str) -> Result<Styles, DocxError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| DocxError::Xml(error.to_string()))?;
    let mut styles = Styles::default();
    if let Some(doc_defaults) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "docDefaults")
    {
        if let Some(rpr_default) = child_element(doc_defaults, "rPrDefault") {
            if let Some(rpr) = child_element(rpr_default, "rPr") {
                styles.defaults = parse_run_props(rpr);
            }
        }
    }
    for style in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "style")
    {
        let Some(style_id) = attr_value(style, "styleId") else {
            continue;
        };
        if let Some(rpr) = child_element(style, "rPr") {
            styles.props.insert(style_id.clone(), parse_run_props(rpr));
        }
        if let Some(ppr) = child_element(style, "pPr") {
            if let Some(num_pr) = child_element(ppr, "numPr") {
                if let Some(link) = parse_num_pr(num_pr) {
                    styles.numbering.insert(style_id.clone(), link);
                }
            }
        }
        let mut outline_level = child_element(style, "pPr")
            .and_then(|properties| child_element(properties, "outlineLvl"))
            .and_then(|node| attr_value(node, "val"))
            .and_then(|value| value.parse::<usize>().ok())
            .map(|value| value + 1);
        if outline_level.is_none()
            && let Some(name) =
                child_element(style, "name").and_then(|node| attr_value(node, "val"))
        {
            let lower = name.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix("heading") {
                outline_level = rest.trim().parse::<usize>().ok();
            } else if let Some(rest) = lower.strip_prefix("标题") {
                outline_level = rest.trim().parse::<usize>().ok();
            }
        }
        if let Some(level) = outline_level {
            styles.outline_levels.insert(style_id.clone(), level);
        }
        if let Some(based_on) =
            child_element(style, "basedOn").and_then(|node| attr_value(node, "val"))
        {
            styles.based_on.insert(style_id, based_on);
        }
    }
    Ok(styles)
}

fn parse_numbering(xml: &str) -> Result<Numbering, DocxError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| DocxError::Xml(error.to_string()))?;
    let mut numbering = Numbering::default();
    for abstract_num in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "abstractNum")
    {
        let Some(abstract_id) = attr_value(abstract_num, "abstractNumId") else {
            continue;
        };
        for level in abstract_num
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "lvl")
        {
            let ilvl = attr_value(level, "ilvl").unwrap_or_else(|| "0".to_owned());
            let num_format = child_element(level, "numFmt")
                .and_then(|child| attr_value(child, "val"))
                .unwrap_or_else(|| "decimal".to_owned());
            let level_text = child_element(level, "lvlText")
                .and_then(|child| attr_value(child, "val"))
                .unwrap_or_default();
            let start = child_element(level, "start")
                .and_then(|child| attr_value(child, "val"))
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(1);
            numbering.levels.insert(
                (abstract_id.clone(), ilvl),
                NumberingLevel {
                    num_format,
                    level_text,
                    start,
                },
            );
        }
    }
    for num in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "num")
    {
        let Some(num_id) = attr_value(num, "numId") else {
            continue;
        };
        if let Some(abstract_id) =
            child_element(num, "abstractNumId").and_then(|child| attr_value(child, "val"))
        {
            numbering.nums.insert(num_id, abstract_id);
        }
    }
    Ok(numbering)
}

impl Numbering {
    fn prefix(
        &self,
        num_id: &str,
        ilvl: &str,
        counters: &mut HashMap<(String, String), u64>,
    ) -> Option<String> {
        let abstract_id = self.nums.get(num_id)?;
        let level = self.levels.get(&(abstract_id.clone(), ilvl.to_owned()))?;
        if level.num_format == "bullet" {
            let bullet = if level.level_text.is_empty() {
                "•"
            } else {
                level.level_text.as_str()
            };
            return Some(bullet.to_owned());
        }
        let level_index = ilvl.parse::<u32>().unwrap_or(0);
        let key = (num_id.to_owned(), ilvl.to_owned());
        let current_value = {
            let counter = counters
                .entry(key)
                .or_insert_with(|| level.start.saturating_sub(1));
            *counter = counter.saturating_add(1);
            *counter
        };
        counters.retain(|(existing_num, existing_level), _| {
            existing_num != num_id
                || existing_level
                    .parse::<u32>()
                    .is_ok_and(|index| index <= level_index)
        });
        let mut rendered = level.level_text.clone();
        for placeholder_index in 0..9u32 {
            let placeholder = format!("%{}", placeholder_index + 1);
            if !rendered.contains(&placeholder) {
                continue;
            }
            let target_ilvl = placeholder_index.to_string();
            let value = if placeholder_index == level_index {
                current_value
            } else {
                counters
                    .get(&(num_id.to_owned(), target_ilvl.clone()))
                    .copied()
                    .or_else(|| {
                        self.levels
                            .get(&(abstract_id.clone(), target_ilvl.clone()))
                            .map(|level| level.start)
                    })
                    .unwrap_or(1)
            };
            let num_format = self
                .levels
                .get(&(abstract_id.clone(), target_ilvl))
                .map_or("decimal", |level| level.num_format.as_str());
            rendered = rendered.replace(&placeholder, &format_counter(value, num_format));
        }
        Some(rendered)
    }
}

fn format_counter(value: u64, num_format: &str) -> String {
    match num_format {
        "lowerLetter" => to_letters(value).to_ascii_lowercase(),
        "upperLetter" => to_letters(value),
        "lowerRoman" => to_roman(value).to_ascii_lowercase(),
        "upperRoman" => to_roman(value),
        _ => value.to_string(),
    }
}

fn to_letters(mut value: u64) -> String {
    if value == 0 {
        return "0".to_owned();
    }
    let mut letters = Vec::new();
    while value > 0 {
        value -= 1;
        letters.push((b'A' + (value % 26) as u8) as char);
        value /= 26;
    }
    letters.iter().rev().collect()
}

fn to_roman(mut value: u64) -> String {
    if value == 0 || value > 3999 {
        return value.to_string();
    }
    let table = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut output = String::new();
    for (amount, symbol) in table {
        while value >= amount {
            output.push_str(symbol);
            value -= amount;
        }
    }
    output
}

fn parse_document_rels(xml: &str) -> Result<HashMap<String, String>, DocxError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| DocxError::Xml(error.to_string()))?;
    let mut relationships = HashMap::new();
    for relationship in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
    {
        let Some(id) = attr_value(relationship, "Id") else {
            continue;
        };
        let Some(target) = attr_value(relationship, "Target") else {
            continue;
        };
        let external = attr_value(relationship, "TargetMode").as_deref() == Some("External")
            || target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("mailto:");
        let normalized = if external {
            target
        } else if let Some(stripped) = target.strip_prefix('/') {
            stripped.to_owned()
        } else if target.starts_with("word/") {
            target
        } else {
            format!("word/{target}")
        };
        relationships.insert(id, normalized);
    }
    Ok(relationships)
}

fn parse_style_length(value: &str) -> Option<f64> {
    let value = value.trim();
    let (number, unit) = value.split_at(value.find(|ch: char| !ch.is_ascii_digit() && ch != '.')?);
    let number = number.parse::<f64>().ok()?;
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    match unit.trim() {
        "pt" => Some(number),
        "in" => Some(number * 72.0),
        "px" => Some(number * 0.75),
        "cm" => Some(number * 72.0 / 2.54),
        "mm" => Some(number * 72.0 / 25.4),
        _ => None,
    }
}

fn vml_shape_extent(drawing: roxmltree::Node<'_, '_>) -> Option<(f64, f64)> {
    let shape = drawing
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "shape")?;
    let style = attr_value(shape, "style")?;
    let mut width = None;
    let mut height = None;
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        match name.trim() {
            "width" => width = parse_style_length(value),
            "height" => height = parse_style_length(value),
            _ => {}
        }
    }
    width.zip(height)
}

fn drawing_extent(drawing: roxmltree::Node<'_, '_>) -> Option<(f64, f64)> {
    if let Some(extent) = drawing
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "extent")
    {
        let cx = attr_value(extent, "cx").and_then(|value| value.parse::<f64>().ok());
        let cy = attr_value(extent, "cy").and_then(|value| value.parse::<f64>().ok());
        if let (Some(cx), Some(cy)) = (cx, cy)
            && cx.is_finite()
            && cy.is_finite()
            && cx > 0.0
            && cy > 0.0
        {
            // DrawingML extent is in English Metric Units (914400 per inch).
            return Some((cx / 12700.0, cy / 12700.0));
        }
    }
    vml_shape_extent(drawing)
}

fn collect_drawing_resource(
    drawing: roxmltree::Node<'_, '_>,
    relationships: &HashMap<String, String>,
    resources: &mut Vec<ResourceRef>,
) -> Option<(ResourceRef, Option<String>)> {
    let relationship_id = drawing
        .descendants()
        .filter(|node| node.is_element())
        .find_map(|node| {
            if node.tag_name().name() == "blip" {
                attr_value(node, "embed")
            } else if node.tag_name().name() == "imagedata" {
                attr_value(node, "id")
            } else {
                None
            }
        })?;
    let name = relationships
        .get(&relationship_id)
        .cloned()
        .unwrap_or(relationship_id);
    let alt = drawing
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "docPr")
        .and_then(|node| {
            attr_value(node, "descr")
                .or_else(|| attr_value(node, "title"))
                .filter(|value| !value.is_empty())
        });
    let resource = if let Some(existing) = resources
        .iter()
        .find(|resource| resource.kind == ResourceKind::Image && resource.name == name)
    {
        existing.clone()
    } else {
        let resource = ResourceRef {
            kind: ResourceKind::Image,
            name,
            ..Default::default()
        };
        resources.push(resource.clone());
        resource
    };
    Some((resource, alt))
}

fn is_wordprocessingml(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name()
        .namespace()
        .is_none_or(|namespace| namespace.contains("wordprocessingml"))
}

fn is_math_namespace(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name()
        .namespace()
        .is_some_and(|namespace| namespace.contains("officeDocument/2006/math"))
}

fn collect_math_items(
    paragraph: roxmltree::Node<'_, '_>,
    xml: &str,
) -> Vec<(String, bool, Option<String>)> {
    let has_para = paragraph.descendants().any(|node| {
        node.is_element() && is_math_namespace(node) && node.tag_name().name() == "oMathPara"
    });
    paragraph
        .descendants()
        .filter(|node| {
            node.is_element()
                && is_math_namespace(*node)
                && if has_para {
                    node.tag_name().name() == "oMathPara"
                } else {
                    node.tag_name().name() == "oMath"
                }
        })
        .filter_map(|node| {
            let nested = node
                .ancestors()
                .skip(1)
                .take_while(|ancestor| ancestor.range() != paragraph.range())
                .any(|ancestor| {
                    is_math_namespace(ancestor)
                        && matches!(ancestor.tag_name().name(), "oMath" | "oMathPara")
                });
            if nested {
                return None;
            }
            let text = node
                .descendants()
                .filter(|descendant| descendant.is_element() && descendant.tag_name().name() == "t")
                .filter_map(|text_node| text_node.text())
                .collect::<String>();
            if text.is_empty() {
                return None;
            }
            let range = node.range();
            let raw = xml.get(range).map(str::to_owned);
            Some((text, node.tag_name().name() == "oMathPara", raw))
        })
        .collect()
}

fn is_inside_textbox(node: roxmltree::Node<'_, '_>, stop: roxmltree::Node<'_, '_>) -> bool {
    node.ancestors()
        .skip(1)
        .take_while(|ancestor| ancestor.range() != stop.range())
        .any(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "txbxContent")
}

fn intern_font(resources: &mut Vec<ResourceRef>, family: String) -> ResourceRef {
    if let Some(existing) = resources
        .iter()
        .find(|resource| resource.kind == ResourceKind::Font && resource.name == family)
    {
        return existing.clone();
    }
    let resource = ResourceRef {
        kind: ResourceKind::Font,
        name: family,
        ..Default::default()
    };
    resources.push(resource.clone());
    resource
}

fn emit_table(
    table: roxmltree::Node<'_, '_>,
    styles: &Styles,
    resources: &mut Vec<ResourceRef>,
    blocks: &mut Vec<Block>,
    cursor_y_out: &mut f64,
) {
    let mut cursor_y = *cursor_y_out;
    let column_widths: Vec<f64> = child_element(table, "tblGrid")
        .map(|grid| {
            grid.children()
                .filter(|node| node.is_element() && node.tag_name().name() == "gridCol")
                .filter_map(|column| attr_value(column, "w"))
                .filter_map(|width| width.parse::<f64>().ok())
                .map(|twips| twips / 20.0)
                .filter(|width| *width > 0.0)
                .collect()
        })
        .unwrap_or_default();
    let table_width = column_widths.iter().sum::<f64>();
    let mut rows = 0usize;
    let mut columns = 0usize;
    let mut cell_texts = Vec::new();
    let mut row_cells: Vec<Vec<(usize, bool)>> = Vec::new();
    for row in table
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "tr")
    {
        rows += 1;
        let mut row_columns = 0usize;
        let mut cells_info = Vec::new();
        for cell in row
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "tc")
        {
            let span = child_element(cell, "tcPr")
                .and_then(|properties| child_element(properties, "gridSpan"))
                .and_then(|span| attr_value(span, "val"))
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(1);
            row_columns += span;
            let vertical_continuation = child_element(cell, "tcPr")
                .and_then(|properties| child_element(properties, "vMerge"))
                .is_some_and(|merge| attr_value(merge, "val").as_deref() != Some("restart"));
            cells_info.push((span, vertical_continuation));
            let text = cell
                .children()
                .filter(|node| node.is_element() && node.tag_name().name() == "p")
                .filter(|paragraph| {
                    // Skip paragraphs nested inside an inner table; the
                    // nested table is emitted as its own Table block.
                    !paragraph.descendants().any(|descendant| {
                        descendant.is_element() && descendant.tag_name().name() == "tbl"
                    })
                })
                .map(|paragraph| {
                    paragraph
                        .descendants()
                        .filter(|descendant| {
                            descendant.is_element() && descendant.tag_name().name() == "t"
                        })
                        .filter(|descendant| !is_inside_textbox(*descendant, paragraph))
                        .filter_map(|text_node| text_node.text())
                        .collect::<String>()
                })
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() {
                cell_texts.push(text);
            }
        }
        row_cells.push(cells_info);
        columns = columns.max(row_columns);
    }
    let mut row_spans = vec![1usize; rows * columns];
    let mut vertical_starts: Vec<Option<usize>> = vec![None; columns];
    for (row_index, cells) in row_cells.iter().enumerate() {
        let mut col = 0usize;
        for &(span, continuation) in cells {
            let col_end = (col + span).min(columns);
            for covered in col + 1..col_end {
                row_spans[row_index * columns + covered] = 0;
            }
            if col < columns {
                if continuation {
                    if let Some(start_row) = vertical_starts[col] {
                        let top = start_row * columns + col;
                        row_spans[top] = row_spans[top].max(row_index - start_row + 1);
                    }
                    row_spans[row_index * columns + col] = 0;
                } else {
                    vertical_starts[col] = Some(row_index);
                }
            }
            col += span;
        }
    }
    let table_height = rows as f64 * 24.0;
    blocks.push(Block {
        bbox: Rect::new(
            72.0,
            cursor_y,
            if table_width > 0.0 {
                table_width
            } else {
                451.0
            },
            table_height.max(24.0),
        ),
        kind: BlockKind::Table {
            rows,
            columns,
            row_spans,
            column_widths: column_widths.clone(),
        },
        lines: Vec::new(),
        reading_order: blocks.len() as u32,
    });
    cursor_y += table_height.max(24.0) + 6.0;
    for text in cell_texts {
        let style = styles.defaults.clone();
        let font_size = style
            .size_half_points
            .map(|value| value / 2.0)
            .unwrap_or(12.0);
        let advance = font_size * 0.5;
        let width = advance * text.chars().count() as f64;
        let bbox = Rect::new(72.0, cursor_y, width, font_size);
        let font_resource = style
            .font_family
            .clone()
            .or_else(|| {
                style
                    .font_theme
                    .as_deref()
                    .and_then(|token| styles.theme.resolve(token))
            })
            .map(|family| intern_font(resources, family));
        let (red, green, blue) = style.color.unwrap_or((0.0, 0.0, 0.0));
        let glyphs = text
            .chars()
            .enumerate()
            .map(|(index, character)| Glyph {
                bbox: Rect::new(72.0 + index as f64 * advance, cursor_y, advance, font_size),
                origin: Point {
                    x: 72.0 + index as f64 * advance,
                    y: cursor_y + font_size * 0.8,
                },
                character,
                advance,
                resource: font_resource.clone(),
            })
            .collect();
        blocks.push(Block {
            bbox,
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox,
                baseline: cursor_y + font_size * 0.8,
                glyphs,
                text,
                style: Style {
                    font: font_resource,
                    font_size,
                    color: Color { red, green, blue },
                    ..Style::default()
                },
            }],
            reading_order: blocks.len() as u32,
        });
        cursor_y += font_size * 1.2;
    }
    cursor_y += 6.0;

    let nested_tables: Vec<_> = table
        .descendants()
        .filter(|node| {
            node.is_element()
                && node.tag_name().name() == "tbl"
                && node.range() != table.range()
                && node
                    .ancestors()
                    .skip(1)
                    .find(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "tbl")
                    .is_some_and(|parent| parent.range() == table.range())
        })
        .collect();
    for nested in nested_tables {
        emit_table(nested, styles, resources, blocks, &mut cursor_y);
    }
    *cursor_y_out = cursor_y;
}

fn emit_drawing(
    drawing: roxmltree::Node<'_, '_>,
    relationships: &HashMap<String, String>,
    resources: &mut Vec<ResourceRef>,
    blocks: &mut Vec<Block>,
    cursor_y_out: &mut f64,
) {
    let mut cursor_y = *cursor_y_out;
    let Some((resource, alt)) = collect_drawing_resource(drawing, relationships, resources) else {
        return;
    };
    let (width, height) = drawing_extent(drawing).unwrap_or((120.0, 80.0));
    let bbox = Rect::new(72.0, cursor_y, width, height);
    blocks.push(Block {
        bbox,
        kind: BlockKind::Image {
            resource: Some(resource),
            alt,
        },
        lines: Vec::new(),
        reading_order: blocks.len() as u32,
    });
    cursor_y += height + 10.0;
    *cursor_y_out = cursor_y;
}

fn emit_paragraph_drawings(
    paragraph: roxmltree::Node<'_, '_>,
    relationships: &HashMap<String, String>,
    resources: &mut Vec<ResourceRef>,
    blocks: &mut Vec<Block>,
    cursor_y: &mut f64,
) {
    for drawing in paragraph
        .descendants()
        .filter(|node| node.is_element() && matches!(node.tag_name().name(), "drawing" | "pict"))
    {
        emit_drawing(drawing, relationships, resources, blocks, cursor_y);
    }
}

/// Converts DOCX bytes into the document IR using paragraph, table, image and
/// auxiliary-part extraction.
///
/// Direct `w:p` children of `w:body` become text blocks and direct `w:tbl`
/// children become table blocks (plus following cell text blocks), all in
/// document order so each section's blocks stay on that section's IR page.
/// Paragraph text is the concatenation of descendant `w:t` text nodes. Style
/// properties inherit from docDefaults, paragraph styles, paragraph
/// properties, and the first run's direct formatting.
pub fn docx_to_ir(bytes: &[u8]) -> Result<IrDocument, DocxError> {
    convert_docx(bytes).map(|(document, _warnings)| document)
}

/// Converts DOCX bytes into IR and returns warnings for skipped unknown nodes.
pub fn docx_to_ir_with_warnings(bytes: &[u8]) -> Result<(IrDocument, Vec<DocxWarning>), DocxError> {
    convert_docx(bytes)
}

#[derive(Debug, Clone)]
struct TextboxPlacement {
    anchor: bool,
    pos_x: Option<f64>,
    pos_y: Option<f64>,
    align_h: Option<String>,
    align_v: Option<String>,
    relative_h: Option<String>,
    relative_v: Option<String>,
    extent: Option<(f64, f64)>,
    page_width: f64,
    page_height: f64,
    margin_left: f64,
    margin_right: f64,
    margin_top: f64,
    margin_bottom: f64,
    loss: Option<String>,
}

impl Default for TextboxPlacement {
    fn default() -> Self {
        Self {
            anchor: false,
            pos_x: None,
            pos_y: None,
            align_h: None,
            align_v: None,
            relative_h: None,
            relative_v: None,
            extent: None,
            page_width: 595.0,
            page_height: 842.0,
            margin_left: 72.0,
            margin_right: 72.0,
            margin_top: 72.0,
            margin_bottom: 72.0,
            loss: None,
        }
    }
}

fn parse_emu_points(value: Option<String>) -> Option<f64> {
    value
        .and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite())
        .map(|value| value / 12_700.0)
}

fn textbox_placement(textbox: roxmltree::Node<'_, '_>) -> TextboxPlacement {
    let mut placement = TextboxPlacement::default();
    let document = textbox.document();
    for section in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sectPr")
    {
        if let Some(page_size) = child_element(section, "pgSz") {
            if let Some(width) = attr_value(page_size, "w")
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
            {
                placement.page_width = width / 20.0;
            }
            if let Some(height) = attr_value(page_size, "h")
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
            {
                placement.page_height = height / 20.0;
            }
        }
        if let Some(margins) = child_element(section, "pgMar") {
            for (name, target) in [
                ("left", &mut placement.margin_left),
                ("right", &mut placement.margin_right),
                ("top", &mut placement.margin_top),
                ("bottom", &mut placement.margin_bottom),
            ] {
                if let Some(value) = attr_value(margins, name)
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|value| value.is_finite() && *value > 0.0)
                {
                    *target = value / 20.0;
                }
            }
        }
    }
    for ancestor in textbox.ancestors().filter(|node| node.is_element()) {
        match ancestor.tag_name().name() {
            "anchor" => {
                placement.anchor = true;
                if attr_value(ancestor, "behindDoc")
                    .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
                {
                    placement
                        .loss
                        .get_or_insert_with(|| "behindDoc layer".to_owned());
                }
                if attr_value(ancestor, "relativeHeight")
                    .and_then(|value| value.parse::<i64>().ok())
                    .is_some_and(|value| value != 0)
                {
                    placement
                        .loss
                        .get_or_insert_with(|| "relativeHeight layer".to_owned());
                }
                for child in ancestor.children().filter(|node| node.is_element()) {
                    match child.tag_name().name() {
                        "positionH" => {
                            placement.relative_h = attr_value(child, "relativeFrom");
                            for option in child.children().filter(|node| node.is_element()) {
                                match option.tag_name().name() {
                                    "posOffset" => {
                                        placement.pos_x =
                                            parse_emu_points(option.text().map(str::to_owned));
                                    }
                                    "align" => {
                                        placement.align_h = option
                                            .text()
                                            .map(|text| text.trim().to_owned())
                                            .or_else(|| attr_value(option, "val"));
                                    }
                                    "pctPosHOffset" => {
                                        placement
                                            .loss
                                            .get_or_insert_with(|| "pctPosHOffset".to_owned());
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "positionV" => {
                            placement.relative_v = attr_value(child, "relativeFrom");
                            for option in child.children().filter(|node| node.is_element()) {
                                match option.tag_name().name() {
                                    "posOffset" => {
                                        placement.pos_y =
                                            parse_emu_points(option.text().map(str::to_owned));
                                    }
                                    "align" => {
                                        placement.align_v = option
                                            .text()
                                            .map(|text| text.trim().to_owned())
                                            .or_else(|| attr_value(option, "val"));
                                    }
                                    "pctPosVOffset" => {
                                        placement
                                            .loss
                                            .get_or_insert_with(|| "pctPosVOffset".to_owned());
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "extent" => {
                            let width = parse_emu_points(attr_value(child, "cx"));
                            let height = parse_emu_points(attr_value(child, "cy"));
                            if let (Some(width), Some(height)) = (width, height) {
                                placement.extent = Some((width, height));
                            }
                        }
                        "wrapSquare" | "wrapTight" | "wrapThrough" | "wrapTopAndBottom" => {
                            placement.loss.get_or_insert_with(|| "text wrap".to_owned());
                        }
                        _ => {}
                    }
                }
                break;
            }
            "inline" => {
                for child in ancestor.children().filter(|node| node.is_element()) {
                    if child.tag_name().name() == "extent" {
                        let width = parse_emu_points(attr_value(child, "cx"));
                        let height = parse_emu_points(attr_value(child, "cy"));
                        if let (Some(width), Some(height)) = (width, height) {
                            placement.extent = Some((width, height));
                        }
                    }
                }
                break;
            }
            "drawing" | "pict" => break,
            _ => {}
        }
    }
    placement
}

fn textbox_x(placement: &TextboxPlacement, text_width: f64) -> f64 {
    let page_relative = placement.relative_h.as_deref() == Some("page");
    let available = if page_relative {
        placement.page_width
    } else {
        (placement.page_width - placement.margin_left - placement.margin_right).max(40.0)
    };
    let base = if page_relative {
        0.0
    } else {
        placement.margin_left
    };
    if let Some(offset) = placement.pos_x {
        return base + offset;
    }
    if let Some(align) = placement.align_h.as_deref() {
        return match align.to_ascii_lowercase().as_str() {
            "center" => base + (available - text_width).max(0.0) / 2.0,
            "right" | "end" => base + (available - text_width).max(0.0),
            _ => base,
        };
    }
    72.0
}

fn textbox_y(placement: &TextboxPlacement, cursor_y: f64, height: f64) -> f64 {
    let page_relative = placement.relative_v.as_deref() == Some("page");
    let available = if page_relative {
        placement.page_height
    } else {
        (placement.page_height - placement.margin_top - placement.margin_bottom).max(0.0)
    };
    let base = if page_relative {
        0.0
    } else {
        placement.margin_top
    };
    if let Some(offset) = placement.pos_y {
        return base + offset;
    }
    if let Some(align) = placement.align_v.as_deref() {
        return match align.to_ascii_lowercase().as_str() {
            "center" => base + (available - height).max(0.0) / 2.0,
            "bottom" | "end" => base + (available - height).max(0.0),
            _ => base,
        };
    }
    if placement.anchor { 72.0 } else { cursor_y }
}

fn emit_textbox_blocks(
    root: roxmltree::Node<'_, '_>,
    styles: &Styles,
    resources: &mut Vec<ResourceRef>,
    blocks: &mut Vec<Block>,
    cursor_y_out: &mut f64,
    losses: &mut Vec<(String, String, String)>,
) {
    let mut cursor_y = *cursor_y_out;
    for textbox in root
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "txbxContent")
    {
        let placement = textbox_placement(textbox);
        if let Some(detail) = &placement.loss {
            let entry = (
                "docx_textbox_anchor_approximated".to_owned(),
                "textbox anchor".to_owned(),
                detail.clone(),
            );
            if !losses.contains(&entry) {
                losses.push(entry);
            }
        }
        let mut box_y = textbox_y(&placement, cursor_y, 0.0);
        for paragraph in textbox
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "p")
        {
            let text = paragraph
                .descendants()
                .filter(|descendant| {
                    descendant.is_element()
                        && descendant.tag_name().name() == "t"
                        && is_wordprocessingml(*descendant)
                })
                .filter(|descendant| {
                    descendant
                        .ancestors()
                        .skip(1)
                        .find(|ancestor| {
                            ancestor.is_element() && ancestor.tag_name().name() == "txbxContent"
                        })
                        .is_some_and(|nearest| nearest.range() == textbox.range())
                })
                .filter_map(|text_node| text_node.text())
                .collect::<String>();
            if text.is_empty() {
                continue;
            }
            let style = styles.defaults.clone();
            let font_size = style
                .size_half_points
                .map(|value| value / 2.0)
                .unwrap_or(12.0);
            let advance = font_size * 0.5;
            let text_width = advance * text.chars().count() as f64;
            let (width, height) = placement
                .extent
                .map(|(width, height)| (width.max(text_width), height.max(font_size)))
                .unwrap_or((text_width, font_size));
            let box_x = textbox_x(&placement, text_width);
            if placement.pos_y.is_none() && placement.align_v.is_none() {
                box_y = textbox_y(&placement, cursor_y, height);
            }
            let bbox = Rect::new(box_x, box_y, width, height);
            let font_resource = style
                .font_family
                .clone()
                .or_else(|| {
                    style
                        .font_theme
                        .as_deref()
                        .and_then(|token| styles.theme.resolve(token))
                })
                .map(|family| intern_font(resources, family));
            let (red, green, blue) = style.color.unwrap_or((0.0, 0.0, 0.0));
            let glyphs = text
                .chars()
                .enumerate()
                .map(|(index, character)| Glyph {
                    bbox: Rect::new(box_x + index as f64 * advance, box_y, advance, font_size),
                    origin: Point {
                        x: box_x + index as f64 * advance,
                        y: box_y + font_size * 0.8,
                    },
                    character,
                    advance,
                    resource: font_resource.clone(),
                })
                .collect();
            blocks.push(Block {
                bbox,
                kind: BlockKind::Text(text.clone()),
                lines: vec![Line {
                    bbox,
                    baseline: box_y + font_size * 0.8,
                    glyphs,
                    text,
                    style: Style {
                        font: font_resource,
                        font_size,
                        color: Color { red, green, blue },
                        ..Style::default()
                    },
                }],
                reading_order: blocks.len() as u32,
            });
            box_y += height.max(font_size) + 2.0;
            if !placement.anchor {
                cursor_y = box_y;
            }
        }
    }
    *cursor_y_out = cursor_y;
}

#[derive(Default)]
struct FieldEvalState {
    seq_counters: HashMap<String, usize>,
    heading_counts: HashMap<usize, usize>,
    seq_heading_markers: HashMap<(String, usize), usize>,
    losses: Vec<(String, String, String)>,
}

impl FieldEvalState {
    fn note_heading(&mut self, level: Option<usize>) {
        if let Some(level) = level {
            *self.heading_counts.entry(level).or_insert(0) += 1;
        }
    }

    fn heading_marker(&self, level: usize) -> usize {
        self.heading_counts
            .iter()
            .filter(|(heading, _)| **heading <= level)
            .map(|(_, count)| *count)
            .sum()
    }

    fn record_cached(&mut self, instr: &str, cached: &str) {
        self.losses.push((
            "docx_field_cached".to_owned(),
            instr.to_owned(),
            cached.to_owned(),
        ));
    }

    fn record_switch(&mut self, instr: &str, detail: &str) {
        self.losses.push((
            "docx_field_switch_ignored".to_owned(),
            instr.to_owned(),
            detail.to_owned(),
        ));
    }
}

#[derive(Debug, Clone, PartialEq)]
enum IfToken {
    Quoted(String),
    Word(String),
    Op(String),
    LParen,
    RParen,
}

fn tokenize_if(text: &str) -> Option<Vec<IfToken>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == '"' {
            index += 1;
            let mut value = String::new();
            let mut closed = false;
            while index < chars.len() {
                if chars[index] == '"' {
                    if index + 1 < chars.len() && chars[index + 1] == '"' {
                        value.push('"');
                        index += 2;
                    } else {
                        index += 1;
                        closed = true;
                        break;
                    }
                } else {
                    value.push(chars[index]);
                    index += 1;
                }
            }
            if !closed {
                return None;
            }
            tokens.push(IfToken::Quoted(value));
            continue;
        }
        if ch == '(' {
            tokens.push(IfToken::LParen);
            index += 1;
            continue;
        }
        if ch == ')' {
            tokens.push(IfToken::RParen);
            index += 1;
            continue;
        }
        let rest: String = chars[index..].iter().collect();
        let mut matched_op = None;
        for operator in ["<=", ">=", "<>", "!=", "=", "<", ">"] {
            if rest.starts_with(operator) {
                matched_op = Some(operator);
                break;
            }
        }
        if let Some(operator) = matched_op {
            tokens.push(IfToken::Op(operator.to_owned()));
            index += operator.chars().count();
            continue;
        }
        let start = index;
        while index < chars.len() {
            let c = chars[index];
            if c.is_whitespace() || matches!(c, '(' | ')' | '"' | '=' | '<' | '>') {
                break;
            }
            index += 1;
        }
        if index == start {
            return None;
        }
        tokens.push(IfToken::Word(chars[start..index].iter().collect()));
    }
    Some(tokens)
}

struct IfParser {
    tokens: Vec<IfToken>,
    pos: usize,
}

impl IfParser {
    fn peek(&self) -> Option<&IfToken> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<IfToken> {
        let token = self.tokens.get(self.pos).cloned()?;
        self.pos += 1;
        Some(token)
    }

    fn peek_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(IfToken::Word(value)) if value.eq_ignore_ascii_case(word))
    }

    fn parse_expr(&mut self) -> Option<bool> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Option<bool> {
        let mut value = self.parse_and()?;
        while self.peek_word("OR") {
            self.next();
            let right = self.parse_and()?;
            value = value || right;
        }
        Some(value)
    }

    fn parse_and(&mut self) -> Option<bool> {
        let mut value = self.parse_not()?;
        while self.peek_word("AND") {
            self.next();
            let right = self.parse_not()?;
            value = value && right;
        }
        Some(value)
    }

    fn parse_not(&mut self) -> Option<bool> {
        if self.peek_word("NOT") {
            self.next();
            return Some(!self.parse_not()?);
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Option<bool> {
        if matches!(self.peek(), Some(IfToken::LParen)) {
            self.next();
            let value = self.parse_expr()?;
            if !matches!(self.next(), Some(IfToken::RParen)) {
                return None;
            }
            return Some(value);
        }
        let left = match self.next()? {
            IfToken::Quoted(value) | IfToken::Word(value) => value,
            _ => return None,
        };
        let operator = match self.next()? {
            IfToken::Op(operator) => operator,
            _ => return None,
        };
        let right = match self.next()? {
            IfToken::Quoted(value) | IfToken::Word(value) => value,
            _ => return None,
        };
        let left_num = left.parse::<f64>().ok();
        let right_num = right.parse::<f64>().ok();
        let ordering = if let (Some(a), Some(b)) = (left_num, right_num) {
            a.partial_cmp(&b)?
        } else {
            left.to_lowercase().cmp(&right.to_lowercase())
        };
        Some(match operator.as_str() {
            "=" => ordering == std::cmp::Ordering::Equal,
            "<>" | "!=" => ordering != std::cmp::Ordering::Equal,
            "<" => ordering == std::cmp::Ordering::Less,
            ">" => ordering == std::cmp::Ordering::Greater,
            "<=" => ordering != std::cmp::Ordering::Greater,
            ">=" => ordering != std::cmp::Ordering::Less,
            _ => return None,
        })
    }
}

fn evaluate_if_field(instr: &str) -> Option<String> {
    let trimmed = instr.trim();
    let rest = trimmed
        .strip_prefix("IF")
        .or_else(|| trimmed.strip_prefix("if"))?;
    let tokens = tokenize_if(rest)?;
    let mut parser = IfParser { tokens, pos: 0 };
    let result = parser.parse_expr()?;
    let mut results = Vec::new();
    while let Some(token) = parser.next() {
        match token {
            IfToken::Quoted(value) => results.push(value),
            _ => return None,
        }
    }
    if results.len() != 2 {
        return None;
    }
    Some(if result {
        results[0].clone()
    } else {
        results[1].clone()
    })
}

fn evaluate_seq_field(instr: &str, state: &mut FieldEvalState) -> Option<String> {
    let mut parts = instr.split_whitespace();
    let head = parts.next()?;
    if !head.eq_ignore_ascii_case("SEQ") {
        return None;
    }
    let identifier = parts.next()?.trim_matches('"').to_ascii_lowercase();
    let mut reset = None;
    let mut heading_level = None;
    let mut roman = false;
    let mut alphabet = false;
    let mut hidden = false;
    let mut repeat = false;
    let mut unsupported = false;
    while let Some(token) = parts.next() {
        match token.to_ascii_lowercase().as_str() {
            "\\*" => match parts.next()?.to_ascii_uppercase().as_str() {
                "ARABIC" => {}
                "ROMAN" => roman = true,
                "ALPHABET" => alphabet = true,
                _ => unsupported = true,
            },
            "\\r" => {
                let value = parts.next()?;
                match value.parse::<usize>() {
                    Ok(number) if number > 0 => reset = Some(number),
                    _ => return None,
                }
            }
            "\\s" => {
                let value = parts.next()?;
                match value.parse::<usize>() {
                    Ok(level) if level >= 1 => heading_level = Some(level),
                    _ => return None,
                }
            }
            "\\h" => hidden = true,
            "\\c" => repeat = true,
            "\\n" => {}
            _ => {
                state.record_switch(instr, "unsupported SEQ field switch");
                unsupported = true;
            }
        }
    }
    if unsupported {
        return None;
    }
    let marker_changed = if let Some(level) = heading_level {
        let marker = state.heading_marker(level);
        let key = (identifier.clone(), level);
        let changed = state
            .seq_heading_markers
            .get(&key)
            .is_some_and(|previous| *previous != marker);
        state.seq_heading_markers.insert(key, marker);
        changed
    } else {
        false
    };
    let value = if repeat {
        *state.seq_counters.get(&identifier).unwrap_or(&1)
    } else {
        if marker_changed {
            state.seq_counters.insert(identifier.clone(), 0);
        }
        let entry = state.seq_counters.entry(identifier).or_insert(0);
        if let Some(reset) = reset {
            *entry = reset.saturating_sub(1);
        }
        *entry += 1;
        *entry
    };
    Some(if hidden {
        String::new()
    } else if roman {
        to_roman(value as u64)
    } else if alphabet {
        to_letters(value as u64)
    } else {
        value.to_string()
    })
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn current_utc_datetime() -> Option<(i64, u32, u32, u32, u32, u32)> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    let day_seconds = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Some((
        year,
        month,
        day,
        (day_seconds / 3600) as u32,
        ((day_seconds % 3600) / 60) as u32,
        (day_seconds % 60) as u32,
    ))
}

fn current_utc_weekday() -> Option<usize> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    Some(((days + 4).rem_euclid(7)) as usize)
}

fn format_date_pattern_info(pattern: &str) -> Option<(String, bool)> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const MONTHS_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const WEEKDAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let (year, month, day, hour, minute, second) = current_utc_datetime()?;
    let weekday = current_utc_weekday()?;
    let month_index = (month as usize).saturating_sub(1).min(11);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut used_time = false;
    let mut index = 0usize;
    while index < chars.len() {
        let rest: String = chars[index..].iter().collect();
        if rest.starts_with("AM/PM") || rest.starts_with("am/pm") {
            used_time = true;
            out.push_str(if hour < 12 { "AM" } else { "PM" });
            index += 5;
            continue;
        }
        if rest.starts_with("A/P") || rest.starts_with("a/p") {
            used_time = true;
            out.push_str(if hour < 12 { "A" } else { "P" });
            index += 3;
            continue;
        }
        let ch = chars[index];
        if matches!(ch, 'y' | 'M' | 'd' | 'H' | 'h' | 'm' | 's') {
            let mut run = 0usize;
            while index + run < chars.len() && chars[index + run] == ch {
                run += 1;
            }
            if matches!(ch, 'H' | 'h' | 'm' | 's') {
                used_time = true;
            }
            match ch {
                'y' => {
                    if run >= 4 {
                        out.push_str(&format!("{year:04}"));
                    } else {
                        out.push_str(&format!("{:02}", year.rem_euclid(100)));
                    }
                }
                'M' => match run {
                    4.. => out.push_str(MONTHS[month_index]),
                    3 => out.push_str(MONTHS_SHORT[month_index]),
                    2 => out.push_str(&format!("{month:02}")),
                    _ => out.push_str(&month.to_string()),
                },
                'd' => match run {
                    4.. => out.push_str(WEEKDAYS[weekday]),
                    3 => out.push_str(WEEKDAYS_SHORT[weekday]),
                    2 => out.push_str(&format!("{day:02}")),
                    _ => out.push_str(&day.to_string()),
                },
                'H' => {
                    if run >= 2 {
                        out.push_str(&format!("{hour:02}"));
                    } else {
                        out.push_str(&hour.to_string());
                    }
                }
                'h' => {
                    let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                    if run >= 2 {
                        out.push_str(&format!("{hour12:02}"));
                    } else {
                        out.push_str(&hour12.to_string());
                    }
                }
                'm' => {
                    if run >= 2 {
                        out.push_str(&format!("{minute:02}"));
                    } else {
                        out.push_str(&minute.to_string());
                    }
                }
                's' => {
                    if run >= 2 {
                        out.push_str(&format!("{second:02}"));
                    } else {
                        out.push_str(&second.to_string());
                    }
                }
                _ => {}
            }
            index += run;
        } else {
            out.push(ch);
            index += 1;
        }
    }
    Some((out, used_time))
}

#[cfg(test)]
fn format_date_pattern(pattern: &str) -> Option<String> {
    format_date_pattern_info(pattern).map(|(display, _)| display)
}

fn evaluate_date_field(instr: &str) -> Option<(String, bool)> {
    let pattern = if let Some(position) = instr.find("\\@") {
        let rest = instr[position + 2..].trim_start();
        let mut chars = rest.chars();
        if chars.next()? != '"' {
            return None;
        }
        let mut pattern = String::new();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '"' {
                if chars.clone().next() == Some('"') {
                    pattern.push('"');
                    chars.next();
                } else {
                    closed = true;
                    break;
                }
            } else {
                pattern.push(ch);
            }
        }
        if !closed {
            return None;
        }
        pattern
    } else {
        "yyyy-MM-dd".to_owned()
    };
    format_date_pattern_info(&pattern)
}

fn evaluate_field_display(
    kind: &str,
    instr: &str,
    cached: &str,
    state: &mut FieldEvalState,
) -> String {
    match kind {
        "SEQ" => match evaluate_seq_field(instr, state) {
            Some(display) => display,
            None => {
                state.record_cached(instr, cached);
                cached.to_owned()
            }
        },
        "IF" => match evaluate_if_field(instr) {
            Some(display) => display,
            None => {
                state.record_cached(instr, cached);
                cached.to_owned()
            }
        },
        "DATE" => match evaluate_date_field(instr) {
            Some((display, used_time)) => {
                if used_time {
                    state.losses.push((
                        "docx_date_timezone_utc".to_owned(),
                        instr.to_owned(),
                        "DATE time fields evaluated in UTC".to_owned(),
                    ));
                }
                display
            }
            None => {
                state.record_cached(instr, cached);
                cached.to_owned()
            }
        },
        _ => {
            state.record_cached(instr, cached);
            cached.to_owned()
        }
    }
}

fn evaluate_field_token(
    kind: &str,
    instr: &str,
    cached: &str,
    state: &mut FieldEvalState,
) -> String {
    let display = evaluate_field_display(kind, instr, cached, state);
    field_token(kind, instr.trim(), &display)
}

fn convert_docx(bytes: &[u8]) -> Result<(IrDocument, Vec<DocxWarning>), DocxError> {
    let package = DocxPackage::parse(bytes)?;
    let xml = roxmltree::Document::parse(&package.document_xml)
        .map_err(|error| DocxError::Xml(error.to_string()))?;
    let mut styles = match package.styles_xml.as_deref() {
        Some(styles) => parse_styles(styles)?,
        None => Styles::default(),
    };
    if let Some(theme_xml) = package.theme_xml.as_deref() {
        styles.theme = parse_theme(theme_xml)?;
    }
    let numbering = match package.numbering_xml.as_deref() {
        Some(numbering) => parse_numbering(numbering)?,
        None => Numbering::default(),
    };
    let relationships = match package.document_rels_xml.as_deref() {
        Some(rels) => parse_document_rels(rels)?,
        None => HashMap::new(),
    };
    let body = xml
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "body")
        .ok_or(DocxError::MissingBody)?;
    let mut blocks = Vec::new();
    let mut resources = Vec::new();
    let mut annotations: Vec<Annotation> = Vec::new();
    let mut warnings: Vec<DocxWarning> = Vec::new();
    let mut list_counters = HashMap::new();
    let mut field_state = FieldEvalState::default();
    let mut cursor_y = 72.0;
    let existing_aux_parts: HashSet<String> = package
        .headers
        .iter()
        .chain(package.footers.iter())
        .map(|part| part.name.clone())
        .collect();
    let mut raw_sections: Vec<(Option<usize>, roxmltree::Node<'_, '_>)> = Vec::new();
    for node in body.children() {
        if !node.is_element() {
            continue;
        }
        let body_tag = node.tag_name().name();
        if body_tag == "sectPr" {
            raw_sections.push((None, node));
            continue;
        }
        if !matches!(body_tag, "p" | "tbl" | "sectPr") {
            let warning = DocxWarning::UnknownBodyElement(body_tag.to_owned());
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        for run in node.descendants().filter(|descendant| {
            descendant.is_element()
                && descendant.tag_name().name() == "r"
                && is_wordprocessingml(*descendant)
        }) {
            for child in run.children().filter(|child| child.is_element()) {
                let name = child.tag_name().name();
                if !matches!(
                    name,
                    "rPr"
                        | "t"
                        | "tab"
                        | "br"
                        | "drawing"
                        | "pict"
                        | "fldChar"
                        | "instrText"
                        | "lastRenderedPageBreak"
                        | "sym"
                        | "noBreakHyphen"
                        | "softHyphen"
                        | "delText"
                        | "rPrChange"
                        | "footnoteReference"
                        | "endnoteReference"
                        | "commentReference"
                ) {
                    let warning = DocxWarning::UnsupportedRunChild(name.to_owned());
                    if !warnings.contains(&warning) {
                        warnings.push(warning);
                    }
                }
            }
        }
        if body_tag == "tbl" {
            emit_table(node, &styles, &mut resources, &mut blocks, &mut cursor_y);
            emit_textbox_blocks(
                node,
                &styles,
                &mut resources,
                &mut blocks,
                &mut cursor_y,
                &mut field_state.losses,
            );
            continue;
        }
        if body_tag != "p" {
            continue;
        }
        let mut base_props = styles.defaults.clone();
        let mut paragraph_number: Option<(String, String)> = None;
        let mut heading_level: Option<usize> = None;
        if let Some(paragraph_props) = child_element(node, "pPr") {
            if let Some(style_node) = child_element(paragraph_props, "pStyle") {
                if let Some(style_id) = attr_value(style_node, "val") {
                    if styles.props.contains_key(&style_id)
                        || styles.based_on.contains_key(&style_id)
                    {
                        base_props = base_props.merge(&styles.resolved_props(&style_id));
                    }
                    if let Some(link) = styles.resolved_numbering(&style_id) {
                        paragraph_number = Some(link);
                    }
                    heading_level = styles.resolved_outline_level(&style_id);
                }
            }
            if let Some(level) = child_element(paragraph_props, "outlineLvl")
                .and_then(|outline| attr_value(outline, "val"))
                .and_then(|value| value.parse::<usize>().ok())
            {
                heading_level = Some(level + 1);
            }
            if let Some(rpr) = child_element(paragraph_props, "rPr") {
                base_props = base_props.merge(&parse_run_props(rpr));
            }
            if let Some(num_pr) = child_element(paragraph_props, "numPr") {
                if let Some(link) = parse_num_pr(num_pr) {
                    paragraph_number = Some(link);
                }
            }
        }
        field_state.note_heading(heading_level);
        let mut field_nodes: Vec<(usize, usize, String)> = Vec::new();
        for descendant in node
            .descendants()
            .filter(|descendant| descendant.is_element() && is_wordprocessingml(*descendant))
        {
            if field_nodes.iter().any(|(start, end, _)| {
                descendant.range().start >= *start && descendant.range().end <= *end
            }) {
                continue;
            }
            let name = descendant.tag_name().name();
            if name == "fldSimple" {
                let instr = attr_value(descendant, "instr").unwrap_or_default();
                if let Some(kind) = field_kind_for(&instr) {
                    let display = descendant_text(descendant);
                    field_nodes.push((
                        descendant.range().start,
                        descendant.range().end,
                        evaluate_field_token(kind, &instr, &display, &mut field_state),
                    ));
                }
            } else if name == "hyperlink" {
                let Some(rid) = attr_value(descendant, "id") else {
                    continue;
                };
                let Some(url) = relationships.get(&rid) else {
                    continue;
                };
                if !url.starts_with("http://")
                    && !url.starts_with("https://")
                    && !url.starts_with("mailto:")
                {
                    continue;
                }
                let display = descendant_text(descendant);
                let instr = format!("HYPERLINK \"{url}\"");
                field_nodes.push((
                    descendant.range().start,
                    descendant.range().end,
                    field_token("HYPERLINK", &instr, &display),
                ));
            }
        }
        struct ActiveField {
            start: usize,
            instr: String,
            display: String,
            kind: Option<&'static str>,
            in_result: bool,
        }
        let mut field_stack: Vec<ActiveField> = Vec::new();
        let mut skip_until = 0usize;
        for descendant in node
            .descendants()
            .filter(|descendant| descendant.is_element() && is_wordprocessingml(*descendant))
        {
            if descendant.range().start < skip_until {
                continue;
            }
            let name = descendant.tag_name().name();
            if name == "fldSimple" && !field_stack.is_empty() {
                let instr = attr_value(descendant, "instr").unwrap_or_default();
                let cached = descendant_text(descendant);
                let display = if let Some(kind) = field_kind_for(&instr) {
                    evaluate_field_display(kind, &instr, &cached, &mut field_state)
                } else {
                    cached
                };
                if let Some(parent) = field_stack.last_mut() {
                    if parent.in_result {
                        parent.display.push_str(&display);
                    } else {
                        parent.instr.push_str(&display);
                        if parent.kind.is_none() {
                            parent.kind = field_kind_for(&parent.instr);
                        }
                    }
                }
                skip_until = descendant.range().end;
                continue;
            }
            match name {
                "fldChar" => match attr_value(descendant, "fldCharType").as_deref() {
                    Some("begin") => {
                        let start = ancestor_run(descendant)
                            .map_or(descendant.range().start, |run| run.range().start);
                        field_stack.push(ActiveField {
                            start,
                            instr: String::new(),
                            display: String::new(),
                            kind: None,
                            in_result: false,
                        });
                    }
                    Some("separate") => {
                        if let Some(frame) = field_stack.last_mut() {
                            frame.in_result = true;
                        }
                    }
                    Some("end") => {
                        if let Some(frame) = field_stack.pop() {
                            let end =
                                ancestor_run(descendant).map_or(frame.start, |run| run.range().end);
                            if let Some(kind) = frame.kind {
                                let display = evaluate_field_display(
                                    kind,
                                    &frame.instr,
                                    &frame.display,
                                    &mut field_state,
                                );
                                if let Some(parent) = field_stack.last_mut() {
                                    if parent.in_result {
                                        parent.display.push_str(&display);
                                    } else {
                                        parent.instr.push_str(&display);
                                        if parent.kind.is_none() {
                                            parent.kind = field_kind_for(&parent.instr);
                                        }
                                    }
                                } else {
                                    field_nodes.push((
                                        frame.start,
                                        end,
                                        field_token(kind, frame.instr.trim(), &display),
                                    ));
                                }
                            } else if let Some(parent) = field_stack.last_mut() {
                                if parent.in_result {
                                    parent.display.push_str(&frame.display);
                                } else {
                                    parent.instr.push_str(&frame.display);
                                    if parent.kind.is_none() {
                                        parent.kind = field_kind_for(&parent.instr);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                },
                "instrText" => {
                    if let Some(frame) = field_stack.last_mut()
                        && let Some(text) = descendant.text()
                    {
                        frame.instr.push_str(text);
                        if frame.kind.is_none() {
                            frame.kind = field_kind_for(&frame.instr);
                        }
                    }
                }
                "t" => {
                    if let Some(frame) = field_stack.last_mut()
                        && frame.kind.is_some()
                        && frame.in_result
                        && let Some(text) = descendant.text()
                    {
                        frame.display.push_str(text);
                    }
                }
                _ => {}
            }
        }
        let mut filtered_field_nodes = Vec::new();
        for (index, (start, end, token)) in field_nodes.iter().enumerate() {
            let nested =
                field_nodes
                    .iter()
                    .enumerate()
                    .any(|(other, (outer_start, outer_end, _))| {
                        other != index
                            && start >= outer_start
                            && end <= outer_end
                            && (outer_start < start || outer_end > end)
                    });
            if !nested {
                filtered_field_nodes.push((*start, *end, token.clone()));
            }
        }
        field_nodes = filtered_field_nodes;
        let mut keyed_runs: Vec<(usize, String, RunProps)> = node
            .descendants()
            .filter(|descendant| {
                descendant.is_element()
                    && descendant.tag_name().name() == "r"
                    && is_wordprocessingml(*descendant)
                    && !is_inside_textbox(*descendant, node)
                    && !field_nodes.iter().any(|(start, end, _)| {
                        descendant.range().start >= *start && descendant.range().end <= *end
                    })
            })
            .filter_map(|run| {
                let run_text = run_text_with_references(run);
                if run_text.is_empty() {
                    return None;
                }
                let mut run_props = base_props.clone();
                if let Some(rpr) = child_element(run, "rPr") {
                    run_props = run_props.merge(&parse_run_props(rpr));
                }
                Some((run.range().start, run_text, run_props))
            })
            .collect();
        for (start, _, token) in &field_nodes {
            keyed_runs.push((*start, token.clone(), base_props.clone()));
        }
        keyed_runs.sort_by_key(|(start, _, _)| *start);
        let mut runs: Vec<(String, RunProps)> = keyed_runs
            .into_iter()
            .map(|(_, text, props)| (text, props))
            .collect();
        let math_items = collect_math_items(node, &package.document_xml);
        if runs.is_empty() {
            let fallback_text = node
                .descendants()
                .filter(|descendant| {
                    descendant.is_element()
                        && descendant.tag_name().name() == "t"
                        && is_wordprocessingml(*descendant)
                        && !is_inside_textbox(*descendant, node)
                })
                .filter_map(|text_node| text_node.text())
                .collect::<String>();
            if fallback_text.is_empty() {
                if math_items.is_empty() {
                    emit_paragraph_drawings(
                        node,
                        &relationships,
                        &mut resources,
                        &mut blocks,
                        &mut cursor_y,
                    );
                    emit_textbox_blocks(
                        node,
                        &styles,
                        &mut resources,
                        &mut blocks,
                        &mut cursor_y,
                        &mut field_state.losses,
                    );
                    if let Some(sect_pr) = child_element(node, "pPr")
                        .and_then(|properties| child_element(properties, "sectPr"))
                    {
                        raw_sections.push((Some(blocks.len()), sect_pr));
                    }
                    continue;
                }
            } else {
                runs.push((fallback_text, base_props));
            }
        }
        if !runs.is_empty() {
            if let Some((num_id, ilvl)) = paragraph_number {
                if let Some(prefix) = numbering.prefix(&num_id, &ilvl, &mut list_counters) {
                    if !prefix.is_empty() {
                        if let Some((first_text, _)) = runs.first_mut() {
                            *first_text = format!("{prefix} {first_text}");
                        }
                    }
                }
            }
        }
        let max_font_size = runs
            .iter()
            .map(|(_, props)| {
                props
                    .size_half_points
                    .map(|value| value / 2.0)
                    .unwrap_or(12.0)
            })
            .fold(0.0f64, f64::max)
            .max(1.0);
        let baseline = cursor_y + max_font_size * 0.8;
        let mut x = 72.0;
        let mut lines = Vec::new();
        let mut text = String::new();
        for (run_text, props) in runs {
            let font_size = props
                .size_half_points
                .map(|value| value / 2.0)
                .unwrap_or(12.0);
            let advance = font_size * 0.5;
            let (red, green, blue) = props.color.unwrap_or((0.0, 0.0, 0.0));
            let font_resource = props
                .font_family
                .clone()
                .or_else(|| {
                    props
                        .font_theme
                        .as_deref()
                        .and_then(|token| styles.theme.resolve(token))
                })
                .map(|family| intern_font(&mut resources, family));
            let width = advance * run_text.chars().count() as f64;
            let bbox = Rect::new(x, cursor_y, width, font_size);
            let glyphs = run_text
                .chars()
                .enumerate()
                .map(|(index, character)| Glyph {
                    bbox: Rect::new(x + index as f64 * advance, cursor_y, advance, font_size),
                    origin: Point {
                        x: x + index as f64 * advance,
                        y: baseline,
                    },
                    character,
                    advance,
                    resource: font_resource.clone(),
                })
                .collect();
            text.push_str(&run_text);
            lines.push(Line {
                bbox,
                baseline,
                glyphs,
                text: run_text,
                style: Style {
                    font: font_resource,
                    font_size,
                    color: Color { red, green, blue },
                    ..Style::default()
                },
            });
            x += width;
        }
        if !text.is_empty() || !lines.is_empty() {
            blocks.push(Block {
                bbox: Rect::new(72.0, cursor_y, x - 72.0, max_font_size),
                kind: BlockKind::Text(text),
                lines,
                reading_order: blocks.len() as u32,
            });
            cursor_y += max_font_size * 1.2;
        }
        for (formula_text, display, raw) in math_items {
            let width = 12.0 * 0.5 * formula_text.chars().count() as f64;
            let bbox = Rect::new(72.0, cursor_y, width.max(12.0), 12.0);
            blocks.push(Block {
                bbox,
                kind: BlockKind::Formula(FormulaNode {
                    text: formula_text,
                    display,
                    source: FormulaSource::Omml,
                    raw,
                }),
                lines: Vec::new(),
                reading_order: blocks.len() as u32,
            });
            cursor_y += 20.0;
        }
        emit_paragraph_drawings(
            node,
            &relationships,
            &mut resources,
            &mut blocks,
            &mut cursor_y,
        );
        emit_textbox_blocks(
            node,
            &styles,
            &mut resources,
            &mut blocks,
            &mut cursor_y,
            &mut field_state.losses,
        );
        if let Some(sect_pr) =
            child_element(node, "pPr").and_then(|properties| child_element(properties, "sectPr"))
        {
            raw_sections.push((Some(blocks.len()), sect_pr));
        }
    }
    let sections: Vec<DocxSection> = raw_sections
        .into_iter()
        .map(|(break_after_block, sect_pr)| {
            let mut headers = Vec::new();
            let mut footers = Vec::new();
            for child in sect_pr.children().filter(|node| node.is_element()) {
                let kind = child.tag_name().name();
                if kind != "headerReference" && kind != "footerReference" {
                    continue;
                }
                let ref_type = attr_value(child, "type").unwrap_or_else(|| "default".to_owned());
                let Some(rid) = attr_value(child, "id") else {
                    continue;
                };
                let Some(target) = relationships.get(&rid).cloned() else {
                    continue;
                };
                if !existing_aux_parts.contains(&target) {
                    continue;
                }
                if kind == "headerReference" {
                    headers.push((ref_type, target));
                } else {
                    footers.push((ref_type, target));
                }
            }
            let pg_sz = child_element(sect_pr, "pgSz")
                .map(element_attributes)
                .unwrap_or_default();
            let pg_mar = child_element(sect_pr, "pgMar")
                .map(element_attributes)
                .unwrap_or_default();
            let cols = child_element(sect_pr, "cols")
                .map(element_attributes)
                .unwrap_or_default();
            let col_items = child_element(sect_pr, "cols")
                .map(|cols| {
                    cols.children()
                        .filter(|node| node.is_element() && node.tag_name().name() == "col")
                        .map(element_attributes)
                        .collect()
                })
                .unwrap_or_default();
            let section_type =
                child_element(sect_pr, "type").and_then(|node| attr_value(node, "val"));
            let title_pg = child_element(sect_pr, "titlePg").is_some();
            DocxSection {
                break_after_block,
                section_type,
                title_pg,
                even_and_odd_headers: package.even_and_odd_headers,
                col_items,
                headers,
                footers,
                pg_sz,
                pg_mar,
                cols,
            }
        })
        .collect();
    let has_section_layout = sections.iter().any(|section| {
        !section.headers.is_empty()
            || !section.footers.is_empty()
            || !section.pg_sz.is_empty()
            || !section.pg_mar.is_empty()
            || !section.cols.is_empty()
    });
    if !sections.is_empty() && (has_section_layout || sections.len() > 1) {
        annotations.push(Annotation {
            page: 0,
            kind: AnnotationKind::Other,
            rect: Rect::default(),
            contents: sections_to_json(&sections),
            alt: Some("docx-sections".to_owned()),
            block: None,
            resource: None,
        });
    }
    for (section_index, section) in sections.iter().enumerate() {
        for (reference_type, part) in &section.headers {
            annotations.push(Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: part.clone(),
                alt: Some(format!("docx-header-ref:{section_index}:{reference_type}")),
                block: None,
                resource: None,
            });
        }
        for (reference_type, part) in &section.footers {
            annotations.push(Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: part.clone(),
                alt: Some(format!("docx-footer-ref:{section_index}:{reference_type}")),
                block: None,
                resource: None,
            });
        }
    }
    // Auxiliary WordprocessingML parts (headers, footers, footnotes, endnotes,
    // comments) are appended in part order so their text is preserved in the
    // IR and reaches PDF/plain-text extraction.
    for auxiliary in package.auxiliary_paragraphs_with_meta_recording(&mut field_state.losses) {
        let part_name = auxiliary.part;
        let text = auxiliary.text;
        let font_size = 12.0;
        let advance = font_size * 0.5;
        let width = (advance * text.chars().count() as f64).max(12.0);
        let bbox = Rect::new(72.0, cursor_y, width, font_size);
        let block_index = blocks.len() as u32;
        blocks.push(Block {
            bbox,
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox,
                baseline: cursor_y + font_size * 0.8,
                glyphs: Vec::new(),
                text: text.clone(),
                style: Style {
                    font_size,
                    ..Style::default()
                },
            }],
            reading_order: block_index,
        });
        annotations.push(Annotation {
            page: 0,
            kind: AnnotationKind::Other,
            rect: bbox,
            contents: text,
            alt: Some(format!("docx-aux:{part_name}")),
            block: Some(block_index),
            resource: None,
        });
        if let Some(info) = auxiliary.info {
            annotations.push(Annotation {
                page: 0,
                kind: AnnotationKind::Other,
                rect: bbox,
                contents: info.to_json(),
                alt: Some(format!("docx-aux-info:{part_name}")),
                block: Some(block_index),
                resource: None,
            });
        }
        cursor_y += font_size * 1.2;
    }
    let total_blocks = blocks.len();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    if sections.is_empty() {
        ranges.push((0, total_blocks));
    } else {
        let mut start = 0usize;
        for (index, section) in sections.iter().enumerate() {
            let end = if index + 1 == sections.len() {
                total_blocks
            } else {
                section
                    .break_after_block
                    .unwrap_or(start)
                    .min(total_blocks)
                    .max(start)
            };
            ranges.push((start, end));
            start = end;
        }
    }
    for annotation in &mut annotations {
        if let Some(block_index) = annotation.block {
            let index = block_index as usize;
            if let Some((page_index, (start, _))) = ranges
                .iter()
                .enumerate()
                .find(|(_, (start, end))| index >= *start && index < *end)
            {
                annotation.page = page_index;
                annotation.block = Some((index - *start) as u32);
            }
        }
    }
    let mut remaining = blocks;
    let mut pages = Vec::with_capacity(ranges.len());
    for (page_index, (start, end)) in ranges.iter().enumerate() {
        let take = end.saturating_sub(*start).min(remaining.len());
        let mut page_blocks: Vec<Block> = remaining.drain(..take).collect();
        for (local_index, block) in page_blocks.iter_mut().enumerate() {
            block.reading_order = local_index as u32;
        }
        let (width, height) = sections
            .get(page_index)
            .map(section_page_size)
            .unwrap_or((595.0, 842.0));
        let reading_order = (0..page_blocks.len() as u32).collect();
        pages.push(Page {
            width,
            height,
            blocks: page_blocks,
            reading_order,
        });
    }
    Ok((
        IrDocument {
            pages,
            resources,
            annotations,
            source_format: pagella_ir::source::SourceFormat::Docx,
            losses: {
                let mut losses = pagella_ir::source::ConversionLoss::default();
                for (kind, instr, cached) in field_state.losses {
                    let message = if kind == "docx_field_cached" {
                        format!("field kept cached display: {instr} => {cached}")
                    } else {
                        format!("{cached}: {instr}")
                    };
                    losses.record(&kind, Some("word/document.xml"), message);
                }
                losses
            },
        },
        warnings,
    ))
}

/// Metadata attached to an auxiliary paragraph (footnote/endnote/comment).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DocxAuxInfo {
    pub(crate) id: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) date: Option<String>,
    pub(crate) initials: Option<String>,
}

impl DocxAuxInfo {
    pub(crate) fn is_empty(&self) -> bool {
        self.id.is_none() && self.author.is_none() && self.date.is_none() && self.initials.is_none()
    }

    pub(crate) fn to_json(&self) -> String {
        let mut object = serde_json::Map::new();
        if let Some(id) = &self.id {
            object.insert("id".to_owned(), serde_json::Value::String(id.clone()));
        }
        if let Some(author) = &self.author {
            object.insert(
                "author".to_owned(),
                serde_json::Value::String(author.clone()),
            );
        }
        if let Some(date) = &self.date {
            object.insert("date".to_owned(), serde_json::Value::String(date.clone()));
        }
        if let Some(initials) = &self.initials {
            object.insert(
                "initials".to_owned(),
                serde_json::Value::String(initials.clone()),
            );
        }
        serde_json::Value::Object(object).to_string()
    }

    pub(crate) fn from_json(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let object = value.as_object()?;
        let field = |name: &str| {
            object
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        Some(Self {
            id: field("id"),
            author: field("author"),
            date: field("date"),
            initials: field("initials"),
        })
    }
}

/// One WordprocessingML section definition (headers/footers and break site).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DocxSection {
    /// Number of body blocks emitted before this section break.
    pub(crate) break_after_block: Option<usize>,
    /// `w:type/@w:val` (`nextPage`, `continuous`, `evenPage`, `oddPage`).
    pub(crate) section_type: Option<String>,
    /// Whether the section sets `w:titlePg`.
    pub(crate) title_pg: bool,
    /// Whether `word/settings.xml` enables `w:evenAndOddHeaders`.
    pub(crate) even_and_odd_headers: bool,
    /// Child `w:col` attribute lists for unequal-width columns.
    pub(crate) col_items: Vec<Vec<(String, String)>>,
    /// `(w:type, part path)` header references in source order.
    pub(crate) headers: Vec<(String, String)>,
    /// `(w:type, part path)` footer references in source order.
    pub(crate) footers: Vec<(String, String)>,
    /// Ordered `w:pgSz` attributes.
    pub(crate) pg_sz: Vec<(String, String)>,
    /// Ordered `w:pgMar` attributes.
    pub(crate) pg_mar: Vec<(String, String)>,
    /// Ordered `w:cols` attributes.
    pub(crate) cols: Vec<(String, String)>,
}

pub(crate) fn sections_to_json(sections: &[DocxSection]) -> String {
    let values: Vec<serde_json::Value> = sections
        .iter()
        .map(|section| {
            let mut object = serde_json::Map::new();
            if let Some(break_after) = section.break_after_block {
                object.insert(
                    "break_after_block".to_owned(),
                    serde_json::Value::from(break_after),
                );
            }
            if let Some(section_type) = &section.section_type {
                object.insert(
                    "type".to_owned(),
                    serde_json::Value::String(section_type.clone()),
                );
            }
            if section.title_pg {
                object.insert("title_pg".to_owned(), serde_json::Value::Bool(true));
            }
            if section.even_and_odd_headers {
                object.insert(
                    "even_and_odd_headers".to_owned(),
                    serde_json::Value::Bool(true),
                );
            }
            if !section.col_items.is_empty() {
                object.insert(
                    "col_items".to_owned(),
                    serde_json::Value::Array(
                        section
                            .col_items
                            .iter()
                            .map(|attrs| {
                                serde_json::Value::Array(
                                    attrs
                                        .iter()
                                        .map(|(name, value)| serde_json::json!([name, value]))
                                        .collect(),
                                )
                            })
                            .collect(),
                    ),
                );
            }
            object.insert(
                "headers".to_owned(),
                serde_json::Value::Array(
                    section
                        .headers
                        .iter()
                        .map(|(kind, part)| serde_json::json!([kind, part]))
                        .collect(),
                ),
            );
            object.insert(
                "footers".to_owned(),
                serde_json::Value::Array(
                    section
                        .footers
                        .iter()
                        .map(|(kind, part)| serde_json::json!([kind, part]))
                        .collect(),
                ),
            );
            for (key, attrs) in [
                ("pg_sz", &section.pg_sz),
                ("pg_mar", &section.pg_mar),
                ("cols", &section.cols),
            ] {
                if !attrs.is_empty() {
                    object.insert(
                        key.to_owned(),
                        serde_json::Value::Array(
                            attrs
                                .iter()
                                .map(|(name, value)| serde_json::json!([name, value]))
                                .collect(),
                        ),
                    );
                }
            }
            serde_json::Value::Object(object)
        })
        .collect();
    serde_json::Value::Array(values).to_string()
}

pub(crate) fn parse_sections_json(text: &str) -> Option<Vec<DocxSection>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let entries = value.as_array()?;
    let mut sections = Vec::new();
    for entry in entries {
        let object = entry.as_object()?;
        let mut section = DocxSection {
            break_after_block: object
                .get("break_after_block")
                .and_then(serde_json::Value::as_u64)
                .map(|value| value as usize),
            section_type: object
                .get("type")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            title_pg: object
                .get("title_pg")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            even_and_odd_headers: object
                .get("even_and_odd_headers")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            col_items: Vec::new(),
            headers: Vec::new(),
            footers: Vec::new(),
            pg_sz: Vec::new(),
            pg_mar: Vec::new(),
            cols: Vec::new(),
        };
        let parse_pairs = |key: &str| -> Option<Vec<(String, String)>> {
            let Some(items) = object.get(key) else {
                return Some(Vec::new());
            };
            let items = items.as_array()?;
            let mut pairs = Vec::new();
            for item in items {
                let pair = item.as_array()?;
                let name = pair.first()?.as_str()?.to_owned();
                let value = pair.get(1)?.as_str()?.to_owned();
                pairs.push((name, value));
            }
            Some(pairs)
        };
        section.headers = parse_pairs("headers")?;
        section.footers = parse_pairs("footers")?;
        section.pg_sz = parse_pairs("pg_sz")?;
        section.pg_mar = parse_pairs("pg_mar")?;
        section.cols = parse_pairs("cols")?;
        if let Some(items) = object
            .get("col_items")
            .and_then(serde_json::Value::as_array)
        {
            for item in items {
                let item = item.as_array()?;
                let mut attrs = Vec::new();
                for pair in item {
                    let pair = pair.as_array()?;
                    attrs.push((
                        pair.first()?.as_str()?.to_owned(),
                        pair.get(1)?.as_str()?.to_owned(),
                    ));
                }
                section.col_items.push(attrs);
            }
        }
        sections.push(section);
    }
    Some(sections)
}

pub(crate) struct AuxParagraph {
    pub(crate) part: String,
    pub(crate) text: String,
    pub(crate) info: Option<DocxAuxInfo>,
}

#[cfg(test)]
pub(crate) fn crafted_aux_docx() -> Vec<u8> {
    use std::io::Write as _;
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Section one body </w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t> end </w:t></w:r><w:r><w:commentReference w:id="2"/></w:r><w:fldSimple w:instr=" TOC \o &quot;1-3&quot; "><w:r><w:t>Table of Contents</w:t></w:r></w:fldSimple></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:footerReference w:type="default" r:id="rIdF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1200" w:bottom="1000" w:left="1200" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>Section two body </w:t></w:r><w:fldSimple w:instr=" REF _Ref123 \h "><w:r><w:t>Figure 1</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:hyperlink r:id="rIdLink"><w:r><w:t>Example</w:t></w:r></w:hyperlink><w:r><w:t> </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> REF _Ref456 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Section 1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:sectPr><w:headerReference w:type="first" r:id="rIdH2"/><w:footerReference w:type="first" r:id="rIdF2"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdH2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header2.xml"/><Relationship Id="rIdF1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/><Relationship Id="rIdF2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer2.xml"/><Relationship Id="rIdFn" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/><Relationship Id="rIdCm" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/><Relationship Id="rIdLink" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/doc" TargetMode="External"/></Relationships>"#;
    let header = |text: &str| {
        format!(
            r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#
        )
    };
    let footer = |text: &str| {
        format!(
            r#"<?xml version="1.0"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:ftr>"#
        )
    };
    let footnotes = r#"<?xml version="1.0"?><w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="1"><w:p><w:r><w:t>Footnote body</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let comments = r#"<?xml version="1.0"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="2" w:author="Alice" w:date="2026-01-02T03:04:05Z" w:initials="A"><w:p><w:r><w:t>Comment body</w:t></w:r></w:p></w:comment></w:comments>"#;
    let parts = [
        ("[Content_Types].xml", content_types.to_owned()),
        ("_rels/.rels", root_rels.to_owned()),
        ("word/document.xml", document.to_owned()),
        ("word/_rels/document.xml.rels", rels.to_owned()),
        (
            "word/header1.xml",
            header("Default Header Page {{PAGE}} of {{NUMPAGES}}"),
        ),
        ("word/header2.xml", header("First Header")),
        ("word/footer1.xml", footer("Default Footer")),
        ("word/footer2.xml", footer("First Footer")),
        ("word/footnotes.xml", footnotes.to_owned()),
        ("word/comments.xml", comments.to_owned()),
    ];
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in parts {
            zip.start_file(name, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const DOCUMENT_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p><w:p><w:r><w:t>World</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;

    fn docx_archive(document_xml: Option<&str>, styles_xml: Option<&str>) -> Vec<u8> {
        docx_archive_full(document_xml, styles_xml, None, None, None)
    }

    fn docx_archive_with_parts(
        document_xml: Option<&str>,
        styles_xml: Option<&str>,
        numbering_xml: Option<&str>,
    ) -> Vec<u8> {
        docx_archive_full(document_xml, styles_xml, numbering_xml, None, None)
    }

    fn docx_archive_full(
        document_xml: Option<&str>,
        styles_xml: Option<&str>,
        numbering_xml: Option<&str>,
        theme_xml: Option<&str>,
        document_rels_xml: Option<&str>,
    ) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("[Content_Types].xml", options)
                .expect("start content types");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
                )
                .expect("write content types");
            writer
                .start_file("_rels/.rels", options)
                .expect("start rels");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
                )
                .expect("write rels");
            if let Some(document_xml) = document_xml {
                writer
                    .start_file("word/document.xml", options)
                    .expect("start document");
                writer
                    .write_all(document_xml.as_bytes())
                    .expect("write document");
            }
            if let Some(styles_xml) = styles_xml {
                writer
                    .start_file("word/styles.xml", options)
                    .expect("start styles");
                writer
                    .write_all(styles_xml.as_bytes())
                    .expect("write styles");
            }
            if let Some(numbering_xml) = numbering_xml {
                writer
                    .start_file("word/numbering.xml", options)
                    .expect("start numbering");
                writer
                    .write_all(numbering_xml.as_bytes())
                    .expect("write numbering");
            }
            if let Some(theme_xml) = theme_xml {
                writer
                    .start_file("word/theme/theme1.xml", options)
                    .expect("start theme");
                writer.write_all(theme_xml.as_bytes()).expect("write theme");
            }
            if let Some(document_rels_xml) = document_rels_xml {
                writer
                    .start_file("word/_rels/document.xml.rels", options)
                    .expect("start document rels");
                writer
                    .write_all(document_rels_xml.as_bytes())
                    .expect("write document rels");
            }
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn reads_package_parts_and_converts_paragraphs_to_ir() {
        let bytes = docx_archive(Some(DOCUMENT_XML), None);
        let package = DocxPackage::parse(&bytes).expect("parse package");
        assert!(package.content_types.contains("word/document.xml"));
        assert!(package.rels.contains("officeDocument"));
        assert!(package.styles_xml.is_none());
        let ir = docx_to_ir(&bytes).expect("convert docx");
        assert_eq!(ir.pages.len(), 1);
        assert_eq!(ir.pages[0].width, 595.0);
        assert_eq!(ir.pages[0].height, 842.0);
        assert_eq!(ir.pages[0].reading_order, vec![0, 1]);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert_eq!(
            ir.pages[0].blocks[0].kind,
            BlockKind::Text("Hello".to_owned())
        );
        assert_eq!(
            ir.pages[0].blocks[1].kind,
            BlockKind::Text("World".to_owned())
        );
        assert_eq!(ir.pages[0].blocks[0].lines[0].glyphs.len(), 5);
        assert_eq!(ir.pages[0].blocks[0].lines[0].style.font_size, 12.0);
        assert!(ir.pages[0].blocks[0].bbox.y < ir.pages[0].blocks[1].bbox.y);
    }

    #[test]
    fn reports_missing_required_part() {
        let bytes = docx_archive(None, None);
        assert_eq!(
            DocxPackage::parse(&bytes),
            Err(DocxError::MissingPart("word/document.xml".to_owned()))
        );
    }

    #[test]
    fn applies_docdefaults_style_and_direct_run_properties() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Large"/></w:pPr><w:r><w:t>Styled</w:t></w:r></w:p><w:p><w:r><w:rPr><w:sz w:val="40"/><w:color w:val="0000FF"/></w:rPr><w:t>Direct</w:t></w:r></w:p><w:p><w:r><w:t>Default</w:t></w:r></w:p></w:body></w:document>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/><w:color w:val="000000"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:styleId="Large"><w:rPr><w:sz w:val="32"/><w:color w:val="FF0000"/></w:rPr></w:style></w:styles>"#;
        let bytes = docx_archive(Some(document), Some(styles));
        let ir = docx_to_ir(&bytes).expect("convert styled docx");
        let page = &ir.pages[0];
        assert_eq!(page.blocks.len(), 3);
        let styled = page.blocks[0].lines[0].style.clone();
        assert_eq!(styled.font_size, 16.0);
        assert_eq!(
            (styled.color.red, styled.color.green, styled.color.blue),
            (1.0, 0.0, 0.0)
        );
        let direct = page.blocks[1].lines[0].style.clone();
        assert_eq!(direct.font_size, 20.0);
        assert_eq!(
            (direct.color.red, direct.color.green, direct.color.blue),
            (0.0, 0.0, 1.0)
        );
        let default_style = page.blocks[2].lines[0].style.clone();
        assert_eq!(default_style.font_size, 11.0);
        assert_eq!(
            (
                default_style.color.red,
                default_style.color.green,
                default_style.color.blue
            ),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(
            styled.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "Calibri".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(ir.resources.len(), 1);
        assert_eq!(ir.resources[0].name, "Calibri");
    }

    #[test]
    fn applies_decimal_and_bullet_list_numbering() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Alpha</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Beta</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>Gamma</w:t></w:r></w:p></w:body></w:document>"#;
        let numbering = r#"<?xml version="1.0" encoding="UTF-8"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#;
        let bytes = docx_archive_with_parts(Some(document), None, Some(numbering));
        let package = DocxPackage::parse(&bytes).expect("parse numbered package");
        assert!(package.numbering_xml.is_some());
        let ir = docx_to_ir(&bytes).expect("convert numbered docx");
        let blocks = &ir.pages[0].blocks;
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].kind, BlockKind::Text("1. Alpha".to_owned()));
        assert_eq!(blocks[1].kind, BlockKind::Text("2. Beta".to_owned()));
        assert_eq!(blocks[2].kind, BlockKind::Text("• Gamma".to_owned()));
    }

    #[test]
    fn keeps_mixed_run_styles_within_one_paragraph() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:rPr><w:sz w:val="32"/></w:rPr><w:t>Big</w:t></w:r><w:r><w:rPr><w:sz w:val="20"/><w:color w:val="FF0000"/><w:rFonts w:ascii="Arial"/></w:rPr><w:t>Small</w:t></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("convert mixed runs");
        let block = &ir.pages[0].blocks[0];
        assert_eq!(block.kind, BlockKind::Text("BigSmall".to_owned()));
        assert_eq!(block.lines.len(), 2);
        assert_eq!(block.lines[0].text, "Big");
        assert_eq!(block.lines[0].style.font_size, 16.0);
        assert_eq!(block.lines[1].text, "Small");
        assert_eq!(block.lines[1].style.font_size, 10.0);
        assert_eq!(block.lines[1].style.color.red, 1.0);
        assert_eq!(
            block.lines[1].style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "Arial".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(block.lines[1].bbox.x, block.lines[0].bbox.x + 24.0);
        assert_eq!(block.lines[0].baseline, block.lines[1].baseline);
        assert_eq!(ir.resources.len(), 1);
    }

    #[test]
    fn resolves_style_based_on_chain_and_inherited_numbering() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>Inherited</w:t></w:r></w:p></w:body></w:document>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:styleId="Base"><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:rPr><w:sz w:val="32"/><w:color w:val="0000FF"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Child"><w:basedOn w:val="Base"/><w:rPr><w:color w:val="FF0000"/></w:rPr></w:style></w:styles>"#;
        let numbering = r#"<?xml version="1.0" encoding="UTF-8"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let bytes = docx_archive_with_parts(Some(document), Some(styles), Some(numbering));
        let ir = docx_to_ir(&bytes).expect("convert basedOn docx");
        let block = &ir.pages[0].blocks[0];
        assert_eq!(block.kind, BlockKind::Text("1. Inherited".to_owned()));
        let style = &block.lines[0].style;
        assert_eq!(style.font_size, 16.0);
        assert_eq!(style.color.red, 1.0);
        assert_eq!(style.color.blue, 0.0);
    }

    #[test]
    fn resolves_theme_fonts_from_ascii_theme_attributes() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Minor</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rFonts w:asciiTheme="majorHAnsi"/></w:rPr><w:t>Major</w:t></w:r></w:p></w:body></w:document>"#;
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#;
        let theme = r#"<?xml version="1.0" encoding="UTF-8"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:fontScheme name="Office"><a:majorFont><a:latin typeface="ThemeMajor"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="ThemeMinor"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
        let bytes = docx_archive_full(Some(document), Some(styles), None, Some(theme), None);
        let package = DocxPackage::parse(&bytes).expect("parse themed package");
        assert!(package.theme_xml.is_some());
        let ir = docx_to_ir(&bytes).expect("convert themed docx");
        assert_eq!(
            ir.pages[0].blocks[0].lines[0].style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "ThemeMinor".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(
            ir.pages[0].blocks[1].lines[0].style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "ThemeMajor".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(ir.resources.len(), 2);
    }

    #[test]
    fn renders_multilevel_numbering_and_resets_deeper_levels() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>OneA</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>OneB</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Two</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>TwoA</w:t></w:r></w:p></w:body></w:document>"#;
        let numbering = r#"<?xml version="1.0" encoding="UTF-8"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;
        let bytes = docx_archive_with_parts(Some(document), None, Some(numbering));
        let ir = docx_to_ir(&bytes).expect("convert multilevel docx");
        let texts: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .map(|block| match &block.kind {
                BlockKind::Text(text) => text.clone(),
                other => panic!("expected text block, got {other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            vec!["1. One", "1.1 OneA", "1.2 OneB", "2. Two", "2.1 TwoA"]
        );
    }

    #[test]
    fn converts_drawing_image_with_relationship_and_alt_text() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:drawing><wp:inline><wp:docPr id="1" name="Pic" descr="Alt text"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#;
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#;
        let bytes = docx_archive_full(Some(document), None, None, None, Some(rels));
        let package = DocxPackage::parse(&bytes).expect("parse image docx");
        assert!(package.document_rels_xml.is_some());
        let ir = docx_to_ir(&bytes).expect("convert image docx");
        assert_eq!(ir.pages[0].blocks.len(), 1);
        match &ir.pages[0].blocks[0].kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource,
                    &Some(ResourceRef {
                        kind: ResourceKind::Image,
                        name: "word/media/pic.png".to_owned(),
                        ..Default::default()
                    })
                );
                assert_eq!(alt.as_deref(), Some("Alt text"));
            }
            other => panic!("expected image block, got {other:?}"),
        }
        assert_eq!(ir.resources.len(), 1);
        assert_eq!(ir.resources[0].kind, ResourceKind::Image);
    }

    #[test]
    fn converts_vml_shape_style_to_image_bbox() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:pict><v:shape style="width:144pt;height:72pt"><v:imagedata r:id="rIdImg"/></v:shape></w:pict></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive_full(
            Some(document),
            None,
            None,
            None,
            Some(
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#,
            ),
        );
        let ir = docx_to_ir(&bytes).expect("convert vml shape");
        let image = ir.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Image { .. }))
            .expect("image block");
        assert_eq!(image.bbox.width, 144.0);
        assert_eq!(image.bbox.height, 72.0);
    }

    #[test]
    fn converts_drawing_extent_to_ir_image_bbox() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:drawing><wp:inline><wp:extent cx="1270000" cy="635000"/><wp:docPr id="1" name="Pic" descr="Alt text"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive_full(
            Some(document),
            None,
            None,
            None,
            Some(
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#,
            ),
        );
        let ir = docx_to_ir(&bytes).expect("convert drawing extent");
        let image = ir.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Image { .. }))
            .expect("image block");
        assert_eq!(image.bbox.width, 100.0);
        assert_eq!(image.bbox.height, 50.0);
    }

    #[test]
    fn converts_table_rows_columns_grid_span_and_cell_text() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2160"/><w:gridCol w:w="4320"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>Header</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("convert table docx");
        let blocks = &ir.pages[0].blocks;
        assert!(blocks.iter().any(|block| {
            block.kind
                == BlockKind::Table {
                    rows: 2,
                    columns: 2,
                    row_spans: vec![1, 0, 1, 1],
                    column_widths: vec![108.0, 216.0],
                }
        }));
        let texts: Vec<String> = blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Header", "A", "B"]);
    }

    fn docx_archive_extra(document_xml: &str, extra: &[(&str, &str)]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("[Content_Types].xml", options)
                .expect("start content types");
            writer
                .write_all(
                    br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
                )
                .expect("write content types");
            writer
                .start_file("_rels/.rels", options)
                .expect("start rels");
            writer
                .write_all(
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
                )
                .expect("write rels");
            writer
                .start_file("word/document.xml", options)
                .expect("start document");
            writer
                .write_all(document_xml.as_bytes())
                .expect("write document");
            for (name, xml) in extra {
                writer.start_file(*name, options).expect("start extra");
                writer.write_all(xml.as_bytes()).expect("write extra");
            }
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn reads_header_footer_footnote_endnote_and_comment_parts() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Body</w:t></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive_extra(
            document,
            &[
                (
                    "word/header1.xml",
                    r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Header Text</w:t></w:r></w:p></w:hdr>"#,
                ),
                (
                    "word/footer1.xml",
                    r#"<?xml version="1.0"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Footer Text</w:t></w:r></w:p></w:ftr>"#,
                ),
                (
                    "word/footnotes.xml",
                    r#"<?xml version="1.0"?><w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="1"><w:p><w:r><w:t>Footnote Text</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
                ),
                (
                    "word/endnotes.xml",
                    r#"<?xml version="1.0"?><w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:endnote w:id="1"><w:p><w:r><w:t>Endnote Text</w:t></w:r></w:p></w:endnote></w:endnotes>"#,
                ),
                (
                    "word/comments.xml",
                    r#"<?xml version="1.0"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="1"><w:p><w:r><w:t>Comment Text</w:t></w:r></w:p></w:comment></w:comments>"#,
                ),
            ],
        );
        let package = DocxPackage::parse(&bytes).expect("parse auxiliary parts");
        assert_eq!(package.headers.len(), 1);
        assert_eq!(package.headers[0].name, "word/header1.xml");
        assert_eq!(package.footers.len(), 1);
        assert_eq!(
            package.footnotes.as_ref().map(|part| part.name.as_str()),
            Some("word/footnotes.xml")
        );
        assert_eq!(
            package.endnotes.as_ref().map(|part| part.name.as_str()),
            Some("word/endnotes.xml")
        );
        assert_eq!(
            package.comments.as_ref().map(|part| part.name.as_str()),
            Some("word/comments.xml")
        );
        let paragraphs = package.auxiliary_paragraphs();
        let texts: Vec<&str> = paragraphs.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "Header Text",
                "Footer Text",
                "Footnote Text",
                "Endnote Text",
                "Comment Text"
            ]
        );
    }

    #[test]
    fn converts_omml_inline_and_display_formula_blocks() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body><w:p><w:r><w:t>Inline </w:t></w:r><m:oMath><m:r><m:t>x+1</m:t></m:r></m:oMath></w:p><w:p><m:oMathPara><m:oMath><m:r><m:t>a^2+b^2=c^2</m:t></m:r></m:oMath></m:oMathPara></w:p></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("convert omml docx");
        let blocks = &ir.pages[0].blocks;
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].kind, BlockKind::Text("Inline ".to_owned()));
        match &blocks[1].kind {
            BlockKind::Formula(formula) => {
                assert_eq!(formula.text, "x+1");
                assert!(!formula.display);
                assert_eq!(formula.source, FormulaSource::Omml);
                assert!(formula.raw.as_deref().unwrap_or("").contains("m:oMath"));
            }
            other => panic!("expected inline formula, got {other:?}"),
        }
        match &blocks[2].kind {
            BlockKind::Formula(formula) => {
                assert_eq!(formula.text, "a^2+b^2=c^2");
                assert!(formula.display);
                assert_eq!(formula.source, FormulaSource::Omml);
                assert!(formula.raw.as_deref().unwrap_or("").contains("oMathPara"));
            }
            other => panic!("expected display formula, got {other:?}"),
        }
    }

    #[test]
    fn reports_warnings_for_unknown_body_and_run_children() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:sdt><w:p><w:r><w:t>Ignored</w:t></w:r></w:p></w:sdt><w:p><w:r><w:t>Kept</w:t><w:object/></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let (ir, warnings) = docx_to_ir_with_warnings(&bytes).expect("convert with warnings");
        assert_eq!(ir.pages[0].blocks.len(), 1);
        assert_eq!(
            ir.pages[0].blocks[0].kind,
            BlockKind::Text("Kept".to_owned())
        );
        assert!(warnings.contains(&DocxWarning::UnknownBodyElement("sdt".to_owned())));
        assert!(warnings.contains(&DocxWarning::UnsupportedRunChild("object".to_owned())));
    }

    #[test]
    fn reads_binary_media_parts_from_docx_package() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:document>"#;
        let bytes = docx_archive_extra(document, &[("word/media/pic.png", "PNGDATA")]);
        let package = DocxPackage::parse(&bytes).expect("parse media docx");
        assert_eq!(
            package.media.get("word/media/pic.png").map(Vec::as_slice),
            Some(b"PNGDATA".as_slice())
        );
    }

    #[test]
    fn converts_text_box_content_without_duplicating_outer_paragraph() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body><w:p><w:r><w:drawing><wp:inline><wps:txbx><w:txbxContent><w:p><w:r><w:t>Textbox</w:t></w:r></w:p></w:txbxContent></wps:txbx></wp:inline></w:drawing></w:r></w:p><w:p><w:r><w:t>Body</w:t></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("convert textbox docx");
        let texts: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Textbox", "Body"]);
    }

    #[test]
    fn converts_nested_table_without_duplicate_cell_text() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Outer</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc><w:tc><w:p><w:r><w:t>Right</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let (ir, warnings) = docx_to_ir_with_warnings(&bytes).expect("convert");
        assert!(warnings.is_empty(), "{warnings:?}");
        let tables = ir.pages[0]
            .blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Table { .. }))
            .count();
        assert_eq!(tables, 2, "outer and nested table both emitted");
        let texts: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Outer"), "outer cell text kept: {texts:?}");
        assert!(texts.contains(&"Inner"), "inner cell text kept: {texts:?}");
        assert!(texts.contains(&"Right"));
        assert!(
            !texts.iter().any(|text| text.contains("Outer Inner")),
            "no duplicated nested text: {texts:?}"
        );
    }

    #[test]
    fn converts_table_vertical_merge_into_row_spans() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Merged</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge w:val="continue"/></w:tcPr><w:p><w:r><w:t/></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("convert merged docx table");
        assert!(ir.pages[0].blocks.iter().any(|block| {
            block.kind
                == BlockKind::Table {
                    rows: 2,
                    columns: 2,
                    row_spans: vec![2, 1, 0, 1],
                    column_widths: Vec::new(),
                }
        }));
    }

    #[test]
    fn error_variants_display_and_implement_error() {
        use std::error::Error;
        assert_eq!(
            DocxError::Zip("boom".to_owned()).to_string(),
            "DOCX zip error: boom"
        );
        assert_eq!(
            DocxError::MissingPart("word/document.xml".to_owned()).to_string(),
            "DOCX package is missing required part: word/document.xml"
        );
        assert_eq!(
            DocxError::Encoding("bad".to_owned()).to_string(),
            "DOCX text part is not UTF-8: bad"
        );
        assert_eq!(
            DocxError::Xml("bad".to_owned()).to_string(),
            "DOCX XML error: bad"
        );
        assert_eq!(
            DocxError::MissingBody.to_string(),
            "DOCX document.xml has no w:body element"
        );
        assert_eq!(
            DocxError::Write("boom".to_owned()).to_string(),
            "DOCX write error: boom"
        );
        assert_eq!(
            DocxError::Invalid("bad".to_owned()).to_string(),
            "DOCX invalid value: bad"
        );
        let boxed: Box<dyn Error> = Box::new(DocxError::Zip("x".to_owned()));
        assert_eq!(boxed.to_string(), "DOCX zip error: x");
    }

    #[test]
    fn parse_rejects_non_zip_and_missing_parts() {
        // Non-ZIP bytes are a container error.
        let error = DocxPackage::parse(b"not a zip").expect_err("reject");
        assert!(matches!(error, DocxError::Zip(_)));
        // A ZIP without document.xml reports the missing part.
        let bytes = docx_archive(None, None);
        assert_eq!(
            DocxPackage::parse(&bytes),
            Err(DocxError::MissingPart("word/document.xml".to_owned()))
        );
    }

    #[test]
    fn convert_reports_missing_body_and_collects_warnings() {
        // Valid package but no w:body element.
        let no_body = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:other/></w:document>"#;
        let bytes = docx_archive(Some(no_body), None);
        assert_eq!(docx_to_ir(&bytes), Err(DocxError::MissingBody));
        // A broken XML part is an XML error.
        let broken = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body""#;
        let bytes = docx_archive(Some(broken), None);
        assert!(matches!(docx_to_ir(&bytes), Err(DocxError::Xml(_))));
        // An unknown body element produces a warning while preserving the rest.
        let unknown = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:weird/><w:p><w:r><w:t>Kept</w:t></w:r></w:p></w:body></w:document>"#;
        let bytes = docx_archive(Some(unknown), None);
        let (ir, warnings) = docx_to_ir_with_warnings(&bytes).expect("convert with warnings");
        assert!(
            warnings.iter().any(
                |warning| matches!(warning, DocxWarning::UnknownBodyElement(tag) if tag == "weird")
            ),
            "{warnings:?}"
        );
        assert!(
            ir.pages[0]
                .blocks
                .iter()
                .any(|block| matches!(&block.kind, BlockKind::Text(text) if text == "Kept"))
        );
    }

    #[test]
    fn package_collects_headers_footers_and_media() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("[Content_Types].xml", options)
                .expect("content types");
            writer
                .write_all(
                    br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
                )
                .expect("write");
            writer.start_file("_rels/.rels", options).expect("rels");
            writer
                .write_all(
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
                )
                .expect("write");
            for name in ["word/document.xml", "word/header1.xml", "word/footer1.xml"] {
                writer.start_file(name, options).expect("part");
                writer
                    .write_all(DOCUMENT_XML.as_bytes())
                    .expect("write part");
            }
            writer
                .start_file("word/media/pic.png", options)
                .expect("media");
            writer
                .write_all(&[0x89, 0x50, 0x4E, 0x47])
                .expect("media bytes");
            writer.finish().expect("finish");
        }
        let package = DocxPackage::parse(&cursor.into_inner()).expect("parse parts");
        assert_eq!(package.headers.len(), 1);
        assert_eq!(package.headers[0].name, "word/header1.xml");
        assert_eq!(package.footers.len(), 1);
        assert_eq!(package.footers[0].name, "word/footer1.xml");
        assert!(package.media.contains_key("word/media/pic.png"));
        assert!(package.styles_xml.is_none());
        assert!(package.footnotes.is_none());
        assert!(package.endnotes.is_none());
        assert!(package.comments.is_none());
    }

    #[test]
    fn converts_header_footer_parts_into_ir_text() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/realistic/docx/real-01.docx"
        ))
        .expect("read realistic docx");
        let ir = docx_to_ir(&bytes).expect("convert realistic docx");
        let joined: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("页眉 01"), "missing header text: {joined}");
        assert!(joined.contains("页脚 01"), "missing footer text: {joined}");
        let header_marker = ir
            .annotations
            .iter()
            .find(|annotation| {
                annotation
                    .alt
                    .as_deref()
                    .is_some_and(|alt| alt.contains("header1"))
            })
            .expect("header source marker annotation");
        assert!(
            header_marker
                .alt
                .as_deref()
                .unwrap_or("")
                .starts_with("docx-aux:")
        );
        assert!(header_marker.block.is_some());
    }

    #[test]
    fn extracts_reference_anchors_aux_info_and_sections() {
        let bytes = crafted_aux_docx();
        let ir = docx_to_ir(&bytes).expect("crafted docx");
        assert_eq!(
            ir.pages.len(),
            2,
            "two sections should produce two IR pages"
        );
        assert_eq!(ir.pages[0].width, 595.0);
        assert_eq!(ir.pages[0].height, 842.0);
        assert_eq!(ir.pages[1].width, 842.0);
        assert_eq!(ir.pages[1].height, 595.0);
        let body_text: String = ir
            .pages
            .iter()
            .flat_map(|page| page.blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(
            body_text.contains("{{FN:1}}"),
            "footnote anchor: {body_text}"
        );
        assert!(
            body_text.contains("{{CM:2}}"),
            "comment anchor: {body_text}"
        );
        let sections = ir
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
            .expect("sections metadata annotation");
        assert!(
            sections.contents.contains("word/header1.xml"),
            "{}",
            sections.contents
        );
        assert!(
            sections.contents.contains("word/header2.xml"),
            "{}",
            sections.contents
        );
        assert!(
            sections.contents.contains("\"first\""),
            "{}",
            sections.contents
        );
        assert!(
            sections.contents.contains("\"default\""),
            "{}",
            sections.contents
        );
        let comment_info = ir
            .annotations
            .iter()
            .find(|annotation| {
                annotation.alt.as_deref().is_some_and(|alt| {
                    alt.starts_with("docx-aux-info:") && alt.ends_with("comments.xml")
                })
            })
            .expect("comment info annotation");
        assert!(
            comment_info.contents.contains("Alice"),
            "{}",
            comment_info.contents
        );
        assert!(
            comment_info.contents.contains("2026-01-02T03:04:05Z"),
            "{}",
            comment_info.contents
        );
        let footnote_info = ir
            .annotations
            .iter()
            .find(|annotation| {
                annotation.alt.as_deref().is_some_and(|alt| {
                    alt.starts_with("docx-aux-info:") && alt.ends_with("footnotes.xml")
                })
            })
            .expect("footnote info annotation");
        assert!(
            footnote_info.contents.contains("\"id\":\"1\""),
            "{}",
            footnote_info.contents
        );
        assert!(
            body_text.contains(r#"{{FLD:TOC|TOC \o "1-3"|Table of Contents}}"#),
            "TOC field token: {body_text}"
        );
        assert!(
            body_text.contains(r#"{{FLD:REF|REF _Ref123 \h|Figure 1}}"#),
            "REF field token: {body_text}"
        );
        assert!(
            body_text.contains(r#"{{FLD:HYPERLINK|HYPERLINK "https://example.com/doc"|Example}}"#),
            "hyperlink field token: {body_text}"
        );
        assert!(
            body_text.contains(r#"{{FLD:REF|REF _Ref456 \h|Section 1}}"#),
            "complex REF field token: {body_text}"
        );
        assert!(
            sections.contents.contains("16838"),
            "landscape pgSz: {}",
            sections.contents
        );
        assert!(
            sections.contents.contains("1200"),
            "pgMar: {}",
            sections.contents
        );
    }

    #[test]
    fn places_tables_and_images_in_their_section_pages() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><w:body><w:p><w:r><w:t>SectionOneBody</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>CellA</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>CellB</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Pic" descr="Tiny"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1200" w:bottom="1000" w:left="1200" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>SectionTwoBody</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:cols w:num="2" w:space="720"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
        let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#;
        let bytes = docx_archive_full(Some(document), None, None, None, Some(rels));
        let ir = docx_to_ir(&bytes).expect("two section docx");
        assert_eq!(ir.pages.len(), 2, "two sections => two IR pages");
        let page0 = &ir.pages[0];
        assert!(
            page0.blocks.iter().any(|block| matches!(
                &block.kind,
                BlockKind::Table {
                    rows: 1,
                    columns: 2,
                    ..
                }
            )),
            "table must stay in section 1: {:?}",
            page0
                .blocks
                .iter()
                .map(|block| format!("{:?}", block.kind))
                .collect::<Vec<_>>()
        );
        assert!(
            page0
                .blocks
                .iter()
                .any(|block| matches!(&block.kind, BlockKind::Image { .. })),
            "image must stay in section 1: {:?}",
            page0
                .blocks
                .iter()
                .map(|block| format!("{:?}", block.kind))
                .collect::<Vec<_>>()
        );
        let page0_text: String = page0
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        let page1_text: String = ir.pages[1]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(
            page0_text.contains("SectionOneBody") && page0_text.contains("CellA"),
            "page0 text: {page0_text}"
        );
        assert!(
            page1_text.contains("SectionTwoBody"),
            "page1 text: {page1_text}"
        );
        assert!(
            !page1_text.contains("CellA"),
            "table cell leaked into section 2: {page1_text}"
        );
        assert!(
            !ir.pages[1]
                .blocks
                .iter()
                .any(|block| matches!(block.kind, BlockKind::Image { .. })),
            "image leaked into section 2"
        );
    }

    #[test]
    fn extracts_seq_date_and_if_fields() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Fig </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;yyyy-MM-dd&quot; "><w:r><w:t>2026-12-31</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> IF 1=1 "Yes" "No" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Yes</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let bytes = docx_archive(Some(document), None);
        let ir = docx_to_ir(&bytes).expect("fields docx");
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Figure \* ARABIC|1}}"#),
            "SEQ field: {text}"
        );
        let today = format_date_pattern("yyyy-MM-dd").expect("current UTC date");
        assert!(
            text.contains(&format!(r#"{{{{FLD:DATE|DATE \@ "yyyy-MM-dd"|{today}}}}}"#)),
            "DATE field: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:IF|IF 1=1 "Yes" "No"|Yes}}"#),
            "IF field: {text}"
        );
        let rendered = pagella_ir::render_text_placeholders(&text);
        assert!(
            rendered.contains("Fig 1") && rendered.contains(&today) && rendered.contains("Yes"),
            "rendered: {rendered}"
        );
    }
    #[test]
    fn parses_continuous_sections_unequal_cols_textbox_placement_and_fields() {
        let document = r##"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body><w:p><w:r><w:t>SectionOneBody</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wps:txbx><w:txbxContent><w:p><w:r><w:t>BoxOne</w:t></w:r></w:p></w:txbxContent></wps:txbx></wp:inline></w:drawing></w:r></w:p><w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1200" w:bottom="1000" w:left="1200" w:header="600" w:footer="600" w:gutter="0"/><w:cols w:num="2" w:space="720" w:sep="1"><w:col w:w="2880" w:space="720"/><w:col w:w="5760" w:space="0"/></w:cols></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>Fig </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>5</w:t></w:r></w:fldSimple><w:r><w:t> and </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>7</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" IF 1=0 &quot;Yes&quot; &quot;No&quot; "><w:r><w:t>Yes</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;yyyy-MM-dd&quot; "><w:r><w:t>2026-12-31</w:t></w:r></w:fldSimple></w:p><w:sectPr><w:type w:val="continuous"/><w:titlePg/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/><w:cols w:num="1" w:space="720"/></w:sectPr></w:body></w:document>"##;
        let bytes = docx_archive_extra(
            document,
            &[(
                "word/settings.xml",
                r#"<?xml version="1.0"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:evenAndOddHeaders/></w:settings>"#,
            )],
        );
        let ir = docx_to_ir(&bytes).expect("convert section/textbox/fields docx");
        let sections = ir
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
            .expect("sections annotation");
        assert!(
            sections.contents.contains(r#""type":"continuous""#),
            "continuous section type missing: {}",
            sections.contents
        );
        assert!(
            sections.contents.contains(r#""title_pg":true"#),
            "titlePg missing: {}",
            sections.contents
        );
        assert!(
            sections.contents.contains(r#""even_and_odd_headers":true"#),
            "evenAndOddHeaders missing: {}",
            sections.contents
        );
        assert!(
            sections.contents.contains("2880") && sections.contents.contains("5760"),
            "unequal w:col widths missing: {}",
            sections.contents
        );
        let page_text = |index: usize| -> String {
            ir.pages[index]
                .blocks
                .iter()
                .filter_map(|block| match &block.kind {
                    BlockKind::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(
            page_text(0).contains("BoxOne"),
            "textbox should stay in section 1: page0={:?} page1={:?}",
            page_text(0),
            page_text(1)
        );
        assert!(
            !page_text(1).contains("BoxOne"),
            "textbox must not move to section 2: {:?}",
            page_text(1)
        );
        let second = page_text(1);
        let today = format_date_pattern("yyyy-MM-dd").expect("current UTC date");
        for needle in [
            r#"{{FLD:SEQ|SEQ Figure \* ARABIC|1}}"#.to_owned(),
            r#"{{FLD:SEQ|SEQ Figure \* ARABIC|2}}"#.to_owned(),
            r#"{{FLD:IF|IF 1=0 "Yes" "No"|No}}"#.to_owned(),
            format!(r#"{{{{FLD:DATE|DATE \@ "yyyy-MM-dd"|{today}}}}}"#),
        ] {
            assert!(second.contains(&needle), "missing {needle}: {second}");
        }
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "docx_field_cached"),
            "evaluated DATE/SEQ/IF must not record cached losses: {:?}",
            ir.losses.records
        );
    }

    #[test]
    fn evaluates_section_switches_nested_if_and_date_fields() {
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Fig </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \r 5 "><w:r><w:t>9</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>9</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" SEQ Secret \h "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" SEQ Hidden \q "><w:r><w:t>3</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" IF (1=1) AND (2=2) &quot;Yes&quot; &quot;No&quot; "><w:r><w:t>No</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" IF NOT (1=2) &quot;Good&quot; &quot;Bad&quot; "><w:r><w:t>Bad</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;yyyy-MM-dd&quot; "><w:r><w:t>2000-01-01</w:t></w:r></w:fldSimple></w:p><w:sectPr/></w:body></w:document>"#;
        let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Header </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;yyyy-MM-dd&quot; "><w:r><w:t>2000-01-01</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" SEQ Hdr "><w:r><w:t>4</w:t></w:r></w:fldSimple></w:p></w:hdr>"#;
        let bytes = docx_archive_extra(document, &[("word/header1.xml", header)]);
        let ir = docx_to_ir(&bytes).expect("fields docx");
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Figure \r 5|5}}"#),
            "SEQ restart missing: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Figure \* ARABIC|6}}"#),
            "SEQ after restart missing: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Secret \h|}}"#),
            "SEQ hidden switch missing: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Hidden \q|3}}"#),
            "SEQ unknown switch fallback missing: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:IF|IF (1=1) AND (2=2) "Yes" "No"|Yes}}"#),
            "nested IF AND condition missing: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:IF|IF NOT (1=2) "Good" "Bad"|Good}}"#),
            "nested IF NOT condition missing: {text}"
        );
        assert!(
            !text.contains("|2000-01-01}}"),
            "DATE must not keep cached display: {text}"
        );
        let date_token = text
            .split("{{FLD:DATE|")
            .nth(1)
            .and_then(|rest| rest.split("}}").next())
            .expect("DATE token");
        let display = date_token.rsplit('|').next().unwrap_or("");
        assert!(
            display.len() == 10
                && display.as_bytes().get(4) == Some(&b'-')
                && display.as_bytes().get(7) == Some(&b'-')
                && display.chars().filter(|ch| ch.is_ascii_digit()).count() == 8,
            "DATE display must be evaluated yyyy-MM-dd: {display}"
        );
        assert!(
            text.contains(&format!(
                r#"{{{{FLD:DATE|DATE \@ "yyyy-MM-dd"|{display}}}}}"#
            )),
            "header DATE field not evaluated: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:SEQ|SEQ Hdr|1}}"#),
            "header SEQ field missing: {text}"
        );
        assert!(
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "docx_field_switch_ignored"),
            "SEQ heading switch loss missing: {:?}",
            ir.losses.records
        );
        let rendered = pagella_ir::render_text_placeholders(&text);
        assert!(
            rendered.contains("Fig 5 6") && rendered.contains("Yes") && rendered.contains("Good"),
            "rendered fields wrong: {rendered}"
        );
    }

    #[test]
    fn evaluates_nested_complex_fields_seq_heading_reset_and_date_locale() {
        let document = r##"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>H1</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> SEQ Figure \s 1 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:r><w:fldSimple w:instr=" SEQ Figure \s 1 "><w:r><w:t>9</w:t></w:r></w:fldSimple></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>H1b</w:t></w:r><w:r><w:fldSimple w:instr=" SEQ Figure \s 1 "><w:r><w:t>9</w:t></w:r></w:fldSimple></w:r></w:p><w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF _RefX \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>See </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF _RefY \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t> end</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:r><w:fldSimple w:instr=" DATE \@ &quot;MMMM d, yyyy&quot; "><w:r><w:t>1999-01-01</w:t></w:r></w:fldSimple></w:r><w:r><w:t> </w:t></w:r><w:r><w:fldSimple w:instr=" DATE \@ &quot;hh:mm AM/PM&quot; "><w:r><w:t>00:00</w:t></w:r></w:fldSimple></w:r></w:p><w:sectPr/></w:body></w:document>"##;
        let styles = r#"<?xml version="1.0"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>"#;
        let bytes = docx_archive_extra(document, &[("word/styles.xml", styles)]);
        let ir = docx_to_ir(&bytes).expect("nested fields docx");
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            r#"{{FLD:SEQ|SEQ Figure \s 1|1}}"#,
            r#"{{FLD:SEQ|SEQ Figure \s 1|2}}"#,
            r#"{{FLD:REF|REF _RefX \h|See 7 end}}"#,
        ] {
            assert!(text.contains(needle), "missing {needle}: {text}");
        }
        assert_eq!(
            text.matches(r#"{{FLD:SEQ|SEQ Figure \s 1|1}}"#).count(),
            2,
            "heading reset must restart SEQ at 1: {text}"
        );
        assert!(
            !text.contains(r#"{{FLD:REF|REF _RefY \h|7}}"#),
            "nested complex field must fold into outer field: {text}"
        );
        let month_names = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let (year, month, day, _, _, _) = current_utc_datetime().expect("utc now");
        let expected_date = format!("{} {day}, {year:04}", month_names[month as usize - 1]);
        assert!(
            text.contains(&format!(
                r#"{{{{FLD:DATE|DATE \@ "MMMM d, yyyy"|{expected_date}}}}}"#
            )),
            "localized DATE missing: {text}"
        );
        let am_pm_token = text
            .split("{{FLD:DATE|")
            .find(|rest| rest.starts_with(r#"DATE \@ "hh:mm AM/PM""#))
            .expect("AM/PM DATE token");
        let display = am_pm_token
            .split("}}")
            .next()
            .and_then(|inner| inner.rsplit('|').next())
            .unwrap_or("");
        assert!(
            display.ends_with(" AM") || display.ends_with(" PM"),
            "DATE AM/PM marker missing: {display}"
        );
    }

    #[test]
    fn deduplicates_nested_textboxes_and_uses_anchor_coordinates() {
        let document = r##"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body><w:p><w:r><w:t>Body</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:anchor behindDoc="1" relativeHeight="2"><wp:positionH relativeFrom="margin"><wp:align>center</wp:align></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>1270000</wp:posOffset></wp:positionV><wp:extent cx="1828800" cy="457200"/><wp:docPr id="1" name="Box"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>Outer</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="228600"/><wp:docPr id="2" name="Inner"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>Inner</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"##;
        let bytes = docx_archive_extra(document, &[]);
        let ir = docx_to_ir(&bytes).expect("nested textbox docx");
        let blocks: Vec<&Block> = ir.pages[0]
            .blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Text(_)))
            .collect();
        let texts: Vec<&str> = blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts.iter().filter(|text| **text == "Outer").count(),
            1,
            "outer textbox must render once: {texts:?}"
        );
        assert_eq!(
            texts.iter().filter(|text| **text == "Inner").count(),
            1,
            "nested textbox must render once: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains("OuterInner")),
            "nested textbox text leaked into outer paragraph: {texts:?}"
        );
        let outer = blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Text(text) if text == "Outer"))
            .expect("outer textbox block");
        assert!(
            (outer.bbox.x - 282.65).abs() <= 1.0 && (outer.bbox.y - 100.0).abs() <= 1.0,
            "anchor align/relativeFrom coordinates not applied: {:?}",
            outer.bbox
        );
        let inner = blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Text(text) if text == "Inner"))
            .expect("inner textbox block");
        assert!(
            (inner.bbox.width - 72.0).abs() <= 1.0 && (inner.bbox.height - 18.0).abs() <= 1.0,
            "inline textbox extent not applied: {:?}",
            inner.bbox
        );
        assert!(
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "docx_textbox_anchor_approximated"),
            "anchor layer/wrap approximation loss missing: {:?}",
            ir.losses.records
        );
    }

    #[test]
    fn evaluates_nested_fldsimple_and_instruction_fields() {
        let document = r##"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Start </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF _RefX \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>A </w:t></w:r><w:r><w:fldSimple w:instr=" REF _RefY \h "><w:r><w:t>B</w:t></w:r></w:fldSimple></w:r><w:r><w:t> C</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> IF </w:instrText></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> SEQ Cmd </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:instrText> = 1 &quot;Yes&quot; &quot;No&quot; </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>No</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:sectPr/></w:body></w:document>"##;
        let bytes = docx_archive_extra(document, &[]);
        let ir = docx_to_ir(&bytes).expect("nested field docx");
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains(r#"{{FLD:REF|REF _RefX \h|A B C}}"#),
            "nested fldSimple inside complex result missing: {text}"
        );
        assert!(
            !text.contains("REF _RefY"),
            "nested fldSimple token must not duplicate: {text}"
        );
        assert!(
            text.contains(r#"{{FLD:IF|IF 1 = 1 "Yes" "No"|Yes}}"#),
            "nested complex field in instruction not evaluated: {text}"
        );
    }

    #[test]
    fn extracts_table_cell_textbox_once_and_date_weekday() {
        let document = r##"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="2880"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>CellText</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="228600"/><wp:docPr id="1" name="CellBox"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>BoxInCell</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:fldSimple w:instr=" DATE \@ &quot;dddd&quot; "><w:r><w:t>1999-01-01</w:t></w:r></w:fldSimple></w:r></w:p><w:sectPr/></w:body></w:document>"##;
        let bytes = docx_archive_extra(document, &[]);
        let ir = docx_to_ir(&bytes).expect("table textbox/date docx");
        let texts: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts
                .iter()
                .filter(|text| text.contains("BoxInCell"))
                .count(),
            1,
            "table cell textbox text must render once: {texts:?}"
        );
        assert!(
            texts.contains(&"CellText"),
            "table cell text must exclude textbox text: {texts:?}"
        );
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_secs() as i64
            / 86_400;
        let names = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        let weekday = names[((days + 4).rem_euclid(7)) as usize];
        let joined = texts.join("\n");
        assert!(
            joined.contains(&format!(r#"{{{{FLD:DATE|DATE \@ "dddd"|{weekday}}}}}"#)),
            "DATE weekday name missing: {joined}"
        );
    }
}
