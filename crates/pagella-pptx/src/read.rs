//! PPTX (PresentationML) reader for Pagella document IR.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, ResourceKind, ResourceRef, Style,
    source::{ConversionLoss, SourceFormat},
};
use roxmltree::Document as XmlDocument;
use zip::ZipArchive;

use crate::{EMU_PER_POINT, PptxError};

fn read_text_part(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<String, PptxError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|error| PptxError::Zip(error.to_string()))?;
    let mut buf = String::new();
    entry
        .read_to_string(&mut buf)
        .map_err(|error| PptxError::Write(error.to_string()))?;
    Ok(buf)
}

fn shape_bbox(shape: roxmltree::Node<'_, '_>) -> Option<Rect> {
    let xfrm = shape
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "xfrm")?;
    let off = xfrm
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "off")?;
    let ext = xfrm
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "ext")?;
    let x = off.attribute("x")?.parse::<f64>().ok()? / EMU_PER_POINT;
    let y = off.attribute("y")?.parse::<f64>().ok()? / EMU_PER_POINT;
    let width = ext.attribute("cx")?.parse::<f64>().ok()? / EMU_PER_POINT;
    let height = ext.attribute("cy")?.parse::<f64>().ok()? / EMU_PER_POINT;
    (x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite())
        .then_some(Rect::new(x, y, width, height))
}

fn append_table_blocks(
    shape: roxmltree::Node<'_, '_>,
    fallback: Rect,
    blocks: &mut Vec<Block>,
    reading_order: &mut u32,
) -> bool {
    let Some(table) = shape
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "tbl")
    else {
        return false;
    };
    let rows: Vec<_> = table
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "tr")
        .collect();
    if rows.is_empty() {
        return false;
    }
    let mut columns = 0usize;
    let mut row_spans = Vec::new();
    let mut cell_texts = Vec::new();
    for row in &rows {
        let cells: Vec<_> = row
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "tc")
            .collect();
        columns = columns.max(cells.len());
        for cell in cells {
            row_spans.push(1usize);
            let text: String = cell
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "t")
                .filter_map(|node| node.text())
                .collect();
            if !text.is_empty() {
                cell_texts.push(text);
            }
        }
    }
    if columns == 0 {
        return false;
    }
    let bbox = shape_bbox(shape).unwrap_or(fallback);
    blocks.push(Block {
        bbox,
        kind: BlockKind::Table {
            rows: rows.len(),
            columns,
            row_spans,
            column_widths: Vec::new(),
        },
        lines: Vec::new(),
        reading_order: *reading_order,
    });
    *reading_order += 1;
    for (index, text) in cell_texts.into_iter().enumerate() {
        let y = bbox.y + 14.0 + index as f64 * 14.0;
        let cell_bbox = Rect::new(bbox.x, y, bbox.width.max(10.0), 14.0);
        blocks.push(Block {
            bbox: cell_bbox,
            kind: BlockKind::Text(text.clone()),
            lines: vec![Line {
                bbox: cell_bbox,
                baseline: y + 11.0,
                glyphs: Vec::new(),
                text,
                style: Style::default(),
            }],
            reading_order: *reading_order,
        });
        *reading_order += 1;
    }
    true
}

