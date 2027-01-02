//! Pagella EPUB crate — container/OPF reading and basic XHTML-to-IR conversion.

#![forbid(unsafe_code)]

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Glyph, Line, Page, Point, Rect, ResourceKind,
    ResourceRef, Style, TextAlign,
};
mod css;

use css::{apply_rules, parse_css};
use std::collections::HashMap;
use std::io::{Cursor, Read};

/// Human-readable status of the EPUB crate.
pub const EPUB_STATUS: &str = "M3 in progress: container/OPF reader and basic XHTML IR";

/// Errors returned while reading an EPUB package or converting it to IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpubError {
    /// The ZIP container could not be opened or an entry failed to read.
    Zip(String),
    /// A required package part or metadata item was missing.
    MissingPart(String),
    /// A text part was not valid UTF-8.
    Encoding(String),
    /// An XML part could not be parsed.
    Xml(String),
    /// `META-INF/container.xml` lacked a rootfile.
    MissingRootfile,
}

impl core::fmt::Display for EpubError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "EPUB zip error: {error}"),
            Self::MissingPart(part) => write!(f, "EPUB package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "EPUB text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "EPUB XML error: {error}"),
            Self::MissingRootfile => f.write_str("EPUB container.xml has no rootfile"),
        }
    }
}

impl std::error::Error for EpubError {}

/// Metadata extracted from the OPF package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpubMetadata {
    /// `dc:title` text.
    pub title: Option<String>,
    /// `dc:language` text.
    pub language: Option<String>,
    /// `dc:identifier` text.
    pub identifier: Option<String>,
}

/// One OPF manifest item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestItem {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `href`.
    pub href: String,
    /// Manifest `media-type`.
    pub media_type: String,
    /// Space-separated manifest `properties` values.
    pub properties: Vec<String>,
}

/// One table-of-contents entry from an EPUB3 nav document or EPUB2 NCX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubTocEntry {
    /// Visible label text.
    pub title: String,
    /// Target href resolved relative to the OPF directory.
    pub href: String,
    /// Nesting depth, `0` for top-level entries.
    pub depth: usize,
}

/// Parsed EPUB container and OPF package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubPackage {
    /// Raw `META-INF/container.xml`.
    pub container_xml: String,
    /// Rootfile path from container.xml (usually `OEBPS/content.opf`).
    pub opf_path: String,
    /// Raw OPF package XML.
    pub opf_xml: String,
    /// OPF metadata.
    pub metadata: EpubMetadata,
    /// OPF manifest items.
    pub manifest: Vec<ManifestItem>,
    /// Spine item hrefs in reading order, resolved against the OPF directory.
    pub spine: Vec<String>,
    /// Table-of-contents entries from the nav document or NCX.
    pub toc: Vec<EpubTocEntry>,
    /// Binary image manifest resources keyed by resolved package path.
    pub images: HashMap<String, Vec<u8>>,
}

impl EpubPackage {
    /// Parses the container and OPF package from EPUB ZIP bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, EpubError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        let container_xml = read_part(&mut archive, "META-INF/container.xml")?;
        let container = roxmltree::Document::parse(&container_xml)
            .map_err(|error| EpubError::Xml(error.to_string()))?;
        let opf_path = container
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "rootfile")
            .and_then(|node| {
                node.attributes()
                    .find(|attribute| attribute.name() == "full-path")
                    .map(|attribute| attribute.value().to_owned())
            })
            .ok_or(EpubError::MissingRootfile)?;
        let opf_xml = read_part(&mut archive, &opf_path)?;
        let opf = roxmltree::Document::parse(&opf_xml)
            .map_err(|error| EpubError::Xml(error.to_string()))?;
        let metadata = parse_metadata(opf.root());
        let mut manifest = Vec::new();
        for item in opf
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "item")
        {
            let Some(id) = attr_local(item, "id") else {
                continue;
            };
            let Some(href) = attr_local(item, "href") else {
                continue;
            };
            let media_type = attr_local(item, "media-type").unwrap_or_default();
            let properties = attr_local(item, "properties")
                .map(|value| value.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default();
            manifest.push(ManifestItem {
                id,
                href,
                media_type,
                properties,
            });
        }
        let by_id: HashMap<&str, &ManifestItem> = manifest
            .iter()
            .map(|item| (item.id.as_str(), item))
            .collect();
        let base_dir = opf_path
            .rsplit_once('/')
            .map(|(directory, _)| directory.to_owned())
            .unwrap_or_default();
        let mut images = HashMap::new();
        for item in &manifest {
            if !item.media_type.starts_with("image/") {
                continue;
            }
            let path = resolve_path(&base_dir, &item.href);
            match archive.by_name(&path) {
                Ok(mut entry) => {
                    let mut bytes = Vec::new();
                    entry
                        .read_to_end(&mut bytes)
                        .map_err(|error| EpubError::Zip(error.to_string()))?;
                    images.insert(path, bytes);
                }
                Err(zip::result::ZipError::FileNotFound) => {}
                Err(error) => return Err(EpubError::Zip(error.to_string())),
            }
        }
        let mut spine = Vec::new();
        for itemref in opf
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "itemref")
        {
            let Some(idref) = attr_local(itemref, "idref") else {
                continue;
            };
            if let Some(item) = by_id.get(idref.as_str()) {
                spine.push(resolve_path(&base_dir, &item.href));
            }
        }
        let mut toc = Vec::new();
        if let Some(nav_item) = manifest.iter().find(|item| {
            item.media_type == "application/xhtml+xml"
                && item.properties.iter().any(|property| property == "nav")
        }) {
            let nav_path = resolve_path(&base_dir, &nav_item.href);
            let nav_xml = read_part(&mut archive, &nav_path)?;
            let nav_base = nav_path
                .rsplit_once('/')
                .map(|(directory, _)| directory.to_owned())
                .unwrap_or_default();
            toc = parse_nav(&nav_xml, &nav_base)?;
        } else if let Some(ncx_item) = manifest
            .iter()
            .find(|item| item.media_type == "application/x-dtbncx+xml")
        {
            let ncx_path = resolve_path(&base_dir, &ncx_item.href);
            let ncx_xml = read_part(&mut archive, &ncx_path)?;
            let ncx_base = ncx_path
                .rsplit_once('/')
                .map(|(directory, _)| directory.to_owned())
                .unwrap_or_default();
            toc = parse_ncx(&ncx_xml, &ncx_base)?;
        }
        Ok(Self {
            container_xml,
            opf_path,
            opf_xml,
            metadata,
            manifest,
            spine,
            toc,
            images,
        })
    }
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

