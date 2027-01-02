//! Minimal WordprocessingML writer for Pagella IR documents.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Write};

use pagella_ir::source::LossRecord;
use pagella_ir::{Block, BlockKind, Document as IrDocument};

use crate::{DocxAuxInfo, DocxError, DocxSection, parse_sections_json};

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

const BORDERS: &str = "<w:tblBorders><w:top w:val=\"single\" w:sz=\"4\"/><w:left w:val=\"single\" w:sz=\"4\"/><w:bottom w:val=\"single\" w:sz=\"4\"/><w:right w:val=\"single\" w:sz=\"4\"/><w:insideH w:val=\"single\" w:sz=\"4\"/><w:insideV w:val=\"single\" w:sz=\"4\"/></w:tblBorders>";

#[derive(Clone, Default)]
struct AuxParagraph {
    text: String,
    info: Option<DocxAuxInfo>,
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn body_paragraph(text: &str) -> String {
    let mut out = String::from("<w:p>");
    let mut rest = text;
    loop {
        let mut next: Option<(usize, &str, &str)> = None;
        for (prefix, kind) in [
            ("{{FN:", "fn"),
            ("{{EN:", "en"),
            ("{{CM:", "cm"),
            ("{{FLD:", "fld"),
        ] {
            if let Some(pos) = rest.find(prefix)
                && next.is_none_or(|(best, _, _)| pos < best)
            {
                next = Some((pos, prefix, kind));
            }
        }
        let Some((pos, prefix, kind)) = next else {
            out.push_str(&run_text(rest));
            break;
        };
        out.push_str(&run_text(&rest[..pos]));
        let after = &rest[pos + prefix.len()..];
        if let Some(end) = after.find("}}") {
            if kind == "fld" && end > 0 {
                let inner = &after[..end];
                let mut parts = inner.splitn(3, '|');
                let _field_kind = parts.next();
                let instr = parts.next().unwrap_or("");
                let display = parts.next().unwrap_or("");
                if !instr.is_empty() {
                    out.push_str(&format!(
                        "<w:fldSimple w:instr=\"{}\"><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:fldSimple>",
                        escape_xml(&percent_decode(instr)),
                        escape_xml(&percent_decode(display))
                    ));
                    rest = &after[end + 2..];
                    continue;
                }
            } else if kind != "fld" && end > 0 {
                let id = &after[..end];
                let reference = match kind {
                    "fn" => format!("<w:footnoteReference w:id=\"{}\"/>", escape_xml(id)),
                    "en" => format!("<w:endnoteReference w:id=\"{}\"/>", escape_xml(id)),
                    _ => format!("<w:commentReference w:id=\"{}\"/>", escape_xml(id)),
                };
                out.push_str(&format!("<w:r>{reference}</w:r>"));
                rest = &after[end + 2..];
                continue;
            }
        }
        out.push_str(&run_text(prefix));
        rest = &rest[pos + prefix.len()..];
    }
    out.push_str("</w:p>");
    out
}

/// Collects cell texts for a table from the consecutive `Text` blocks that
/// follow it, returning `(cells, consumed_blocks)`.
///
/// Two producer conventions are recognised:
/// * spreadsheet-style rows: `rows` text blocks whose `\t`-separated fields
///   match `columns`;
/// * cell-style (DOCX/EPUB): one text block per non-empty cell in row-major
///   order, skipping vertical-merge continuation cells.
fn table_cell_texts(
    following: &[Block],
    rows: usize,
    columns: usize,
    row_spans: &[usize],
) -> (Vec<Vec<String>>, usize) {
    let mut cells = vec![vec![String::new(); columns]; rows];
    if rows == 0 || columns == 0 {
        return (cells, 0);
    }
    let available: Vec<&str> = following
        .iter()
        .map_while(|block| match &block.kind {
            BlockKind::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if available.is_empty() {
        return (cells, 0);
    }
    let tab_rows = if available.len() >= rows
        && rows > 0
        && available[..rows]
            .iter()
            .all(|text| text.split('\t').count() == columns)
    {
        Some(rows)
    } else if available.len() <= rows
        && available
            .iter()
            .all(|text| text.split('\t').count() == columns)
        && (available.len() == rows || available.iter().all(|text| text.contains('\t')))
    {
        Some(available.len())
    } else {
        None
    };
    if let Some(count) = tab_rows {
        let start = rows - count;
        for (offset, text) in available[..count].iter().enumerate() {
            for (column, field) in text.split('\t').enumerate().take(columns) {
                cells[start + offset][column] = field.to_owned();
            }
        }
        return (cells, count);
    }
    let mut consumed = 0usize;
    let mut cell_index = 0usize;
    'outer: for row_cells in &mut cells {
        for cell in row_cells.iter_mut().take(columns) {
            let continuation = row_spans.get(cell_index).copied().unwrap_or(1) == 0;
            cell_index += 1;
            if continuation {
                continue;
            }
            if consumed >= available.len() {
                break 'outer;
            }
            *cell = available[consumed].to_owned();
            consumed += 1;
        }
    }
    (cells, consumed)
}

fn table(
    rows: usize,
    columns: usize,
    row_spans: &[usize],
    widths: &[f64],
    cells: &[Vec<String>],
) -> String {
    let grid: String = (0..columns)
        .map(|index| {
            let width = widths
                .get(index)
                .copied()
                .unwrap_or(1440.0)
                .max(0.0)
                .round() as u64;
            format!("<w:gridCol w:w=\"{width}\"/>")
        })
        .collect();
    let total = rows * columns;
    let mut hspans = vec![1usize; total];
    let mut restarts = vec![false; total];
    let mut continuations = vec![false; total];
    let mut omitted = vec![false; total];
    for (r0, c0, r1, c1) in pagella_ir::decode_table_merges(rows, columns, row_spans) {
        let h = c1 - c0 + 1;
        let v = r1 - r0 + 1;
        hspans[r0 * columns + c0] = h;
        if v > 1 {
            restarts[r0 * columns + c0] = true;
        }
        for r in r0 + 1..=r1 {
            hspans[r * columns + c0] = h;
            continuations[r * columns + c0] = true;
        }
        for r in r0..=r1 {
            for c in c0 + 1..=c1 {
                omitted[r * columns + c] = true;
            }
        }
    }
    let mut body = String::new();
    for row in 0..rows {
        body.push_str("<w:tr>");
        for column in 0..columns {
            let index = row * columns + column;
            if omitted[index] {
                continue;
            }
            let hspan = hspans[index];
            let width = (column..column + hspan)
                .filter_map(|c| widths.get(c))
                .map(|w| w.max(0.0))
                .sum::<f64>();
            let width = if width > 0.0 {
                width.round() as u64
            } else {
                1440u64 * hspan as u64
            };
            body.push_str("<w:tc><w:tcPr>");
            if hspan > 1 {
                body.push_str(&format!("<w:gridSpan w:val=\"{hspan}\"/>"));
            }
            if restarts[index] {
                body.push_str("<w:vMerge w:val=\"restart\"/>");
            } else if continuations[index] {
                body.push_str("<w:vMerge/>");
            }
            body.push_str(&format!("<w:tcW w:w=\"{width}\" w:type=\"dxa\"/>"));
            body.push_str("</w:tcPr>");
            if !continuations[index] {
                let text = cells
                    .get(row)
                    .and_then(|row_cells| row_cells.get(column))
                    .map_or("", String::as_str);
                if text.is_empty() {
                    body.push_str("<w:p/>");
                } else {
                    body.push_str(&body_paragraph(text));
                }
            }
            body.push_str("</w:tc>");
        }
        body.push_str("</w:tr>");
    }
    format!(
        "<w:tbl><w:tblPr>{BORDERS}<w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{body}</w:tbl>"
    )
}

/// Builds `word/document.xml` from an IR document.
#[must_use]
pub fn ir_to_document_xml(document: &IrDocument) -> String {
    let mut aux = BTreeMap::new();
    document_xml(
        document,
        &HashMap::new(),
        &HashMap::new(),
        &HashMap::new(),
        &mut aux,
        &[],
        &HashMap::new(),
    )
}

fn image_drawing(rid: &str, id: usize, alt: Option<&str>, bbox: &pagella_ir::Rect) -> String {
    let cx = (bbox.width.max(1.0) * 12_700.0).round() as i64;
    let cy = (bbox.height.max(1.0) * 12_700.0).round() as i64;
    let description = escape_xml(alt.unwrap_or(""));
    format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\" descr=\"{description}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"image{id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
}

fn attributes_xml(attributes: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, value) in attributes {
        out.push_str(&format!(" {name}=\"{}\"", escape_xml(value)));
    }
    out
}

fn document_xml(
    document: &IrDocument,
    image_rids: &HashMap<String, String>,
    aux_markers: &HashMap<(usize, usize), String>,
    aux_infos: &HashMap<(usize, usize), DocxAuxInfo>,
    aux_paragraphs: &mut BTreeMap<String, Vec<AuxParagraph>>,
    sections: &[DocxSection],
    aux_rids: &HashMap<String, String>,
) -> String {
    let section_xml = |section: &DocxSection| -> String {
        let mut references = String::new();
        for (kind, part) in &section.headers {
            if let Some(rid) = aux_rids.get(part) {
                references.push_str(&format!(
                    "<w:headerReference w:type=\"{}\" r:id=\"{rid}\"/>",
                    escape_xml(kind)
                ));
            }
        }
        for (kind, part) in &section.footers {
            if let Some(rid) = aux_rids.get(part) {
                references.push_str(&format!(
                    "<w:footerReference w:type=\"{}\" r:id=\"{rid}\"/>",
                    escape_xml(kind)
                ));
            }
        }
        let mut page = String::new();
        if let Some(section_type) = &section.section_type {
            page.push_str(&format!("<w:type w:val=\"{}\"/>", escape_xml(section_type)));
        }
        if section.pg_sz.is_empty() {
            page.push_str("<w:pgSz w:w=\"11906\" w:h=\"16838\"/>");
        } else {
            page.push_str(&format!("<w:pgSz{}/>", attributes_xml(&section.pg_sz)));
        }
        if !section.pg_mar.is_empty() {
            page.push_str(&format!("<w:pgMar{}/>", attributes_xml(&section.pg_mar)));
        }
        if !section.col_items.is_empty() {
            let items: String = section
                .col_items
                .iter()
                .map(|attributes| format!("<w:col{}/>", attributes_xml(attributes)))
                .collect();
            page.push_str(&format!(
                "<w:cols{}>{items}</w:cols>",
                attributes_xml(&section.cols)
            ));
        } else if !section.cols.is_empty() {
            page.push_str(&format!("<w:cols{}/>", attributes_xml(&section.cols)));
        }
        if section.title_pg {
            page.push_str("<w:titlePg/>");
        }
        format!("<w:sectPr>{references}{page}</w:sectPr>")
    };
    let mut body = String::new();
    let mut image_id = 1usize;
    let mut emitted_blocks = 0usize;
    let mut next_break = 0usize;
    let emit_breaks = |body: &mut String, next_break: &mut usize, emitted: usize| {
        while *next_break + 1 < sections.len() {
            let Some(at) = sections[*next_break].break_after_block else {
                break;
            };
            if at > emitted {
                break;
            }
            let sect = section_xml(&sections[*next_break]);
            body.push_str(&format!("<w:p><w:pPr>{sect}</w:pPr></w:p>"));
            *next_break += 1;
        }
    };
    emit_breaks(&mut body, &mut next_break, 0);
    for (page_index, page) in document.pages.iter().enumerate() {
        let blocks = &page.blocks;
        let mut index = 0usize;
        while index < blocks.len() {
            let block = &blocks[index];
            if let Some(part) = aux_markers.get(&(page_index, index))
                && let BlockKind::Text(text) = &block.kind
            {
                aux_paragraphs
                    .entry(part.clone())
                    .or_default()
                    .push(AuxParagraph {
                        text: text.clone(),
                        info: aux_infos.get(&(page_index, index)).cloned(),
                    });
                index += 1;
                continue;
            }
            match &block.kind {
                BlockKind::Text(text) => {
                    if !text.is_empty() {
                        body.push_str(&body_paragraph(text));
                    }
                    emitted_blocks += 1;
                    index += 1;
                }
                BlockKind::Table {
                    rows,
                    columns,
                    row_spans,
                    column_widths,
                } => {
                    if *rows > 0 && *columns > 0 {
                        let mut limit = 0usize;
                        while index + 1 + limit < blocks.len() {
                            let key = (page_index, index + 1 + limit);
                            if aux_markers.contains_key(&key)
                                || !matches!(&blocks[index + 1 + limit].kind, BlockKind::Text(_))
                            {
                                break;
                            }
                            limit += 1;
                        }
                        let (cells, consumed) = table_cell_texts(
                            &blocks[index + 1..index + 1 + limit],
                            *rows,
                            *columns,
                            row_spans,
                        );
                        body.push_str(&table(*rows, *columns, row_spans, column_widths, &cells));
                        emitted_blocks += 1 + consumed;
                        index += 1 + consumed;
                    } else {
                        emitted_blocks += 1;
                        index += 1;
                    }
                }
                BlockKind::Formula(node) => {
                    body.push_str(&body_paragraph(&format!("${}$", node.text)));
                    emitted_blocks += 1;
                    index += 1;
                }
                BlockKind::Image { resource, alt } => {
                    if let Some(resource) = resource
                        && let Some(rid) = image_rids.get(&resource.name)
                    {
                        body.push_str(&image_drawing(rid, image_id, alt.as_deref(), &block.bbox));
                        image_id += 1;
                    }
                    emitted_blocks += 1;
                    index += 1;
                }
                BlockKind::Unknown => {
                    emitted_blocks += 1;
                    index += 1;
                }
            }
            emit_breaks(&mut body, &mut next_break, emitted_blocks);
        }
    }
    while next_break + 1 < sections.len() {
        let sect = section_xml(&sections[next_break]);
        body.push_str(&format!("<w:p><w:pPr>{sect}</w:pPr></w:p>"));
        next_break += 1;
    }
    if body.is_empty() {
        body.push_str(&body_paragraph(""));
    }
    let final_section = sections
        .last()
        .map(section_xml)
        .unwrap_or_else(|| "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>".to_owned());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{body}{final_section}</w:body></w:document>"
    )
}

fn run_text(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(
            "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
            escape_xml(text)
        )
    }
}

