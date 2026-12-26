//! PPTX (PresentationML) reader for Pagella document IR.

use std::io::{Cursor, Read};

use pagella_ir::{
    Block, BlockKind, Document as IrDocument, Line, Page, Rect, Style,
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
    for path in &slide_paths {
        let slide_xml = match read_text_part(&mut archive, path) {
            Ok(x) => x,
            Err(_) => continue,
        };
        let slide_doc = XmlDocument::parse(&slide_xml)
            .map_err(|error| PptxError::Write(format!("{path}: {error}")))?;
        let mut blocks = Vec::new();
        let mut reading_order = 0u32;
        for para in slide_doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            let text: String = para
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "t")
                .filter_map(|n| n.text())
                .collect();
            if text.is_empty() {
                continue;
            }
            let y = 40.0 + reading_order as f64 * 20.0;
            blocks.push(Block {
                bbox: Rect::new(40.0, y, 400.0, 18.0),
                kind: BlockKind::Text(text.clone()),
                lines: vec![Line {
                    bbox: Rect::new(40.0, y, 400.0, 18.0),
                    baseline: y + 14.0,
                    glyphs: Vec::new(),
                    text,
                    style: Style::default(),
                }],
                reading_order,
            });
            reading_order += 1;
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
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: SourceFormat::Pptx,
        losses: ConversionLoss::default(),
    })
}