fn read_part(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<String, EpubError> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(EpubError::MissingPart(name.to_owned()));
        }
        Err(error) => return Err(EpubError::Zip(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| EpubError::Zip(error.to_string()))?;
    String::from_utf8(bytes).map_err(|error| EpubError::Encoding(error.to_string()))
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

fn parse_nav(xml: &str, base_dir: &str) -> Result<Vec<EpubTocEntry>, EpubError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| EpubError::Xml(error.to_string()))?;
    let nav = document
        .descendants()
        .find(|node| {
            node.is_element()
                && node.tag_name().name() == "nav"
                && attr_local(*node, "type")
                    .is_some_and(|value| value.split_whitespace().any(|part| part == "toc"))
        })
        .or_else(|| {
            document
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "nav")
        });
    let Some(nav) = nav else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for link in nav
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "a")
    {
        let title = link
            .descendants()
            .filter(|descendant| descendant.is_text())
            .filter_map(|descendant| descendant.text())
            .collect::<String>()
            .trim()
            .to_owned();
        let Some(href) = attr_local(link, "href") else {
            continue;
        };
        if title.is_empty() || href.is_empty() {
            continue;
        }
        let depth = link
            .ancestors()
            .filter(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "ol")
            .count()
            .saturating_sub(1);
        entries.push(EpubTocEntry {
            title,
            href: resolve_path(base_dir, &href),
            depth,
        });
    }
    Ok(entries)
}

fn parse_ncx(xml: &str, base_dir: &str) -> Result<Vec<EpubTocEntry>, EpubError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| EpubError::Xml(error.to_string()))?;
    let mut entries = Vec::new();
    for point in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "navPoint")
    {
        let title = point
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "navLabel")
            .and_then(|label| {
                label
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "text")
                    .and_then(|text_node| text_node.text())
            })
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let href = point
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "content")
            .and_then(|content| attr_local(content, "src"));
        let Some(href) = href else {
            continue;
        };
        if title.is_empty() || href.is_empty() {
            continue;
        }
        let depth = point
            .ancestors()
            .filter(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "navPoint")
            .count()
            .saturating_sub(1);
        entries.push(EpubTocEntry {
            title,
            href: resolve_path(base_dir, &href),
            depth,
        });
    }
    Ok(entries)
}

fn parse_metadata(root: roxmltree::Node<'_, '_>) -> EpubMetadata {
    let find_text = |name: &str| {
        root.descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
            .and_then(|node| node.text())
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    EpubMetadata {
        title: find_text("title"),
        language: find_text("language"),
        identifier: find_text("identifier"),
    }
}

/// Appends one XHTML table (and any nested tables) to the IR block stream.
fn append_html_table<'a, 'b>(
    node: roxmltree::Node<'a, 'b>,
    rules: &[css::CssRule],
    blocks: &mut Vec<Block>,
    cursor_y: &mut f64,
) {
    let mut rows = 0usize;
    let mut columns = 0usize;
    let mut cell_texts: Vec<(String, css::CssProperties)> = Vec::new();
    let mut cell_row_spans = Vec::new();
    let mut nested_tables = Vec::new();
    for row in node
        .descendants()
        .filter(|row| row.is_element() && row.tag_name().name() == "tr")
    {
        // A `tr` belongs to the nearest enclosing table; skip rows inside a
        // nested table so they are emitted separately.
        if row
            .ancestors()
            .find(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "table")
            != Some(node)
        {
            continue;
        }
        rows += 1;
        let mut row_columns = 0usize;
        for cell in row
            .children()
            .filter(|cell| cell.is_element() && matches!(cell.tag_name().name(), "td" | "th"))
        {
            let span = attr_local(cell, "colspan")
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(1);
            row_columns += span;
            let row_span = attr_local(cell, "rowspan")
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(1);
            cell_row_spans.push(row_span);
            let text = cell
                .descendants()
                .filter(|descendant| {
                    descendant.is_text()
                        && !descendant
                            .ancestors()
                            .take_while(|a| a.id() != cell.id())
                            .any(|a| a.is_element() && a.tag_name().name() == "table")
                })
                .filter_map(|descendant| descendant.text())
                .collect::<String>();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                let class_attr = attr_local(cell, "class").unwrap_or_default();
                let classes: Vec<&str> = class_attr.split_whitespace().collect();
                let props = css::apply_rules(
                    rules,
                    cell.tag_name().name(),
                    attr_local(cell, "id").as_deref(),
                    &classes,
                    attr_local(cell, "style").as_deref(),
                );
                cell_texts.push((text, props));
            }
            for nested in cell
                .descendants()
                .filter(|d| d.is_element() && d.tag_name().name() == "table")
            {
                nested_tables.push(nested);
            }
        }
        columns = columns.max(row_columns);
    }
    if rows == 0 {
        return;
    }
    let table_height = rows as f64 * 24.0;
    blocks.push(Block {
        bbox: Rect::new(72.0, *cursor_y, 451.0, table_height),
        kind: BlockKind::Table {
            rows,
            columns,
            row_spans: cell_row_spans,
            column_widths: Vec::new(),
        },
        lines: Vec::new(),
        reading_order: blocks.len() as u32,
    });
    *cursor_y += table_height + 6.0;
    for (text, props) in cell_texts {
        let font_size = props.font_size.unwrap_or(12.0);
        let color = props.color.unwrap_or_default();
        let advance = font_size * 0.5;
        let width = advance * text.chars().count() as f64;
        let usable_width = 595.0 - 144.0;
        let x = match props.text_align.unwrap_or_default() {
            TextAlign::Center => 72.0 + (usable_width - width).max(0.0) / 2.0,
            TextAlign::Right => 72.0 + (usable_width - width).max(0.0),
            _ => 72.0,
        };
        let bbox = Rect::new(x, *cursor_y, width, font_size);
        let glyphs = text
            .chars()
            .enumerate()
            .map(|(index, character)| Glyph {
                bbox: Rect::new(x + index as f64 * advance, *cursor_y, advance, font_size),
                origin: Point {
                    x: x + index as f64 * advance,
                    y: *cursor_y + font_size * 0.8,
                },
                character,
                advance,
                resource: None,
            })
            .collect();
        blocks.push(Block {
            bbox,
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox,
                baseline: *cursor_y + font_size * 0.8,
                glyphs,
                text,
                style: Style {
                    font_size,
                    color,
                    ..Style::default()
                },
            }],
            reading_order: blocks.len() as u32,
        });
        *cursor_y += font_size * 1.2;
    }
    *cursor_y += 6.0;
    let mut seen: Vec<roxmltree::NodeId> = Vec::new();
    for nested in nested_tables {
        if !seen.contains(&nested.id()) {
            seen.push(nested.id());
            append_html_table(nested, rules, blocks, cursor_y);
        }
    }
}