fn field_paragraph(text: &str) -> String {
    let mut out = String::from("<w:p>");
    let mut rest = text;
    loop {
        let mut next: Option<(usize, &str)> = None;
        for token in ["{{PAGE}}", "{{NUMPAGES}}"] {
            if let Some(pos) = rest.find(token)
                && next.is_none_or(|(best, _)| pos < best)
            {
                next = Some((pos, token));
            }
        }
        match next {
            Some((pos, token)) => {
                out.push_str(&run_text(&rest[..pos]));
                let instr = if token == "{{PAGE}}" {
                    "PAGE"
                } else {
                    "NUMPAGES"
                };
                out.push_str(&format!(
                    "<w:fldSimple w:instr=\"{instr}\"><w:r><w:t>1</w:t></w:r></w:fldSimple>"
                ));
                rest = &rest[pos + token.len()..];
            }
            None => {
                out.push_str(&run_text(rest));
                break;
            }
        }
    }
    out.push_str("</w:p>");
    out
}

fn aux_content_type(part: &str) -> &'static str {
    if part.starts_with("word/header") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"
    } else if part.starts_with("word/footer") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"
    } else if part.ends_with("footnotes.xml") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"
    } else if part.ends_with("endnotes.xml") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"
    } else if part.ends_with("comments.xml") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"
    } else {
        "application/xml"
    }
}