fn read_optional_text(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn read_media_bytes(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn resolve_target(base_dir: &str, target: &str) -> String {
    if let Some(stripped) = target.strip_prefix('/') {
        return stripped.to_owned();
    }
    let mut parts: Vec<&str> = base_dir
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for segment in target.split('/') {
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

fn slide_relationships(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    slide_path: &str,
) -> HashMap<String, String> {
    let mut relations = HashMap::new();
    let (dir, file) = slide_path.rsplit_once('/').unwrap_or(("", slide_path));
    let rels_path = format!("{dir}/_rels/{file}.rels");
    let Some(rels_xml) = read_optional_text(archive, &rels_path) else {
        return relations;
    };
    let Ok(xml) = XmlDocument::parse(&rels_xml) else {
        return relations;
    };
    for relationship in xml
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
    {
        let Some(id) = relationship.attribute("Id") else {
            continue;
        };
        let Some(target) = relationship.attribute("Target") else {
            continue;
        };
        relations.insert(id.to_owned(), resolve_target(dir, target));
    }
    relations
}

fn picture_alt(shape: roxmltree::Node<'_, '_>) -> Option<String> {
    shape
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cNvPr")
        .and_then(|node| {
            node.attributes()
                .find(|attribute| attribute.name() == "descr")
                .or_else(|| {
                    node.attributes()
                        .find(|attribute| attribute.name() == "title")
                })
                .map(|attribute| attribute.value().to_owned())
        })
        .filter(|value| !value.is_empty())
}

/// Reads a PPTX package into an IR document.
pub fn pptx_to_ir(bytes: &[u8]) -> Result<IrDocument, PptxError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| PptxError::Zip(error.to_string()))?;
    let presentation = read_text_part(&mut archive, "ppt/presentation.xml")?;
    let pres_doc = XmlDocument::parse(&presentation)
        .map_err(|error| PptxError::Write(format!("presentation.xml: {error}")))?;

    let (page_width, page_height) = pres_doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "sldSz")
        .map(|n| {
            let w = n
                .attribute("cx")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(9_144_000.0)
                / EMU_PER_POINT;
            let h = n
                .attribute("cy")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(6_858_000.0)
                / EMU_PER_POINT;
            (w, h)
        })
        .unwrap_or((720.0, 540.0));

    let rels_xml = read_text_part(&mut archive, "ppt/_rels/presentation.xml.rels")?;
    let rels_doc = XmlDocument::parse(&rels_xml)
        .map_err(|error| PptxError::Write(format!("presentation.xml.rels: {error}")))?;
    let mut slide_paths = Vec::new();
    for sld_id in pres_doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sldId")
    {
        let rid = sld_id
            .attribute("id")
            .or_else(|| sld_id.attribute("r:id"))
            .unwrap_or("");
        if let Some(rel) = rels_doc.descendants().find(|n| {
            n.is_element()
                && n.tag_name().name() == "Relationship"
                && n.attribute("Id") == Some(rid)
        }) {
            if let Some(target) = rel.attribute("Target") {
                let path = if target.starts_with("ppt/") {
                    target.to_owned()
                } else {
                    format!("ppt/{target}")
                };
                slide_paths.push(path);
            }
        }
    }
    if slide_paths.is_empty() {
        // Fallback to enumerating ppt/slides/slideN.xml
        let mut names: Vec<String> = archive
            .file_names()
            .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
            .map(str::to_owned)
            .collect();
        names.sort();
        slide_paths = names;
    }

    let mut pages = Vec::new();
    let mut resources: Vec<ResourceRef> = Vec::new();
    for path in &slide_paths {
        let slide_xml = match read_text_part(&mut archive, path) {
            Ok(x) => x,
            Err(_) => continue,
        };
        let slide_doc = XmlDocument::parse(&slide_xml)
            .map_err(|error| PptxError::Write(format!("{path}: {error}")))?;
        let slide_rels = slide_relationships(&mut archive, path);
        let mut blocks = Vec::new();
        let mut reading_order = 0u32;
        for shape in slide_doc.descendants().filter(|node| {
            node.is_element() && matches!(node.tag_name().name(), "sp" | "graphicFrame" | "pic")
        }) {
            let fallback = Rect::new(40.0, 40.0 + reading_order as f64 * 20.0, 400.0, 18.0);
            if shape.tag_name().name() == "pic" {
                let Some(embed) = shape
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "blip")
                    .and_then(|blip| {
                        blip.attributes()
                            .find(|attribute| attribute.name() == "embed")
                            .map(|attribute| attribute.value().to_owned())
                    })
                else {
                    continue;
                };
                let Some(target) = slide_rels.get(&embed).cloned() else {
                    continue;
                };
                if !target.starts_with("ppt/media/") {
                    continue;
                }
                let bytes = read_media_bytes(&mut archive, &target);
                let resource = if let Some(existing) = resources.iter_mut().find(|resource| {
                    resource.kind == ResourceKind::Image && resource.name == target
                }) {
                    if let Some(bytes) = &bytes {
                        if existing.bytes.is_empty() {
                            existing.bytes = bytes.clone();
                        }
                    }
                    existing.clone()
                } else {
                    let resource = ResourceRef {
                        kind: ResourceKind::Image,
                        name: target,
                        bytes: bytes.unwrap_or_default(),
                    };
                    resources.push(resource.clone());
                    resource
                };
                let bbox = shape_bbox(shape).unwrap_or(fallback);
                blocks.push(Block {
                    bbox,
                    kind: BlockKind::Image {
                        resource: Some(resource),
                        alt: picture_alt(shape),
                    },
                    lines: Vec::new(),
                    reading_order,
                });
                reading_order += 1;
                continue;
            }
            if shape.tag_name().name() == "graphicFrame"
                && append_table_blocks(shape, fallback, &mut blocks, &mut reading_order)
            {
                continue;
            }
            if shape.tag_name().name() != "sp" {
                continue;
            }
            let paragraphs: Vec<String> = shape
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "p")
                .map(|para| {
                    para.descendants()
                        .filter(|node| node.is_element() && node.tag_name().name() == "t")
                        .filter_map(|node| node.text())
                        .collect::<String>()
                })
                .filter(|text| !text.is_empty())
                .collect();
            if paragraphs.is_empty() {
                continue;
            }
            let bbox = shape_bbox(shape).unwrap_or(fallback);
            for text in paragraphs {
                blocks.push(Block {
                    bbox,
                    kind: BlockKind::Text(text.clone()),
                    lines: vec![Line {
                        bbox,
                        baseline: bbox.y + 14.0,
                        glyphs: Vec::new(),
                        text,
                        style: Style::default(),
                    }],
                    reading_order,
                });
                reading_order += 1;
            }
        }
        pages.push(Page {
            width: page_width,
            height: page_height,
            blocks,
            reading_order: (0..reading_order).collect(),
        });
    }
    Ok(IrDocument {
        pages,
        resources,
        annotations: Vec::new(),
        source_format: SourceFormat::Pptx,
        losses: ConversionLoss::default(),
    })
}