/// Converts EPUB bytes into the document IR.
///
/// Each spine XHTML document becomes one A4 IR page. Direct child paragraphs
/// and headings of `<body>` become text blocks with a simple vertical cursor.
/// CSS, TOC, tables, and images are converted where supported.
pub fn epub_to_ir(bytes: &[u8]) -> Result<IrDocument, EpubError> {
    let package = EpubPackage::parse(bytes)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| EpubError::Zip(error.to_string()))?;
    let base_dir = package
        .opf_path
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned())
        .unwrap_or_default();
    let mut rules = Vec::new();
    for item in &package.manifest {
        if item.media_type != "text/css" {
            continue;
        }
        let css_path = resolve_path(&base_dir, &item.href);
        let css_text = read_part(&mut archive, &css_path)?;
        rules.extend(parse_css(&css_text));
    }
    let mut resources = Vec::new();
    let mut pages = Vec::new();
    for spine_item in &package.spine {
        let xhtml = read_part(&mut archive, spine_item)?;
        let document = roxmltree::Document::parse(&xhtml)
            .map_err(|error| EpubError::Xml(error.to_string()))?;
        let mut doc_rules = rules.clone();
        for style in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "style")
        {
            if let Some(css) = style.text() {
                doc_rules.extend(parse_css(css));
            }
        }
        let Some(body) = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "body")
        else {
            continue;
        };
        let mut blocks = Vec::new();
        let mut cursor_y = 72.0;
        let spine_dir = spine_item
            .rsplit_once('/')
            .map(|(directory, _)| directory.to_owned())
            .unwrap_or_default();
        for node in body.descendants().filter(|node| {
            node.is_element()
                && matches!(
                    node.tag_name().name(),
                    "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "img" | "table"
                )
        }) {
            let name = node.tag_name().name();
            let is_text_block =
                matches!(name, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li");
            if is_text_block {
                let nested_block = node
                    .ancestors()
                    .skip(1)
                    .take_while(|ancestor| ancestor.range() != body.range())
                    .any(|ancestor| {
                        ancestor.is_element()
                            && matches!(
                                ancestor.tag_name().name(),
                                "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "table"
                            )
                    });
                if nested_block {
                    continue;
                }
            }
            if name == "img" {
                let Some(src) = attr_local(node, "src") else {
                    continue;
                };
                let src = src.split(['#', '?']).next().unwrap_or(&src);
                let path = resolve_path(&spine_dir, src);
                let path_owned = path.to_owned();
                let path = path.as_str();
                let resource = if let Some(existing) =
                    resources.iter().find(|resource: &&ResourceRef| {
                        resource.kind == ResourceKind::Image && resource.name == path
                    }) {
                    existing.clone()
                } else {
                    let resource = ResourceRef {
                        kind: ResourceKind::Image,
                        name: path_owned,
                        bytes: package
                            .images
                            .get(path)
                            .map(|data| data.to_vec())
                            .unwrap_or_default(),
                    };
                    resources.push(resource.clone());
                    resource
                };
                let bbox = Rect::new(72.0, cursor_y, 120.0, 80.0);
                blocks.push(Block {
                    bbox,
                    kind: BlockKind::Image {
                        resource: Some(resource),
                        alt: attr_local(node, "alt").filter(|value| !value.is_empty()),
                    },
                    lines: Vec::new(),
                    reading_order: blocks.len() as u32,
                });
                cursor_y += 90.0;
                continue;
            }
            if name == "table" {
                // Nested tables are emitted by their enclosing table; only
                // dispatch top-level tables here.
                if node
                    .ancestors()
                    .skip(1)
                    .any(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "table")
                {
                    continue;
                }
                append_html_table(node, &doc_rules, &mut blocks, &mut cursor_y);
                continue;
            }
            let text = node
                .descendants()
                .filter(|descendant| descendant.is_text())
                .filter_map(|descendant| descendant.text())
                .collect::<String>();
            let text = text.trim().to_owned();
            if text.is_empty() {
                continue;
            }
            let base_font_size = match name {
                "h1" => 24.0,
                "h2" => 20.0,
                "h3" => 18.0,
                "h4" => 16.0,
                _ => 12.0,
            };
            let class_attr = attr_local(node, "class").unwrap_or_default();
            let classes: Vec<&str> = class_attr.split_whitespace().collect();
            let id_attr = attr_local(node, "id");
            let inline = attr_local(node, "style");
            let props = apply_rules(
                &doc_rules,
                name,
                id_attr.as_deref(),
                &classes,
                inline.as_deref(),
            );
            let font_size = props.font_size.unwrap_or(base_font_size);
            let color = props.color.unwrap_or_default();
            let line_height = props.line_height.unwrap_or(1.2);
            let text_align = props.text_align.unwrap_or_default();
            let text_indent = props.text_indent.unwrap_or(0.0);
            let font_resource = props
                .font_family
                .map(|family| intern_font(&mut resources, family));
            let advance = font_size * 0.5;
            let width = advance * text.chars().count() as f64;
            let usable_width = 595.0 - 144.0;
            let indent = if text_align == TextAlign::Left {
                text_indent
            } else {
                0.0
            };
            let x = match text_align {
                TextAlign::Center => 72.0 + (usable_width - width).max(0.0) / 2.0,
                TextAlign::Right => 72.0 + (usable_width - width).max(0.0),
                _ => 72.0 + indent,
            };
            let bbox = Rect::new(x, cursor_y, width, font_size);
            let glyphs = text
                .chars()
                .enumerate()
                .map(|(index, character)| Glyph {
                    bbox: Rect::new(x + index as f64 * advance, cursor_y, advance, font_size),
                    origin: Point {
                        x: x + index as f64 * advance,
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
                        color,
                        line_height,
                        text_align,
                        text_indent,
                        ..Style::default()
                    },
                }],
                reading_order: blocks.len() as u32,
            });
            cursor_y += font_size * line_height;
        }
        let reading_order = (0..blocks.len() as u32).collect();
        pages.push(Page {
            width: 595.0,
            height: 842.0,
            blocks,
            reading_order,
        });
    }
    Ok(IrDocument {
        pages,
        resources,
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Epub,
        losses: pagella_ir::source::ConversionLoss::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn epub_archive() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("mimetype", options)
                .expect("start mimetype");
            writer
                .write_all(b"application/epub+zip")
                .expect("write mimetype");
            writer
                .start_file("META-INF/container.xml", options)
                .expect("start container");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                )
                .expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("start opf");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0"><metadata><dc:title>Test Book</dc:title><dc:language>en</dc:language><dc:identifier id="bookid">urn:uuid:1234</dc:identifier></metadata><manifest><item id="c1" href="chapters/ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="chapters/ch2.xhtml" media-type="application/xhtml+xml"/><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="css" href="style.css" media-type="text/css"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
                )
                .expect("write opf");
            writer
                .start_file("OEBPS/chapters/ch1.xhtml", options)
                .expect("start ch1");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><h1>Chapter One</h1><p class="note">First paragraph.</p></body></html>"#,
                )
                .expect("write ch1");
            writer
                .start_file("OEBPS/style.css", options)
                .expect("start css");
            writer
                .write_all(
                    br#"p { font-size: 14px; color: #336699; line-height: 1.5; text-align: center; text-indent: 12px; font-family: Georgia; } .note { color: #ff0000; }"#,
                )
                .expect("write css");
            writer
                .start_file("OEBPS/nav.xhtml", options)
                .expect("start nav");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="chapters/ch1.xhtml">Chapter One</a><ol><li><a href="chapters/ch1.xhtml#sec1">Section One</a></li></ol></li><li><a href="chapters/ch2.xhtml">Chapter Two</a></li></ol></nav></body></html>"#,
                )
                .expect("write nav");
            writer
                .start_file("OEBPS/chapters/ch2.xhtml", options)
                .expect("start ch2");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>Second chapter.</p></body></html>"#,
                )
                .expect("write ch2");
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn reads_container_opf_metadata_and_spine() {
        let bytes = epub_archive();
        let package = EpubPackage::parse(&bytes).expect("parse epub");
        assert_eq!(package.opf_path, "OEBPS/content.opf");
        assert_eq!(package.metadata.title.as_deref(), Some("Test Book"));
        assert_eq!(package.metadata.language.as_deref(), Some("en"));
        assert_eq!(
            package.metadata.identifier.as_deref(),
            Some("urn:uuid:1234")
        );
        assert_eq!(package.manifest.len(), 4);
        assert_eq!(
            package.spine,
            vec![
                "OEBPS/chapters/ch1.xhtml".to_owned(),
                "OEBPS/chapters/ch2.xhtml".to_owned()
            ]
        );
        assert_eq!(package.toc.len(), 3);
        assert_eq!(package.toc[0].title, "Chapter One");
        assert_eq!(package.toc[0].href, "OEBPS/chapters/ch1.xhtml");
        assert_eq!(package.toc[0].depth, 0);
        assert_eq!(package.toc[1].title, "Section One");
        assert_eq!(package.toc[1].depth, 1);
        assert_eq!(package.toc[2].title, "Chapter Two");
    }

    fn ncx_archive() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("META-INF/container.xml", options)
                .expect("start container");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                )
                .expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("start opf");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf"><metadata><title>NCX Book</title></metadata><manifest><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/></manifest><spine><itemref idref="ncx"/></spine></package>"#,
                )
                .expect("write opf");
            writer
                .start_file("OEBPS/toc.ncx", options)
                .expect("start ncx");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap><navPoint id="p1"><navLabel><text>First</text></navLabel><content src="chapters/ch1.xhtml"/><navPoint id="p2"><navLabel><text>Nested</text></navLabel><content src="chapters/ch1.xhtml#s"/></navPoint></navPoint></navMap></ncx>"#,
                )
                .expect("write ncx");
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn parses_epub2_ncx_toc() {
        let package = EpubPackage::parse(&ncx_archive()).expect("parse ncx package");
        assert_eq!(package.toc.len(), 2);
        assert_eq!(package.toc[0].title, "First");
        assert_eq!(package.toc[0].href, "OEBPS/chapters/ch1.xhtml");
        assert_eq!(package.toc[0].depth, 0);
        assert_eq!(package.toc[1].title, "Nested");
        assert_eq!(package.toc[1].href, "OEBPS/chapters/ch1.xhtml#s");
        assert_eq!(package.toc[1].depth, 1);
    }

    #[test]
    fn converts_spine_xhtml_to_ir_pages() {
        let bytes = epub_archive();
        let ir = epub_to_ir(&bytes).expect("convert epub");
        assert_eq!(ir.pages.len(), 2);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert_eq!(
            ir.pages[0].blocks[0].kind,
            BlockKind::Text("Chapter One".to_owned())
        );
        assert_eq!(ir.pages[0].blocks[0].lines[0].style.font_size, 24.0);
        assert_eq!(
            ir.pages[0].blocks[1].kind,
            BlockKind::Text("First paragraph.".to_owned())
        );
        let paragraph_style = &ir.pages[0].blocks[1].lines[0].style;
        assert_eq!(paragraph_style.font_size, 14.0);
        assert_eq!(paragraph_style.color.red, 1.0);
        assert_eq!(paragraph_style.line_height, 1.5);
        assert_eq!(paragraph_style.text_align, TextAlign::Center);
        assert_eq!(paragraph_style.text_indent, 12.0);
        assert_eq!(
            paragraph_style.font,
            Some(ResourceRef {
                kind: ResourceKind::Font,
                name: "Georgia".to_owned(),
                ..Default::default()
            })
        );
        assert_eq!(ir.resources.len(), 1);
        assert_eq!(
            ir.pages[1].blocks[0].kind,
            BlockKind::Text("Second chapter.".to_owned())
        );
        assert_eq!(ir.pages[1].reading_order, vec![0]);
    }

    fn epub_image_archive() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("META-INF/container.xml", options)
                .expect("start container");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                )
                .expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("start opf");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata><title>Image Book</title></metadata><manifest><item id="c1" href="chapters/ch1.xhtml" media-type="application/xhtml+xml"/><item id="img1" href="images/pic.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/></spine></package>"#,
                )
                .expect("write opf");
            writer
                .start_file("OEBPS/chapters/ch1.xhtml", options)
                .expect("start ch1");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><div><p>Nested text</p><img src="../images/pic.png" alt="Cover"/></div></body></html>"#,
                )
                .expect("write ch1");
            writer
                .start_file("OEBPS/images/pic.png", options)
                .expect("start image");
            writer.write_all(b"PNGDATA").expect("write image");
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn converts_nested_block_and_image_with_alt_text() {
        let bytes = epub_image_archive();
        let package = EpubPackage::parse(&bytes).expect("parse image epub");
        assert_eq!(
            package
                .images
                .get("OEBPS/images/pic.png")
                .map(Vec::as_slice),
            Some(b"PNGDATA".as_slice())
        );
        let ir = epub_to_ir(&bytes).expect("convert image epub");
        assert_eq!(ir.pages.len(), 1);
        assert_eq!(ir.pages[0].blocks.len(), 2);
        assert_eq!(
            ir.pages[0].blocks[0].kind,
            BlockKind::Text("Nested text".to_owned())
        );
        match &ir.pages[0].blocks[1].kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource,
                    &Some(ResourceRef {
                        kind: ResourceKind::Image,
                        name: "OEBPS/images/pic.png".to_owned(),
                        bytes: b"PNGDATA".to_vec(),
                    })
                );
                assert_eq!(alt.as_deref(), Some("Cover"));
            }
            other => panic!("expected image block, got {other:?}"),
        }
        assert_eq!(ir.resources.len(), 1);
        assert_eq!(ir.resources[0].kind, ResourceKind::Image);
    }

    fn epub_table_archive() -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("META-INF/container.xml", options)
                .expect("start container");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                )
                .expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("start opf");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata><title>Table Book</title></metadata><manifest><item id="c1" href="chapters/ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#,
                )
                .expect("write opf");
            writer
                .start_file("OEBPS/chapters/ch1.xhtml", options)
                .expect("start ch1");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><table><tr><th colspan="2">Header</th></tr><tr><td rowspan="2">A</td><td>B</td></tr><tr><td>C</td></tr></table></body></html>"#,
                )
                .expect("write ch1");
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn applies_cell_css_to_table_text_blocks() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("META-INF/container.xml", options)
                .expect("container");
            writer.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#).expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("opf");
            writer.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata><title>Cell CSS</title></metadata><manifest><item id="c1" href="chapters/ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#).expect("write opf");
            writer
                .start_file("OEBPS/chapters/ch1.xhtml", options)
                .expect("ch1");
            writer.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><style>td.big { font-size: 18pt; color: #FF0000; text-align: right; }</style></head><body><table><tr><td class="big">Big</td><td>Norm</td></tr></table></body></html>"#).expect("write ch1");
            writer.finish().expect("finish zip");
        }
        let ir = epub_to_ir(&cursor.into_inner()).expect("convert cell css");
        let big = ir.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Text(t) if t == "Big"))
            .expect("big cell text");
        assert_eq!(big.lines[0].style.font_size, 18.0);
        assert!(big.lines[0].style.color.red > 0.9);
        assert!(big.lines[0].style.color.green < 0.1);
        assert!(big.bbox.x > 400.0, "right aligned x: {}", big.bbox.x);
        let norm = ir.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(&block.kind, BlockKind::Text(t) if t == "Norm"))
            .expect("normal cell text");
        assert_eq!(norm.lines[0].style.font_size, 12.0);
        assert_eq!(norm.bbox.x, 72.0);
    }

    #[test]
    fn converts_nested_html_tables_without_duplicate_text() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("META-INF/container.xml", options)
                .expect("start container");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                )
                .expect("write container");
            writer
                .start_file("OEBPS/content.opf", options)
                .expect("start opf");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata><title>Nested</title></metadata><manifest><item id="c1" href="chapters/ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#,
                )
                .expect("write opf");
            writer
                .start_file("OEBPS/chapters/ch1.xhtml", options)
                .expect("start ch1");
            writer
                .write_all(
                    br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><table><tr><td>Outer<table><tr><td>Inner</td></tr></table></td><td>Right</td></tr></table></body></html>"#,
                )
                .expect("write ch1");
            writer.finish().expect("finish zip");
        }
        let ir = epub_to_ir(&cursor.into_inner()).expect("convert nested epub table");
        let table_count = ir.pages[0]
            .blocks
            .iter()
            .filter(|block| matches!(block.kind, BlockKind::Table { .. }))
            .count();
        assert_eq!(table_count, 2, "outer and nested table emitted");
        let texts: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Outer", "Right", "Inner"], "{texts:?}");
    }

    #[test]
    fn converts_html_table_with_colspan_and_cell_text() {
        let ir = epub_to_ir(&epub_table_archive()).expect("convert table epub");
        assert_eq!(ir.pages.len(), 1);
        let blocks = &ir.pages[0].blocks;
        assert!(blocks.iter().any(|block| block.kind
            == BlockKind::Table {
                rows: 3,
                columns: 2,
                row_spans: vec![1, 2, 1, 1],
                column_widths: Vec::new(),
            }));
        let texts: Vec<String> = blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Header", "A", "B", "C"]);
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Picks `(extension, media_type)` for an image payload by magic number first
/// and the resource name's extension second; unknown formats fall back to
/// `bin`/`application/octet-stream`.
fn image_kind(name: &str, data: &[u8]) -> (&'static str, &'static str) {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        ("jpeg", "image/jpeg")
    } else if data.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        ("webp", "image/webp")
    } else if data.starts_with(b"<svg") || data.starts_with(b"<?xml") {
        ("svg", "image/svg+xml")
    } else {
        let extension = name
            .rsplit('.')
            .next()
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let extension: &'static str = match extension.as_str() {
            "png" => "png",
            "jpg" | "jpeg" => "jpeg",
            "gif" => "gif",
            "webp" => "webp",
            "svg" => "svg",
            _ => "bin",
        };
        let media_type: &'static str = match extension {
            "png" => "image/png",
            "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        (extension, media_type)
    }
}