fn grouped_aux_paragraphs(paragraphs: &[AuxParagraph]) -> Vec<(String, Vec<&AuxParagraph>)> {
    let mut groups: Vec<(Option<String>, Vec<&AuxParagraph>)> = Vec::new();
    for paragraph in paragraphs {
        let id = paragraph
            .info
            .as_ref()
            .and_then(|info| info.id.clone())
            .filter(|id| !id.is_empty());
        if let Some(id) = id {
            if let Some(last) = groups.last_mut()
                && last.0.as_deref() == Some(id.as_str())
            {
                last.1.push(paragraph);
            } else {
                groups.push((Some(id), vec![paragraph]));
            }
        } else {
            groups.push((None, vec![paragraph]));
        }
    }
    groups
        .into_iter()
        .enumerate()
        .map(|(index, (id, items))| (id.unwrap_or_else(|| (index + 1).to_string()), items))
        .collect()
}

fn aux_part_xml(part: &str, paragraphs: &[AuxParagraph]) -> String {
    let header = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    if part.starts_with("word/header") || part.starts_with("word/footer") {
        let body: String = paragraphs
            .iter()
            .map(|paragraph| field_paragraph(&paragraph.text))
            .collect();
        if part.starts_with("word/header") {
            format!("{header}<w:hdr {ns}>{body}</w:hdr>")
        } else {
            format!("{header}<w:ftr {ns}>{body}</w:ftr>")
        }
    } else if part.ends_with("footnotes.xml") || part.ends_with("endnotes.xml") {
        let (wrapper, tag) = if part.ends_with("footnotes.xml") {
            ("footnotes", "footnote")
        } else {
            ("endnotes", "endnote")
        };
        let mut out = format!("{header}<w:{wrapper} {ns}>");
        for (id, items) in grouped_aux_paragraphs(paragraphs) {
            let body: String = items
                .iter()
                .map(|paragraph| field_paragraph(&paragraph.text))
                .collect();
            out.push_str(&format!(
                "<w:{tag} w:id=\"{}\">{body}</w:{tag}>",
                escape_xml(&id)
            ));
        }
        out.push_str(&format!("</w:{wrapper}>"));
        out
    } else if part.ends_with("comments.xml") {
        let mut out = format!("{header}<w:comments {ns}>");
        for (id, items) in grouped_aux_paragraphs(paragraphs) {
            let info = items.first().and_then(|paragraph| paragraph.info.as_ref());
            let author = info
                .and_then(|info| info.author.clone())
                .unwrap_or_else(|| "pagella".to_owned());
            let mut attrs = format!(
                " w:id=\"{}\" w:author=\"{}\"",
                escape_xml(&id),
                escape_xml(&author)
            );
            if let Some(date) = info.and_then(|info| info.date.clone()) {
                attrs.push_str(&format!(" w:date=\"{}\"", escape_xml(&date)));
            }
            if let Some(initials) = info.and_then(|info| info.initials.clone()) {
                attrs.push_str(&format!(" w:initials=\"{}\"", escape_xml(&initials)));
            }
            let body: String = items
                .iter()
                .map(|paragraph| field_paragraph(&paragraph.text))
                .collect();
            out.push_str(&format!("<w:comment{attrs}>{body}</w:comment>"));
        }
        out.push_str("</w:comments>");
        out
    } else {
        let body: String = paragraphs
            .iter()
            .map(|paragraph| field_paragraph(&paragraph.text))
            .collect();
        format!("{header}<w:body {ns}>{body}</w:body>")
    }
}