/// Writes an IR document to an EPUB 3 package.
pub fn ir_to_epub(document: &IrDocument) -> Result<Vec<u8>, EpubError> {
    use std::io::Write as _;

    let running = pagella_ir::docx_running_aux(document);
    let output_pages = pagella_ir::docx_output_pages(document);
    let total_pages = output_pages.len().max(1);

    // Pre-resolve the document's image resources: same-named non-empty
    // `document.resources` entries take priority, then the block's own bytes.
    let resource_bytes: HashMap<&str, &[u8]> = document
        .resources
        .iter()
        .filter(|resource| resource.kind == ResourceKind::Image && !resource.bytes.is_empty())
        .map(|resource| (resource.name.as_str(), resource.bytes.as_slice()))
        .collect();
    let mut image_parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut image_names: HashMap<String, String> = HashMap::new();
    let mut next_image = 1usize;
    let mut resolve_image = |name: &str, block_bytes: &[u8]| -> Option<String> {
        let data = resource_bytes.get(name).copied().unwrap_or(block_bytes);
        if data.is_empty() {
            return None;
        }
        let image_name = image_names.get(name).cloned().or_else(|| {
            let (extension, _media_type) = image_kind(name, data);
            let part = format!("image{next_image}.{extension}");
            next_image += 1;
            image_names.insert(name.to_owned(), part.clone());
            Some(part)
        })?;
        Some(format!("images/{image_name}"))
    };

    let mut chapters = Vec::new();
    for (index, output_page) in output_pages.iter().enumerate() {
        let page_number = index + 1;
        let mut body = String::new();
        let header = running.headers.get(index).cloned().unwrap_or_default();
        if !header.trim().is_empty() {
            let text =
                pagella_ir::render_text_placeholders_for_page(&header, page_number, total_pages);
            body.push_str("<p class=\"docx-header\">");
            body.push_str(&xml_escape(&text));
            body.push_str("</p>\n");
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
                let text = match &block.kind {
                    BlockKind::Text(text) => text.clone(),
                    BlockKind::Table { .. } => block
                        .lines
                        .iter()
                        .map(|line| line.text.clone())
                        .collect::<Vec<_>>()
                        .join(" "),
                    _ => String::new(),
                };
                let text = pagella_ir::render_text_placeholders_for_page_with_aux(
                    &text,
                    page_number,
                    total_pages,
                    &running,
                    index,
                );
                if text.trim().is_empty() {
                    if let BlockKind::Image { resource, alt } = &block.kind {
                        let Some(resource) = resource else {
                            continue;
                        };
                        let Some(src) = resolve_image(&resource.name, resource.bytes.as_slice())
                        else {
                            continue;
                        };
                        body.push_str("<img src=\"");
                        body.push_str(&src);
                        body.push('"');
                        if let Some(alt) = alt.clone().filter(|alt| !alt.is_empty()) {
                            body.push_str(" alt=\"");
                            body.push_str(&xml_escape(alt.as_str()));
                            body.push('"');
                        }
                        body.push_str("/>\n");
                    }
                    continue;
                }
                body.push_str("<p>");
                body.push_str(&xml_escape(&text));
                body.push_str("</p>\n");
            }
        }
        if let Some(notes) = running.notes.get(index) {
            for note in notes {
                let text =
                    pagella_ir::render_text_placeholders_for_page(note, page_number, total_pages);
                if text.trim().is_empty() {
                    continue;
                }
                body.push_str("<p class=\"docx-note\">");
                body.push_str(&xml_escape(&text));
                body.push_str("</p>\n");
            }
        }
        let footer = running.footers.get(index).cloned().unwrap_or_default();
        if !footer.trim().is_empty() {
            let text =
                pagella_ir::render_text_placeholders_for_page(&footer, page_number, total_pages);
            body.push_str("<p class=\"docx-footer\">");
            body.push_str(&xml_escape(&text));
            body.push_str("</p>\n");
        }
        let xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"zh-CN\"><head><meta charset=\"utf-8\"/><title>Chapter {n}</title></head><body>{body}</body></html>",
            n = page_number
        );
        chapters.push((format!("chapter{}.xhtml", page_number), xhtml));
    }

    // Collect the unique image payloads emitted by the chapters above.
    for (name, image_name) in &image_names {
        if image_parts.iter().any(|(part, _)| part == image_name) {
            continue;
        }
        let data = resource_bytes
            .get(name.as_str())
            .copied()
            .unwrap_or_else(|| {
                document
                    .resources
                    .iter()
                    .find(|resource| resource.kind == ResourceKind::Image && resource.name == *name)
                    .map(|resource| resource.bytes.as_slice())
                    .unwrap_or(&[])
            });
        if !data.is_empty() {
            image_parts.push((image_name.clone(), data.to_vec()));
        }
    }

    let nav_items: String = chapters
        .iter()
        .enumerate()
        .map(|(index, (name, _))| format!("<li><a href=\"{name}\">Chapter {}</a></li>", index + 1))
        .collect();
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<nav xmlns=\"http://www.w3.org/1999/xhtml\" epub:type=\"toc\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><ol>{nav_items}</ol></nav>"
    );

    let mut manifest_items = vec![
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>".to_string(),
    ];
    for (index, (name, _)) in chapters.iter().enumerate() {
        manifest_items.push(format!(
            "<item id=\"chapter{}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>",
            index + 1
        ));
    }
    for (image_name, data) in &image_parts {
        let (_, media_type) = image_kind(image_name, data);
        manifest_items.push(format!(
            "<item id=\"{}\" href=\"images/{image_name}\" media-type=\"{media_type}\"/>",
            image_name
                .rsplit_once('.')
                .map_or("image", |(stem, _)| stem)
        ));
    }
    let manifest_items = manifest_items.join("\n    ");
    let spine_items: String = (1..=chapters.len())
        .map(|index| format!("<itemref idref=\"chapter{index}\"/>"))
        .collect::<Vec<_>>()
        .join("\n    ");
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\">\n  <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n    <dc:identifier id=\"book-id\">urn:pagella:epub:1</dc:identifier>\n    <dc:title>Pagella Document</dc:title>\n    <dc:language>zh-CN</dc:language>\n  </metadata>\n  <manifest>\n    <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n    {manifest_items}\n  </manifest>\n  <spine>\n    {spine_items}\n  </spine>\n</package>"
    );

    let container = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

    let mut buffer = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut buffer));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mimetype", stored)
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.write_all(b"application/epub+zip")
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("META-INF/container.xml", deflated)
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.write_all(container.as_bytes())
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.start_file("OEBPS/content.opf", deflated)
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.write_all(opf.as_bytes())
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.start_file("OEBPS/nav.xhtml", deflated)
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        zip.write_all(nav.as_bytes())
            .map_err(|error| EpubError::Zip(error.to_string()))?;
        for (name, content) in &chapters {
            zip.start_file(format!("OEBPS/{name}"), deflated)
                .map_err(|error| EpubError::Zip(error.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|error| EpubError::Zip(error.to_string()))?;
        }
        for (image_name, data) in &image_parts {
            let mut name = "OEBPS/images/".to_owned();
            name.push_str(image_name);
            zip.start_file(&name, stored)
                .map_err(|error| EpubError::Zip(error.to_string()))?;
            zip.write_all(data)
                .map_err(|error| EpubError::Zip(error.to_string()))?;
        }
        zip.finish()
            .map_err(|error| EpubError::Zip(error.to_string()))?;
    }
    Ok(buffer)
}

/// EPUB writer module.
pub mod doc_writer {
    use pagella_ir::{Document as IrDocument, source::SourceFormat, spec::DocWriter};
    /// EPUB writer (EPUB 3 package).
    pub struct EpubWriter;
    impl DocWriter for EpubWriter {
        fn format() -> SourceFormat {
            SourceFormat::Epub
        }
        fn write(document: &IrDocument) -> Result<Vec<u8>, pagella_ir::IrError> {
            crate::ir_to_epub(document)
                .map_err(|error| pagella_ir::IrError::Other(error.to_string()))
        }
    }
}

#[cfg(test)]
mod writer_tests {
    use super::*;
    use std::io::Write;

    fn sample_ir() -> IrDocument {
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![Block {
                    bbox: Rect::new(72.0, 72.0, 400.0, 20.0),
                    kind: BlockKind::Text("Hello EPUB 世界".to_owned()),
                    lines: vec![Line {
                        bbox: Rect::new(72.0, 72.0, 400.0, 20.0),
                        baseline: 88.0,
                        glyphs: Vec::new(),
                        text: "Hello EPUB 世界".to_owned(),
                        style: Style::default(),
                    }],
                    reading_order: 0,
                }],
                reading_order: vec![0],
            }],
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Epub,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_epub3_and_reads_back() {
        let document = sample_ir();
        let bytes = ir_to_epub(&document).expect("write epub");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).expect("zip");
        let mut mimetype = String::new();
        archive
            .by_name("mimetype")
            .expect("mimetype")
            .read_to_string(&mut mimetype)
            .expect("read mimetype");
        assert_eq!(mimetype, "application/epub+zip");
        let back = epub_to_ir(&bytes).expect("read epub");
        let texts: Vec<String> = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Hello EPUB")), "{texts:?}");
    }

    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn image_ir() -> IrDocument {
        let image = Block {
            bbox: Rect::new(72.0, 100.0, 120.0, 80.0),
            kind: BlockKind::Image {
                resource: Some(ResourceRef {
                    kind: ResourceKind::Image,
                    name: "word/media/pic.png".to_owned(),
                    bytes: TINY_PNG.to_vec(),
                }),
                alt: Some("Cover".to_owned()),
            },
            lines: Vec::new(),
            reading_order: 1,
        };
        IrDocument {
            pages: vec![Page {
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::new(72.0, 72.0, 400.0, 20.0),
                        kind: BlockKind::Text("Cover page".to_owned()),
                        lines: Vec::new(),
                        reading_order: 0,
                    },
                    image,
                ],
                reading_order: vec![0, 1],
            }],
            resources: vec![ResourceRef {
                kind: ResourceKind::Image,
                name: "word/media/pic.png".to_owned(),
                bytes: TINY_PNG.to_vec(),
            }],
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Epub,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    fn read_part_bytes<B: std::io::Read + std::io::Seek>(
        archive: &mut zip::ZipArchive<B>,
        name: &str,
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .expect(name)
            .read_to_end(&mut bytes)
            .expect("read part");
        bytes
    }

    #[test]
    fn writes_image_resource_into_epub_and_reads_back() {
        let document = image_ir();
        let bytes = ir_to_epub(&document).expect("write epub");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("open zip");
        let names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .map(|entry| entry.name().to_owned())
            })
            .collect();
        assert!(
            names.contains(&"OEBPS/images/image1.png".to_owned()),
            "missing image part: {names:?}"
        );
        assert_eq!(
            read_part_bytes(&mut archive, "OEBPS/images/image1.png"),
            TINY_PNG,
            "image bytes must round-trip"
        );
        let opf =
            String::from_utf8(read_part_bytes(&mut archive, "OEBPS/content.opf")).expect("utf8");
        assert!(
            opf.contains("id=\"image1\"")
                && opf.contains("images/image1.png")
                && opf.contains("media-type=\"image/png\""),
            "manifest missing image item: {opf}"
        );
        drop(archive);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).expect("open zip");
        let xhtml =
            String::from_utf8(read_part_bytes(&mut archive, "OEBPS/chapter1.xhtml")).expect("utf8");
        assert!(
            xhtml.contains(r#"<img src="images/image1.png" alt="Cover"/>"#),
            "chapter missing img tag: {xhtml}"
        );
        let back = epub_to_ir(&bytes).expect("read epub");
        let image_block = back
            .pages
            .iter()
            .flat_map(|page| &page.blocks)
            .find(|block| matches!(&block.kind, BlockKind::Image { .. }))
            .expect("image block lost");
        match &image_block.kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource.as_ref().map(|r| r.bytes.as_slice()),
                    Some(TINY_PNG),
                    "image bytes must survive round trip"
                );
                assert_eq!(alt.as_deref(), Some("Cover"));
            }
            other => panic!("unexpected block kind: {other:?}"),
        }
    }

    #[test]
    fn error_display_and_debug() {
        let cases: Vec<(EpubError, &str)> = vec![
            (EpubError::Zip("bad".into()), "EPUB zip error: bad"),
            (
                EpubError::MissingPart("x".into()),
                "EPUB package is missing required part: x",
            ),
            (
                EpubError::Encoding("e".into()),
                "EPUB text part is not UTF-8: e",
            ),
            (EpubError::Xml("x".into()), "EPUB XML error: x"),
            (
                EpubError::MissingRootfile,
                "EPUB container.xml has no rootfile",
            ),
        ];
        for (error, expected) in &cases {
            assert_eq!(error.to_string(), *expected);
            assert!(!format!("{error:?}").is_empty());
        }
    }

    #[test]
    fn error_is_std_error() {
        fn is_error(_e: &dyn std::error::Error) {}
        is_error(&EpubError::Zip("x".into()));
        is_error(&EpubError::MissingPart("x".into()));
        is_error(&EpubError::Encoding("x".into()));
        is_error(&EpubError::Xml("x".into()));
        is_error(&EpubError::MissingRootfile);
    }

    #[test]
    fn metadata_default_is_empty() {
        let meta = EpubMetadata::default();
        assert!(meta.title.is_none());
        assert!(meta.language.is_none());
        assert!(meta.identifier.is_none());
    }

    #[test]
    fn parse_rejects_non_zip_bytes() {
        let result = EpubPackage::parse(b"not a zip");
        assert!(matches!(result, Err(EpubError::Zip(_))));
    }

    #[test]
    fn parse_rejects_missing_container() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("mimetype", options).unwrap();
            writer.write_all(b"application/epub+zip").unwrap();
            writer.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let result = EpubPackage::parse(&bytes);
        assert!(matches!(result, Err(EpubError::MissingPart(_))));
    }

    #[test]
    fn parse_rejects_container_without_rootfile() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("mimetype", options).unwrap();
            writer.write_all(b"application/epub+zip").unwrap();
            writer
                .start_file("META-INF/container.xml", options)
                .unwrap();
            writer
                .write_all(b"<?xml version=\"1.0\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles/></container>")
                .unwrap();
            writer.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let result = EpubPackage::parse(&bytes);
        assert!(matches!(result, Err(EpubError::MissingRootfile)));
    }
}