struct AuxPlan {
    rid: String,
    rel_type: &'static str,
}

const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";

fn image_kind(name: &str, data: &[u8]) -> (&'static str, &'static str) {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        ("jpeg", "image/jpeg")
    } else if data.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if data.starts_with(b"BM") {
        ("bmp", "image/bmp")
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
            "bmp" => "bmp",
            _ => "bin",
        };
        (extension, "application/octet-stream")
    }
}

/// Writes an IR document as a DOCX package and embeds supplied image
/// resources; missing resources are reported as conversion losses.
pub fn ir_to_docx_with_images(
    document: &IrDocument,
    images: &HashMap<String, Vec<u8>>,
) -> Result<(Vec<u8>, Vec<LossRecord>), DocxError> {
    let mut losses = Vec::new();
    let mut image_rids: HashMap<String, String> = HashMap::new();
    let mut media: Vec<(String, String, Vec<u8>, &'static str)> = Vec::new();
    let mut image_rels: Vec<(String, String)> = Vec::new();
    let mut extensions: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
    let mut next_image = 1usize;
    for page in &document.pages {
        for block in &page.blocks {
            if let BlockKind::Image { resource, .. } = &block.kind {
                let Some(resource) = resource else {
                    losses.push(LossRecord {
                        kind: "image_missing".to_owned(),
                        path: None,
                        message: "image block has no resource reference".to_owned(),
                    });
                    continue;
                };
                if image_rids.contains_key(&resource.name) {
                    continue;
                }
                let Some(data) = images.get(&resource.name) else {
                    losses.push(LossRecord {
                        kind: "image_missing".to_owned(),
                        path: Some(format!("image:{}", resource.name)),
                        message: format!(
                            "image resource `{}` not provided; image omitted",
                            resource.name
                        ),
                    });
                    continue;
                };
                let (extension, content_type) = image_kind(&resource.name, data);
                let rid = format!("rIdImg{next_image}");
                let part = format!("word/media/image{next_image}.{extension}");
                let relative = format!("media/image{next_image}.{extension}");
                image_rids.insert(resource.name.clone(), rid.clone());
                image_rels.push((rid, relative));
                extensions.insert((extension, content_type));
                media.push((
                    part,
                    format!("image{next_image}"),
                    data.clone(),
                    content_type,
                ));
                next_image += 1;
            }
        }
    }
    let mut aux_markers: HashMap<(usize, usize), String> = HashMap::new();
    let mut aux_infos: HashMap<(usize, usize), DocxAuxInfo> = HashMap::new();
    let mut aux_parts: BTreeSet<String> = BTreeSet::new();
    let mut sections: Option<Vec<DocxSection>> = None;
    for annotation in &document.annotations {
        if annotation.alt.as_deref() == Some("docx-sections")
            && sections.is_none()
            && let Some(parsed) = parse_sections_json(&annotation.contents)
        {
            sections = Some(parsed);
        }
        if let Some(part) = annotation
            .alt
            .as_deref()
            .and_then(|alt| alt.strip_prefix("docx-aux:"))
            && let Some(block) = annotation.block
        {
            aux_markers.insert((annotation.page, block as usize), part.to_owned());
            aux_parts.insert(part.to_owned());
        }
        if let Some(part) = annotation
            .alt
            .as_deref()
            .and_then(|alt| alt.strip_prefix("docx-aux-info:"))
            && let Some(block) = annotation.block
            && let Some(info) = DocxAuxInfo::from_json(&annotation.contents)
        {
            aux_infos.insert((annotation.page, block as usize), info);
            aux_parts.insert(part.to_owned());
        }
    }
    if let Some(sections) = &sections {
        for section in sections {
            for (_, part) in section.headers.iter().chain(section.footers.iter()) {
                aux_parts.insert(part.clone());
            }
        }
    }
    let mut aux_plan: BTreeMap<String, AuxPlan> = BTreeMap::new();
    let (mut header_count, mut footer_count) = (0usize, 0usize);
    for part in aux_parts {
        let plan = if part.starts_with("word/header") {
            header_count += 1;
            AuxPlan {
                rid: format!("rIdHdr{header_count}"),
                rel_type: "header",
            }
        } else if part.starts_with("word/footer") {
            footer_count += 1;
            AuxPlan {
                rid: format!("rIdFtr{footer_count}"),
                rel_type: "footer",
            }
        } else if part.ends_with("footnotes.xml") {
            AuxPlan {
                rid: "rIdFn".to_owned(),
                rel_type: "footnotes",
            }
        } else if part.ends_with("endnotes.xml") {
            AuxPlan {
                rid: "rIdEn".to_owned(),
                rel_type: "endnotes",
            }
        } else if part.ends_with("comments.xml") {
            AuxPlan {
                rid: "rIdCm".to_owned(),
                rel_type: "comments",
            }
        } else {
            continue;
        };
        aux_plan.insert(part, plan);
    }
    let aux_rids: HashMap<String, String> = aux_plan
        .iter()
        .map(|(part, plan)| (part.clone(), plan.rid.clone()))
        .collect();
    let effective_sections: Vec<DocxSection> = match sections {
        Some(sections) if !sections.is_empty() => sections,
        _ => {
            let types = ["default", "first", "even"];
            let mut headers = Vec::new();
            let mut footers = Vec::new();
            for part in aux_plan.keys() {
                if part.starts_with("word/header") {
                    headers.push((types[headers.len() % types.len()].to_owned(), part.clone()));
                } else if part.starts_with("word/footer") {
                    footers.push((types[footers.len() % types.len()].to_owned(), part.clone()));
                }
            }
            vec![DocxSection {
                break_after_block: None,
                section_type: None,
                title_pg: false,
                even_and_odd_headers: false,
                col_items: Vec::new(),
                headers,
                footers,
                pg_sz: Vec::new(),
                pg_mar: Vec::new(),
                cols: Vec::new(),
            }]
        }
    };
    let mut aux_paragraphs: BTreeMap<String, Vec<AuxParagraph>> = BTreeMap::new();
    let doc_xml = document_xml(
        document,
        &image_rids,
        &aux_markers,
        &aux_infos,
        &mut aux_paragraphs,
        &effective_sections,
        &aux_rids,
    );
    let even_and_odd_headers = effective_sections
        .iter()
        .any(|section| section.even_and_odd_headers);
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut defaults = String::new();
        for (extension, content_type) in &extensions {
            defaults.push_str(&format!(
                "<Default Extension=\"{extension}\" ContentType=\"{content_type}\"/>"
            ));
        }
        let mut overrides = String::new();
        for part in aux_plan.keys() {
            overrides.push_str(&format!(
                "<Override PartName=\"/{part}\" ContentType=\"{}\"/>",
                aux_content_type(part)
            ));
        }
        if even_and_odd_headers {
            overrides.push_str(
                "<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>",
            );
        }
        let content_types =
            CONTENT_TYPES.replace("</Types>", &format!("{defaults}{overrides}</Types>"));
        let mut document_rels = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        );
        for (rid, target) in &image_rels {
            document_rels.push_str(&format!(
                "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{target}\"/>"
            ));
        }
        for (part, plan) in &aux_plan {
            let target = part.strip_prefix("word/").unwrap_or(part);
            document_rels.push_str(&format!(
                "<Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{}\" Target=\"{target}\"/>",
                plan.rid, plan.rel_type
            ));
        }
        if even_and_odd_headers {
            document_rels.push_str(
                "<Relationship Id=\"rIdSettings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>",
            );
        }
        document_rels.push_str("</Relationships>");
        for (name, content) in [
            ("[Content_Types].xml", content_types.as_str()),
            ("_rels/.rels", ROOT_RELS),
            ("word/_rels/document.xml.rels", document_rels.as_str()),
            ("word/document.xml", doc_xml.as_str()),
        ] {
            zip.start_file(name, options)
                .map_err(|error| DocxError::Write(error.to_string()))?;
            zip.write_all(content.as_bytes())
                .map_err(|error| DocxError::Write(error.to_string()))?;
        }
        if even_and_odd_headers {
            let settings = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:evenAndOddHeaders/></w:settings>";
            zip.start_file("word/settings.xml", options)
                .map_err(|error| DocxError::Write(error.to_string()))?;
            zip.write_all(settings.as_bytes())
                .map_err(|error| DocxError::Write(error.to_string()))?;
        }
        for (part, _, data, _) in &media {
            zip.start_file(part.as_str(), options)
                .map_err(|error| DocxError::Write(error.to_string()))?;
            zip.write_all(data)
                .map_err(|error| DocxError::Write(error.to_string()))?;
        }
        for part in aux_plan.keys() {
            let paragraphs = aux_paragraphs.get(part).map(Vec::as_slice).unwrap_or(&[]);
            zip.start_file(part.as_str(), options)
                .map_err(|error| DocxError::Write(error.to_string()))?;
            zip.write_all(aux_part_xml(part, paragraphs).as_bytes())
                .map_err(|error| DocxError::Write(error.to_string()))?;
        }
        zip.finish()
            .map_err(|error| DocxError::Write(error.to_string()))?;
    }
    Ok((cursor.into_inner(), losses))
}

/// Writes an IR document as a minimal DOCX package with paragraph, table,
/// formula, image and auxiliary-part content.
pub fn ir_to_docx(document: &IrDocument) -> Result<Vec<u8>, DocxError> {
    ir_to_docx_with_images(document, &HashMap::new()).map(|(bytes, _losses)| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_ir::{Block, Document as IrDocument, FormulaNode, Page, Rect};
    use std::io::Read;

    fn docx_document() -> IrDocument {
        IrDocument {
            annotations: Vec::new(),
            resources: Vec::new(),
            pages: vec![Page {
                reading_order: Vec::new(),
                width: 595.0,
                height: 842.0,
                blocks: vec![
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Text("中文 <test> & 正文".to_owned()),
                        lines: Vec::new(),
                        reading_order: 0,
                    },
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Table {
                            rows: 2,
                            columns: 2,
                            row_spans: vec![2, 1, 0, 1],
                            column_widths: vec![2160.0, 4320.0],
                        },
                        lines: Vec::new(),
                        reading_order: 1,
                    },
                    Block {
                        bbox: Rect::default(),
                        kind: BlockKind::Formula(FormulaNode {
                            text: "x+1".to_owned(),
                            ..Default::default()
                        }),
                        lines: Vec::new(),
                        reading_order: 2,
                    },
                ],
            }],
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn writes_document_xml_with_escaped_text_table_and_formula() {
        let xml = ir_to_document_xml(&docx_document());
        assert!(xml.contains("中文 &lt;test&gt; &amp; 正文"));
        assert!(xml.contains("<w:tblBorders>"));
        assert!(xml.contains("<w:gridCol w:w=\"2160\"/>"));
        assert!(xml.contains("<w:vMerge w:val=\"restart\"/>"));
        assert!(xml.contains("<w:vMerge/>"));
        assert!(xml.contains("$x+1$"));
    }

    #[test]
    fn written_docx_round_trips_through_reader() {
        let bytes = ir_to_docx(&docx_document()).expect("write docx");
        let (round_trip, warnings) =
            crate::docx_to_ir_with_warnings(&bytes).expect("read written docx");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let texts: Vec<&str> = round_trip
            .pages
            .iter()
            .flat_map(|page| page.blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"中文 <test> & 正文"));
        assert!(round_trip.pages[0].blocks.iter().any(|block| matches!(
            block.kind,
            BlockKind::Table {
                rows: 2,
                columns: 2,
                ..
            }
        )));
    }

    #[test]
    fn writes_readable_docx_package() {
        let bytes = ir_to_docx(&docx_document()).expect("write docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open docx");
        let mut xml = String::new();
        archive
            .by_name("word/document.xml")
            .expect("document part")
            .read_to_string(&mut xml)
            .expect("read document part");
        assert!(xml.contains("<w:tbl>"));
        assert!(archive.by_name("[Content_Types].xml").is_ok());
        assert!(archive.by_name("_rels/.rels").is_ok());
    }

    fn text_block_for_table(text: &str, order: u32) -> Block {
        Block {
            bbox: Rect::default(),
            kind: BlockKind::Text(text.to_owned()),
            lines: Vec::new(),
            reading_order: order,
        }
    }

    fn table_document(
        rows: usize,
        columns: usize,
        row_spans: Vec<usize>,
        following: Vec<&str>,
    ) -> IrDocument {
        let mut blocks = vec![Block {
            bbox: Rect::default(),
            kind: BlockKind::Table {
                rows,
                columns,
                row_spans,
                column_widths: vec![1440.0; columns],
            },
            lines: Vec::new(),
            reading_order: 0,
        }];
        for (index, text) in following.into_iter().enumerate() {
            blocks.push(text_block_for_table(text, index as u32 + 1));
        }
        IrDocument {
            annotations: Vec::new(),
            resources: Vec::new(),
            pages: vec![Page {
                reading_order: (0..blocks.len() as u32).collect(),
                width: 595.0,
                height: 842.0,
                blocks,
            }],
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    #[test]
    fn table_cells_come_from_following_text_blocks_without_placeholders() {
        // 2x2 table with a vertical merge in the first column: the reader
        // emits one text block per non-empty cell in row-major order.
        let doc = table_document(
            2,
            2,
            vec![2, 1, 0, 1],
            vec!["\u{7532}", "\u{4E59}", "\u{4E19}"],
        );
        let xml = ir_to_document_xml(&doc);
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(!xml.contains("R0C1"), "placeholder leaked: {xml}");
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{7532}</w:t>"));
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{4E59}</w:t>"));
        assert!(xml.contains("<w:t xml:space=\"preserve\">\u{4E19}</w:t>"));
        for token in ["\u{7532}", "\u{4E59}", "\u{4E19}"] {
            assert_eq!(
                xml.matches(token).count(),
                1,
                "cell text {token} must not be duplicated outside the table: {xml}"
            );
        }
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in ["\u{7532}", "\u{4E59}", "\u{4E19}"] {
            assert!(table_xml.contains(token), "{token} must sit inside <w:tbl>");
        }
        // The vertical merge continuation cell stays empty and marked.
        assert!(table_xml.contains("<w:vMerge/>"));
        let (round_trip, warnings) =
            crate::docx_to_ir_with_warnings(&ir_to_docx(&doc).expect("write docx"))
                .expect("read written docx");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let texts: Vec<String> = round_trip.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                "\u{7532}".to_owned(),
                "\u{4E59}".to_owned(),
                "\u{4E19}".to_owned()
            ]
        );
    }

    #[test]
    fn table_cells_support_tab_separated_row_texts() {
        let doc = table_document(2, 2, vec![1, 1, 1, 1], vec!["A1\tB1", "A2\tB2"]);
        let xml = ir_to_document_xml(&doc);
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(
            !xml.contains("\t"),
            "tab row text must be split into cells: {xml}"
        );
        for token in ["A1", "B1", "A2", "B2"] {
            assert_eq!(
                xml.matches(token).count(),
                1,
                "cell text {token} must appear exactly once: {xml}"
            );
        }
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in ["A1", "B1", "A2", "B2"] {
            assert!(table_xml.contains(token), "{token} must sit inside <w:tbl>");
        }
    }

    #[test]
    fn table_writer_preserves_realistic_docx_cells() {
        let source = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/realistic/docx/real-01.docx"
        ))
        .expect("read realistic docx");
        let ir = crate::docx_to_ir(&source).expect("parse realistic docx");
        let written = ir_to_docx(&ir).expect("write realistic docx");
        let (xml, _) = {
            let mut archive = zip::ZipArchive::new(Cursor::new(written.clone())).expect("zip");
            let mut xml = String::new();
            use std::io::Read;
            archive
                .by_name("word/document.xml")
                .expect("document.xml")
                .read_to_string(&mut xml)
                .expect("read document.xml");
            (xml, ())
        };
        assert!(!xml.contains("R0C0"), "placeholder leaked: {xml}");
        assert!(!xml.contains("R3C3"), "placeholder leaked: {xml}");
        let table_xml = xml
            .split_once("<w:tbl>")
            .and_then(|(_, rest)| rest.split_once("</w:tbl>"))
            .map(|(table, _)| table)
            .expect("table element");
        for token in [
            "\u{5E8F}\u{53F7}",
            "\u{4E8B}\u{9879}",
            "\u{5B8C}\u{6210}\u{65F6}\u{95F4}",
            "\u{4E8B}\u{9879} 1",
        ] {
            assert!(
                table_xml.contains(token),
                "realistic cell {token} missing from table: {table_xml}"
            );
        }
        assert_eq!(
            xml.matches("\u{5E8F}\u{53F7}").count(),
            1,
            "cell text duplicated: {xml}"
        );
        let (round_trip, _) = crate::docx_to_ir_with_warnings(&written).expect("read back");
        let texts: Vec<&str> = round_trip.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"\u{5E8F}\u{53F7}"), "texts: {texts:?}");
        assert!(texts.contains(&"\u{4E8B}\u{9879} 1"), "texts: {texts:?}");
    }

    #[test]
    fn embeds_image_and_reports_missing_resource_losses() {
        const TINY_PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 0, 3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let mut doc = docx_document();
        doc.pages[0].blocks.push(Block {
            bbox: Rect::new(72.0, 72.0, 144.0, 72.0),
            kind: BlockKind::Image {
                resource: Some(pagella_ir::ResourceRef {
                    kind: pagella_ir::ResourceKind::Image,
                    name: "word/media/pic.png".to_owned(),
                    bytes: TINY_PNG.to_vec(),
                }),
                alt: Some("Tiny".to_owned()),
            },
            lines: Vec::new(),
            reading_order: 3,
        });
        let mut images = HashMap::new();
        images.insert("word/media/pic.png".to_owned(), TINY_PNG.to_vec());
        let (bytes, losses) = ir_to_docx_with_images(&doc, &images).expect("write docx");
        assert!(losses.is_empty(), "unexpected losses: {losses:?}");
        let (round_trip, warnings) =
            crate::docx_to_ir_with_warnings(&bytes).expect("read written docx");
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let image = round_trip.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Image { .. }))
            .expect("image block survives round trip");
        match &image.kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource.as_ref().map(|resource| resource.name.as_str()),
                    Some("word/media/image1.png")
                );
                assert_eq!(alt.as_deref(), Some("Tiny"));
            }
            _ => unreachable!(),
        }
        assert!((image.bbox.width - 144.0).abs() <= 1.0, "{:?}", image.bbox);
        let (_, losses) = ir_to_docx_with_images(&doc, &HashMap::new()).expect("write missing");
        assert!(
            losses
                .iter()
                .any(|loss| loss.kind == "image_missing" && loss.path.is_some()),
            "missing image should record a loss: {losses:?}"
        );
    }

    #[test]
    fn writes_auxiliary_parts_and_keeps_body_clean() {
        let source = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../corpus/realistic/docx/real-01.docx"
        ))
        .expect("read realistic docx");
        let ir = crate::docx_to_ir(&source).expect("convert realistic docx");
        let bytes = ir_to_docx(&ir).expect("write docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("open docx");
        let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        assert!(
            names.iter().any(|name| name == "word/header1.xml"),
            "{names:?}"
        );
        assert!(
            names.iter().any(|name| name == "word/footer1.xml"),
            "{names:?}"
        );
        let mut header = String::new();
        let mut footer = String::new();
        let mut document = String::new();
        {
            use std::io::Read;
            archive
                .by_name("word/header1.xml")
                .expect("header1")
                .read_to_string(&mut header)
                .expect("read header");
            archive
                .by_name("word/footer1.xml")
                .expect("footer1")
                .read_to_string(&mut footer)
                .expect("read footer");
            archive
                .by_name("word/document.xml")
                .expect("document")
                .read_to_string(&mut document)
                .expect("read document");
        }
        assert!(header.contains("页眉 01"), "{header}");
        assert!(footer.contains("页脚 01"), "{footer}");
        assert!(
            !document.contains("页眉 01"),
            "header duplicate in body: {document}"
        );
        assert!(
            !document.contains("页脚 01"),
            "footer duplicate in body: {document}"
        );
        assert!(document.contains("w:headerReference"), "{document}");
        assert!(document.contains("w:footerReference"), "{document}");
    }

    #[test]
    fn page_fields_round_trip_through_auxiliary_marker() {
        const HEADER: &str = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>第 </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> 页 / </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>3</w:t></w:r></w:fldSimple></w:p></w:hdr>"#;
        const DOC: &str = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="rIdH"/></w:sectPr></w:body></w:document>"#;
        let mut wrapped = Vec::new();
        {
            use std::io::Write as _;
            let mut zip = zip::ZipWriter::new(Cursor::new(&mut wrapped));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "[Content_Types].xml",
                    r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
                ),
                (
                    "_rels/.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
                ),
                ("word/document.xml", DOC),
                ("word/header1.xml", HEADER),
            ] {
                zip.start_file(name, options).expect("part");
                zip.write_all(data.as_bytes()).expect("write part");
            }
            zip.finish().expect("finish");
        }
        let ir = crate::docx_to_ir(&wrapped).expect("convert docx with field");
        let header_text = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) if text.contains("{{PAGE}}") => Some(text.clone()),
                _ => None,
            })
            .next()
            .expect("page field marker in IR");
        assert!(header_text.contains("{{NUMPAGES}}"), "{header_text}");
        let written = ir_to_docx(&ir).expect("write docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(written)).expect("open docx");
        use std::io::Read;
        let mut header = String::new();
        archive
            .by_name("word/header1.xml")
            .expect("header1")
            .read_to_string(&mut header)
            .expect("read header");
        assert!(
            header.contains("<w:fldSimple w:instr=\"PAGE\">"),
            "{header}"
        );
        assert!(
            header.contains("<w:fldSimple w:instr=\"NUMPAGES\">"),
            "{header}"
        );
        let back = crate::docx_to_ir(&archive.into_inner().into_inner()).expect("read back");
        let back_header = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) if text.contains("{{PAGE}}") => Some(text.clone()),
                _ => None,
            })
            .next()
            .expect("field marker survives round trip");
        assert!(back_header.contains("{{NUMPAGES}}"), "{back_header}");
    }

    #[test]
    fn round_trips_all_auxiliary_part_kinds() {
        use std::io::Write as _;
        const DOC: &str = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Body</w:t></w:r></w:p></w:body></w:document>"#;
        let mut wrapped = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(Cursor::new(&mut wrapped));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let parts = [
                (
                    "[Content_Types].xml",
                    r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
                ),
                (
                    "_rels/.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
                ),
                ("word/document.xml", DOC),
                (
                    "word/header1.xml",
                    r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>H</w:t></w:r></w:p></w:hdr>"#,
                ),
                (
                    "word/footer1.xml",
                    r#"<?xml version="1.0"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>F</w:t></w:r></w:p></w:ftr>"#,
                ),
                (
                    "word/footnotes.xml",
                    r#"<?xml version="1.0"?><w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="1"><w:p><w:r><w:t>FN</w:t></w:r></w:p></w:footnote></w:footnotes>"#,
                ),
                (
                    "word/endnotes.xml",
                    r#"<?xml version="1.0"?><w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:endnote w:id="1"><w:p><w:r><w:t>EN</w:t></w:r></w:p></w:endnote></w:endnotes>"#,
                ),
                (
                    "word/comments.xml",
                    r#"<?xml version="1.0"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="1"><w:p><w:r><w:t>CM</w:t></w:r></w:p></w:comment></w:comments>"#,
                ),
            ];
            for (name, data) in parts {
                zip.start_file(name, options).expect("part");
                zip.write_all(data.as_bytes()).expect("write part");
            }
            zip.finish().expect("finish");
        }
        let ir = crate::docx_to_ir(&wrapped).expect("read aux docx");
        assert_eq!(
            ir.annotations
                .iter()
                .filter(|annotation| {
                    annotation
                        .alt
                        .as_deref()
                        .is_some_and(|alt| alt.starts_with("docx-aux:"))
                })
                .count(),
            5,
            "{:?}",
            ir.annotations
        );
        assert_eq!(
            ir.annotations
                .iter()
                .filter(|annotation| {
                    annotation
                        .alt
                        .as_deref()
                        .is_some_and(|alt| alt.starts_with("docx-aux-info:"))
                })
                .count(),
            3,
            "{:?}",
            ir.annotations
        );
        let written = ir_to_docx(&ir).expect("write aux docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(written)).expect("open docx");
        use std::io::Read;
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .expect("document")
            .read_to_string(&mut document)
            .expect("read document");
        assert!(!document.contains(">H<") && !document.contains(">FN<"));
        for (part, needle) in [
            ("word/header1.xml", ">H<"),
            ("word/footer1.xml", ">F<"),
            ("word/footnotes.xml", ">FN<"),
            ("word/endnotes.xml", ">EN<"),
            ("word/comments.xml", ">CM<"),
        ] {
            let mut xml = String::new();
            archive
                .by_name(part)
                .unwrap_or_else(|_| panic!("missing {part}"))
                .read_to_string(&mut xml)
                .expect("read part");
            assert!(xml.contains(needle), "{part}: {xml}");
        }
    }

    #[test]
    fn round_trips_footnote_comment_references_sections_and_types() {
        use std::io::Read;
        let source = crate::crafted_aux_docx();
        let ir = crate::docx_to_ir(&source).expect("read crafted docx");
        let written = ir_to_docx(&ir).expect("write docx");
        let written_clone = written.clone();
        let mut archive = zip::ZipArchive::new(Cursor::new(written)).expect("open docx");
        let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        for part in [
            "word/header1.xml",
            "word/header2.xml",
            "word/footer1.xml",
            "word/footer2.xml",
            "word/footnotes.xml",
            "word/comments.xml",
        ] {
            assert!(
                names.iter().any(|name| name == part),
                "missing {part}: {names:?}"
            );
        }
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .expect("document")
            .read_to_string(&mut document)
            .expect("read document");
        assert!(
            document.contains("<w:footnoteReference w:id=\"1\"/>"),
            "{document}"
        );
        assert!(
            document.contains("<w:commentReference w:id=\"2\"/>"),
            "{document}"
        );
        assert!(
            document.contains("<w:headerReference w:type=\"default\""),
            "{document}"
        );
        assert!(
            document.contains("<w:headerReference w:type=\"first\""),
            "{document}"
        );
        assert!(
            document.contains("<w:footerReference w:type=\"default\""),
            "{document}"
        );
        assert!(
            document.contains("<w:footerReference w:type=\"first\""),
            "{document}"
        );
        assert_eq!(document.matches("<w:sectPr>").count(), 2, "{document}");
        assert!(
            document.contains(r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#),
            "{document}"
        );
        assert!(
            document.contains(
                r#"<w:pgMar w:top="1000" w:right="1200" w:bottom="1000" w:left="1200" w:header="600" w:footer="600" w:gutter="0"/>"#
            ),
            "{document}"
        );
        assert!(
            document.contains(
                r#"<w:fldSimple w:instr="TOC \o &quot;1-3&quot;"><w:r><w:t xml:space="preserve">Table of Contents</w:t></w:r></w:fldSimple>"#
            ),
            "{document}"
        );
        assert!(
            document.contains(
                r#"<w:fldSimple w:instr="REF _Ref123 \h"><w:r><w:t xml:space="preserve">Figure 1</w:t></w:r></w:fldSimple>"#
            ),
            "{document}"
        );
        assert!(
            document.contains(
                r#"<w:fldSimple w:instr="HYPERLINK &quot;https://example.com/doc&quot;"><w:r><w:t xml:space="preserve">Example</w:t></w:r></w:fldSimple>"#
            ),
            "{document}"
        );
        assert!(
            document.contains(
                r#"<w:fldSimple w:instr="REF _Ref456 \h"><w:r><w:t xml:space="preserve">Section 1</w:t></w:r></w:fldSimple>"#
            ),
            "{document}"
        );
        let mut footnotes = String::new();
        archive
            .by_name("word/footnotes.xml")
            .expect("footnotes")
            .read_to_string(&mut footnotes)
            .expect("read footnotes");
        assert!(footnotes.contains("<w:footnote w:id=\"1\">"), "{footnotes}");
        assert!(footnotes.contains("Footnote body"), "{footnotes}");
        let mut comments = String::new();
        archive
            .by_name("word/comments.xml")
            .expect("comments")
            .read_to_string(&mut comments)
            .expect("read comments");
        assert!(comments.contains("<w:comment w:id=\"2\" w:author=\"Alice\" w:date=\"2026-01-02T03:04:05Z\" w:initials=\"A\">"), "{comments}");
        assert!(comments.contains("Comment body"), "{comments}");
        let back_bytes = {
            let mut bytes = Vec::new();
            archive
                .by_name("word/header2.xml")
                .expect("header2")
                .read_to_end(&mut bytes)
                .expect("read header2");
            bytes
        };
        assert!(String::from_utf8_lossy(&back_bytes).contains("First Header"));
        let mut header1 = String::new();
        archive
            .by_name("word/header1.xml")
            .expect("header1")
            .read_to_string(&mut header1)
            .expect("read header1");
        assert!(
            header1.contains(r#"<w:fldSimple w:instr="PAGE">"#),
            "{header1}"
        );
        assert!(
            header1.contains(r#"<w:fldSimple w:instr="NUMPAGES">"#),
            "{header1}"
        );
        let back = crate::docx_to_ir(&written_clone).expect("read written docx");
        assert_eq!(ir.pages, back.pages);
        assert_eq!(
            ir.annotations
                .iter()
                .map(|annotation| (annotation.alt.clone(), annotation.contents.clone()))
                .collect::<Vec<_>>(),
            back.annotations
                .iter()
                .map(|annotation| (annotation.alt.clone(), annotation.contents.clone()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn preserves_section_type_title_pg_columns_and_even_odd_settings() {
        let mut doc = docx_document();
        doc.annotations.push(pagella_ir::Annotation {
            page: 0,
            kind: pagella_ir::AnnotationKind::Other,
            rect: Rect::default(),
            contents: serde_json::json!([{
                "type": "continuous",
                "title_pg": true,
                "even_and_odd_headers": true,
                "cols": [["w:num", "2"], ["w:space", "720"]],
                "col_items": [
                    [["w:w", "2880"], ["w:space", "720"]],
                    [["w:w", "5760"], ["w:space", "0"]]
                ]
            }])
            .to_string(),
            alt: Some("docx-sections".to_owned()),
            block: None,
            resource: None,
        });
        let bytes = ir_to_docx(&doc).expect("write section docx");
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("open zip");
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .expect("document")
            .read_to_string(&mut document)
            .expect("read document");
        assert!(
            document.contains("<w:type w:val=\"continuous\"/>"),
            "section type lost: {document}"
        );
        assert!(
            document.contains("<w:titlePg/>"),
            "titlePg lost: {document}"
        );
        assert!(
            document.contains("<w:col w:w=\"2880\" w:space=\"720\"/>")
                && document.contains("<w:col w:w=\"5760\" w:space=\"0\"/>"),
            "column items lost: {document}"
        );
        let mut settings = String::new();
        archive
            .by_name("word/settings.xml")
            .expect("settings part")
            .read_to_string(&mut settings)
            .expect("read settings");
        assert!(settings.contains("evenAndOddHeaders"), "{settings}");
        let (round_trip, _) = crate::docx_to_ir_with_warnings(&bytes).expect("re-read docx");
        let sections = round_trip
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("docx-sections"))
            .expect("sections annotation");
        for needle in [
            r#""type":"continuous""#,
            r#""title_pg":true"#,
            r#""even_and_odd_headers":true"#,
            r#""col_items""#,
        ] {
            assert!(
                sections.contents.contains(needle),
                "round trip lost {needle}: {}",
                sections.contents
            );
        }
    }
}
