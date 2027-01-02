//! XLSX (SpreadsheetML) reader for Pagella document IR.
//!
//! Reads a `.xlsx` ZIP package (`xl/workbook.xml`, `xl/worksheets/sheetN.xml`,
//! `[Content_Types].xml`, `_rels/.rels`) and converts each worksheet into an
//! IR `Table` block plus text blocks, preserving cell text/numeric values,
//! merged cells (row/col spans), and column widths.

#![forbid(unsafe_code)]

use pagella_ir::{
    Annotation, AnnotationKind, Block, BlockKind, Document as IrDocument, Line, Page, Rect,
    ResourceKind, ResourceRef, Style,
    source::{ConversionLoss, SourceFormat},
};
use roxmltree::Document;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// Errors returned while reading an XLSX package or converting it to IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XlsxError {
    /// The ZIP container could not be opened or an entry failed to read.
    Zip(String),
    /// A required package part was missing.
    MissingPart(String),
    /// A text part was not valid UTF-8.
    Encoding(String),
    /// An XML part could not be parsed.
    Xml(String),
    /// The workbook has no sheets.
    NoSheets,
    /// A package part could not be written.
    Write(String),
}

impl core::fmt::Display for XlsxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zip(error) => write!(f, "XLSX zip error: {error}"),
            Self::MissingPart(part) => write!(f, "XLSX package is missing required part: {part}"),
            Self::Encoding(error) => write!(f, "XLSX text part is not UTF-8: {error}"),
            Self::Xml(error) => write!(f, "XLSX XML error: {error}"),
            Self::NoSheets => f.write_str("XLSX workbook has no sheets"),
            Self::Write(error) => write!(f, "XLSX write error: {error}"),
        }
    }
}

impl std::error::Error for XlsxError {}

/// Resolve a package-relative path against a base directory.
#[expect(dead_code)]
fn resolve_path(base_dir: &str, path: &str) -> String {
    if base_dir.is_empty() {
        path.to_owned()
    } else {
        format!("{base_dir}/{path}")
    }
}

/// Read a part from the ZIP archive as a string.
fn read_part(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, XlsxError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|error| XlsxError::Zip(error.to_string()))?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|error| XlsxError::Zip(error.to_string()))?;
    String::from_utf8(bytes).map_err(|error| XlsxError::Encoding(error.to_string()))
}

/// Convert a zero-based column index into spreadsheet letters.
pub(crate) fn column_letters(mut col: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, (b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out
}

/// Format a zero-based cell position as `A1`-style reference.
pub(crate) fn cell_reference(row: usize, col: usize) -> String {
    format!("{}{}", column_letters(col), row + 1)
}

/// Parse cell reference (e.g. "A1", "BC23") into (column_index, row_index).
pub(crate) fn parse_cell_ref(ref_text: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut row_start = 0usize;
    for (i, ch) in ref_text.chars().enumerate() {
        if ch.is_ascii_digit() {
            row_start = i;
            break;
        }
        col = col * 26 + (ch as u32 - b'A' as u32 + 1) as usize;
    }
    let row = ref_text[row_start..].parse::<usize>().ok()?;
    Some((col - 1, row - 1))
}

/// Convert column letter sequence to a zero-based index.
#[expect(dead_code)]
fn column_letters_to_index(letters: &str) -> usize {
    letters.chars().fold(0usize, |acc, ch| {
        acc * 26 + (ch as u32 - b'A' as u32 + 1) as usize
    }) - 1
}

/// Shifts relative cell references in a shared formula by an offset while
/// preserving `$` absolute markers and string literals.
fn shift_formula(formula: &str, row_delta: isize, col_delta: isize) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut index = 0usize;
    let mut in_string = false;
    while index < chars.len() {
        let ch = chars[index];
        if in_string {
            out.push(ch);
            if ch == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    out.push('"');
                    index += 2;
                    continue;
                }
                in_string = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            index += 1;
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '$' {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric()
                    || chars[index] == '_'
                    || chars[index] == '$')
            {
                index += 1;
            }
            let chunk: String = chars[start..index].iter().collect();
            let next = chars.get(index).copied();
            if next == Some('(') || next == Some('!') {
                out.push_str(&chunk);
                continue;
            }
            match shift_cell_ref(&chunk, row_delta, col_delta) {
                Some(shifted) => out.push_str(&shifted),
                None => out.push_str(&chunk),
            }
            continue;
        }
        out.push(ch);
        index += 1;
    }
    out
}

fn shift_cell_ref(chunk: &str, row_delta: isize, col_delta: isize) -> Option<String> {
    let absolute_col = chunk.starts_with('$');
    let rest = chunk.strip_prefix('$').unwrap_or(chunk);
    let letters_end = rest
        .find(|ch: char| !ch.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let letters = &rest[..letters_end];
    if letters.is_empty() {
        return None;
    }
    let tail = &rest[letters_end..];
    let absolute_row = tail.starts_with('$');
    let digits = tail.strip_prefix('$').unwrap_or(tail);
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let mut col = 0isize;
    for ch in letters.chars() {
        col = col * 26 + (ch.to_ascii_uppercase() as isize - 'A' as isize + 1);
    }
    let row: isize = digits.parse().ok()?;
    let new_col = if absolute_col {
        col
    } else {
        (col + col_delta).max(1)
    };
    let new_row = if absolute_row {
        row
    } else {
        (row + row_delta).max(1)
    };
    let mut letters_out = String::new();
    let mut value = new_col as usize;
    while value > 0 {
        let rem = (value - 1) % 26;
        letters_out.insert(0, (b'A' + rem as u8) as char);
        value = (value - 1) / 26;
    }
    let mut out = String::new();
    if absolute_col {
        out.push('$');
    }
    out.push_str(&letters_out);
    if absolute_row {
        out.push('$');
    }
    out.push_str(&new_row.to_string());
    Some(out)
}

/// Parsed subset of an Excel number format.
#[derive(Debug, Clone, Copy, Default)]
struct NumberFormat {
    decimals: usize,
    percent: bool,
    thousands: bool,
}

fn parse_number_format(code: &str) -> NumberFormat {
    let fmt = code.split(';').next().unwrap_or(code);
    let percent = fmt.contains('%');
    let thousands = fmt.contains(',');
    let decimals = match fmt.find('.') {
        Some(dot) => fmt[dot + 1..]
            .chars()
            .take_while(|c| *c == '0' || *c == '#')
            .count(),
        None => 0,
    };
    NumberFormat {
        decimals,
        percent,
        thousands,
    }
}

fn format_number(raw: &str, fmt: &NumberFormat) -> String {
    let Ok(value) = raw.trim().parse::<f64>() else {
        return raw.to_owned();
    };
    let scaled = if fmt.percent { value * 100.0 } else { value };
    let mut text = format!("{scaled:.decimals$}", decimals = fmt.decimals);
    if fmt.thousands {
        let (int_part, frac_part) = match text.split_once('.') {
            Some((i, f)) => (i.to_owned(), Some(f.to_owned())),
            None => (text.clone(), None),
        };
        let negative = int_part.starts_with('-');
        let digits = int_part.trim_start_matches('-');
        let mut grouped = String::new();
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        text = format!(
            "{}{}{}",
            if negative { "-" } else { "" },
            grouped,
            frac_part.map(|f| format!(".{f}")).unwrap_or_default()
        );
    }
    if fmt.percent {
        text.push('%');
    }
    text
}

fn builtin_number_format(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct StyleFormat {
    parsed: NumberFormat,
    code: String,
}

fn load_style_formats(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Vec<StyleFormat> {
    let Ok(xml) = read_part(archive, "xl/styles.xml") else {
        return Vec::new();
    };
    let Ok(doc) = Document::parse(&xml) else {
        return Vec::new();
    };
    let mut custom: BTreeMap<u32, String> = BTreeMap::new();
    for num_fmt in doc
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "numFmt")
    {
        if let (Some(id), Some(code)) = (
            num_fmt
                .attribute("numFmtId")
                .and_then(|v| v.parse::<u32>().ok()),
            num_fmt.attribute("formatCode"),
        ) {
            custom.insert(id, code.to_owned());
        }
    }
    let mut formats = Vec::new();
    for xf in doc.descendants().filter(|node| {
        node.is_element() && node.tag_name().name() == "xf" && node.parent().is_some()
    }) {
        // Only cellXfs entries count; restrict to descendants of cellXfs.
        let in_cell_xfs = xf
            .ancestors()
            .any(|ancestor| ancestor.is_element() && ancestor.tag_name().name() == "cellXfs");
        if !in_cell_xfs {
            continue;
        }
        let num_fmt_id = xf
            .attribute("numFmtId")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let code = custom
            .get(&num_fmt_id)
            .map(String::as_str)
            .or_else(|| builtin_number_format(num_fmt_id))
            .unwrap_or("General")
            .to_owned();
        formats.push(StyleFormat {
            parsed: parse_number_format(&code),
            code,
        });
    }
    formats
}

/// Iterates over the text bodies of `<f>` formula elements in worksheet XML.
fn formula_text_bodies(xml: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<f") {
        let after = &rest[start + 2..];
        let Some(open) = after.find('>') else {
            break;
        };
        let tag = &after[..open];
        if tag.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            rest = &after[open + 1..];
            continue;
        }
        if tag.trim_end().ends_with('/') {
            rest = &after[open + 1..];
            continue;
        }
        let body = &after[open + 1..];
        let Some(end) = body.find("</f>") else {
            break;
        };
        out.push(&body[..end]);
        rest = &body[end + 4..];
    }
    out
}

/// Returns the sheet indices referenced by cross-sheet formulas in `xml`.
/// `None` means an unrecognised reference was found, so every sheet should
/// be pre-scanned.
fn formula_sheet_references(xml: &str, sheet_names: &[String]) -> Option<Vec<usize>> {
    let upper: Vec<String> = sheet_names
        .iter()
        .map(|name| name.to_ascii_uppercase())
        .collect();
    let mut refs = Vec::new();
    let mut all = false;
    for formula in formula_text_bodies(xml) {
        for (index, _) in formula.match_indices('!') {
            let before = &formula[..index];
            if before.contains('[') && before.contains(']') {
                continue;
            }
            let qualifier = if let Some(inner) = before.strip_suffix('\'') {
                match inner.rfind('\'') {
                    Some(quote) => &inner[quote + 1..],
                    None => inner,
                }
            } else {
                let start = before
                    .rfind(|ch: char| {
                        !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | ' '))
                    })
                    .map(|position| position + 1)
                    .unwrap_or(0);
                &before[start..]
            };
            let qualifier = qualifier.trim();
            if qualifier.is_empty() {
                continue;
            }
            if let Some((first, second)) = qualifier.split_once(':') {
                let a = first.trim().to_ascii_uppercase();
                let b = second.trim().to_ascii_uppercase();
                let ia = upper.iter().position(|name| *name == a);
                let ib = upper.iter().position(|name| *name == b);
                if let (Some(ia), Some(ib)) = (ia, ib) {
                    let (lo, hi) = if ia <= ib { (ia, ib) } else { (ib, ia) };
                    refs.extend(lo..=hi);
                } else {
                    all = true;
                }
            } else {
                let key = qualifier.to_ascii_uppercase();
                if let Some(found) = upper.iter().position(|name| *name == key) {
                    refs.push(found);
                } else {
                    all = true;
                }
            }
        }
    }
    if all {
        return None;
    }
    refs.sort_unstable();
    refs.dedup();
    Some(refs)
}

/// Collects raw cell values and formula texts for one worksheet so
/// cross-sheet formulas can be evaluated with a workbook-wide context.
fn collect_sheet_raw_data(xml: &str, shared_strings: &[String]) -> Option<formula::SheetData> {
    let mut values: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut formulas: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut shared_masters: BTreeMap<String, ((usize, usize), String)> = BTreeMap::new();
    let mut shared_dependents: Vec<((usize, usize), String)> = Vec::new();
    for row_fragment in find_element_fragments(xml, "row") {
        let Ok(row_doc) = Document::parse(row_fragment) else {
            continue;
        };
        let row = row_doc.root_element();
        for cell in row
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "c")
        {
            let Some((col, row_idx)) = parse_cell_ref(cell.attribute("r").unwrap_or("")) else {
                continue;
            };
            let cell_type = cell.attribute("t").unwrap_or("n");
            if let Some(formula_node) = cell
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "f")
            {
                let shared = formula_node.attribute("t") == Some("shared");
                let formula_text = formula_node
                    .text()
                    .map(str::trim)
                    .filter(|text| !text.is_empty());
                if let Some(formula_text) = formula_text {
                    if shared && let Some(si) = formula_node.attribute("si") {
                        shared_masters
                            .insert(si.to_owned(), ((row_idx, col), formula_text.to_owned()));
                    }
                    formulas.insert((row_idx, col), formula_text.to_owned());
                } else if shared && let Some(si) = formula_node.attribute("si") {
                    shared_dependents.push(((row_idx, col), si.to_owned()));
                }
            }
            let raw_value_text = cell
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "v")
                .and_then(|node| node.text())
                .unwrap_or("");
            let value = match cell_type {
                "inlineStr" => cell
                    .descendants()
                    .filter(|node| node.is_element() && node.tag_name().name() == "t")
                    .filter_map(|node| node.text())
                    .collect::<String>(),
                "str" => {
                    let collected = cell
                        .descendants()
                        .filter(|node| node.is_element() && node.tag_name().name() == "t")
                        .filter_map(|node| node.text())
                        .collect::<String>();
                    if collected.is_empty() {
                        raw_value_text.to_owned()
                    } else {
                        collected
                    }
                }
                "s" => raw_value_text
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| shared_strings.get(index).cloned())
                    .unwrap_or_default(),
                _ => raw_value_text.to_owned(),
            };
            values.insert((row_idx, col), value);
        }
    }
    for (pos, si) in shared_dependents {
        if let Some((master_pos, master_formula)) = shared_masters.get(&si) {
            let row_delta = pos.0 as isize - master_pos.0 as isize;
            let col_delta = pos.1 as isize - master_pos.1 as isize;
            let expanded = shift_formula(master_formula, row_delta, col_delta);
            formulas.insert(pos, expanded);
        }
    }
    Some(formula::SheetData { values, formulas })
}

/// Loads cached values from `xl/externalLinks/*` keyed by
/// `<WORKBOOK>!<SHEET>` (upper-cased), matching formula `[Book.xlsx]Sheet!A1`
/// references.
fn load_external_sheets(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    archive_names: &[String],
) -> BTreeMap<String, formula::SheetData> {
    let mut external = BTreeMap::new();
    for name in archive_names {
        if !name.starts_with("xl/externalLinks/")
            || !name.ends_with(".xml")
            || name.contains("/_rels/")
        {
            continue;
        }
        let Ok(xml) = read_part(archive, name) else {
            continue;
        };
        let Ok(document) = Document::parse(&xml) else {
            continue;
        };
        let (dir, file) = name
            .rsplit_once('/')
            .unwrap_or(("xl/externalLinks", name.as_str()));
        let rels_path = format!("{dir}/_rels/{file}.rels");
        let rels = read_part(archive, &rels_path)
            .ok()
            .map(|xml| parse_relationships(&xml, dir))
            .unwrap_or_default();
        let book = rels
            .values()
            .next()
            .and_then(|target| target.rsplit(['/', '\\']).next())
            .unwrap_or("external")
            .to_ascii_uppercase();
        let sheet_names: Vec<String> = document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "sheetName")
            .filter_map(|node| node.attribute("val").map(str::to_owned))
            .collect();
        for sheet_data in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "sheetData")
        {
            let sheet_id = sheet_data
                .attribute("sheetId")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let Some(sheet_name) = sheet_names.get(sheet_id) else {
                continue;
            };
            let mut values = BTreeMap::new();
            for cell in sheet_data
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "cell")
            {
                let Some((col, row)) = parse_cell_ref(cell.attribute("r").unwrap_or("")) else {
                    continue;
                };
                let value = cell
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "v")
                    .and_then(|node| node.text())
                    .or_else(|| {
                        cell.descendants()
                            .find(|node| node.is_element() && node.tag_name().name() == "t")
                            .and_then(|node| node.text())
                    })
                    .unwrap_or("")
                    .to_owned();
                values.insert((row, col), value);
            }
            let key = format!("{}!{}", book, sheet_name.to_ascii_uppercase());
            external.insert(
                key,
                formula::SheetData {
                    values,
                    formulas: BTreeMap::new(),
                },
            );
        }
    }
    external
}

fn external_books_in_formula(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut books = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '[' {
            let start = index + 1;
            if let Some(offset) = chars[start..].iter().position(|ch| *ch == ']') {
                let book: String = chars[start..start + offset].iter().collect();
                if !book.trim().is_empty() {
                    books.push(book.trim().to_owned());
                }
                index = start + offset + 1;
                continue;
            }
        }
        index += 1;
    }
    books
}

fn load_external_link_parts(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    archive_names: &[String],
) -> meta::ExternalLinks {
    let mut links = meta::ExternalLinks::default();
    for name in archive_names {
        if !name.starts_with("xl/externalLinks/")
            || !name.ends_with(".xml")
            || name.contains("/_rels/")
        {
            continue;
        }
        let Ok(xml) = read_part(archive, name) else {
            continue;
        };
        let (dir, file) = name
            .rsplit_once('/')
            .unwrap_or(("xl/externalLinks", name.as_str()));
        let rels_path = format!("{dir}/_rels/{file}.rels");
        let rels_xml = read_part(archive, &rels_path).ok();
        links.parts.push(meta::ExternalLinkPart {
            path: name.clone(),
            xml,
            rels_path: rels_xml.as_ref().map(|_| rels_path),
            rels_xml,
        });
    }
    links
}

fn parse_range_bounds(text: &str) -> Option<(usize, usize, usize, usize)> {
    let (start, end) = text.split_once(':').unwrap_or((text, text));
    let (start_col, start_row) = parse_cell_ref(start)?;
    let (end_col, end_row) = parse_cell_ref(end)?;
    Some((
        start_row.min(end_row),
        start_col.min(end_col),
        start_row.max(end_row),
        start_col.max(end_col),
    ))
}

fn rich_flag_enabled(node: roxmltree::Node<'_, '_>) -> bool {
    match node.attribute("val") {
        Some(value) => !matches!(value, "0" | "false" | "False"),
        None => true,
    }
}

fn parse_highlight_color(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "black" => [0, 0, 0],
        "blue" => [0, 0, 255],
        "cyan" => [0, 255, 255],
        "green" => [0, 255, 0],
        "magenta" => [255, 0, 255],
        "red" => [255, 0, 0],
        "white" => [255, 255, 255],
        "yellow" => [255, 255, 0],
        "darkBlue" => [0, 0, 128],
        "darkCyan" => [0, 128, 128],
        "darkGreen" => [0, 128, 0],
        "darkMagenta" => [128, 0, 128],
        "darkRed" => [128, 0, 0],
        "darkYellow" => [128, 128, 0],
        "darkGray" => [169, 169, 169],
        "lightGray" => [211, 211, 211],
        _ => return None,
    })
}

fn parse_rich_runs(
    container: roxmltree::Node<'_, '_>,
    theme: &[Option<[u8; 3]>; 12],
) -> (Option<Vec<meta::RichRun>>, bool) {
    let mut runs = Vec::new();
    let mut unsupported = false;
    let mut saw_run = false;
    for run in container
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "r")
    {
        saw_run = true;
        let text = run
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "t")
            .filter_map(|node| node.text())
            .collect::<String>();
        if text.is_empty() {
            continue;
        }
        let mut rich = meta::RichRun {
            text,
            ..meta::RichRun::default()
        };
        if let Some(rpr) = run
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "rPr")
        {
            for child in rpr.children().filter(|node| node.is_element()) {
                match child.tag_name().name() {
                    "b" => rich.bold = rich_flag_enabled(child),
                    "i" => rich.italic = rich_flag_enabled(child),
                    "color" => rich.color = style::resolve_color_node(child, theme),
                    "sz" => {
                        rich.font_size = child
                            .attribute("val")
                            .and_then(|value| value.parse::<f64>().ok())
                            .map(|value| value / 2.0);
                    }
                    "u" => {
                        rich.underline = match child.attribute("val") {
                            Some("none") => false,
                            _ => rich_flag_enabled(child),
                        };
                    }
                    "strike" => {
                        rich.strike = match child.attribute("val") {
                            Some("noStrike") => false,
                            _ => rich_flag_enabled(child),
                        };
                    }
                    "rFonts" => {
                        rich.font_family = child
                            .attribute("val")
                            .or_else(|| child.attribute("ascii"))
                            .or_else(|| child.attribute("rFont"))
                            .map(str::to_owned);
                        unsupported = true;
                    }
                    "vertAlign" => {
                        rich.vert_align = child
                            .attribute("val")
                            .filter(|value| matches!(*value, "superscript" | "subscript"))
                            .map(str::to_owned);
                    }
                    "highlight" => {
                        rich.highlight = child.attribute("val").and_then(parse_highlight_color);
                    }
                    "shd" => {
                        rich.shading = child.attribute("fill").and_then(style::parse_hex_rgb);
                    }
                    _ => {}
                }
            }
        }
        runs.push(rich);
    }
    if !saw_run || runs.is_empty() {
        return (None, unsupported);
    }
    let has_style = runs.iter().any(|run| {
        run.bold
            || run.italic
            || run.color.is_some()
            || run.font_size.is_some()
            || run.underline
            || run.strike
            || run.vert_align.is_some()
            || run.font_family.is_some()
            || run.highlight.is_some()
            || run.shading.is_some()
    });
    if has_style || runs.len() > 1 {
        (Some(runs), unsupported)
    } else {
        (None, unsupported)
    }
}

fn parse_sqref_cells(sqref: &str) -> Vec<(usize, usize)> {
    let mut cells = Vec::new();
    for part in sqref.split_whitespace() {
        let (start, end) = part.split_once(':').unwrap_or((part, part));
        let (Some((start_col, start_row)), Some((end_col, end_row))) =
            (parse_cell_ref(start), parse_cell_ref(end))
        else {
            continue;
        };
        let (c0, c1) = (start_col.min(end_col), start_col.max(end_col));
        let (r0, r1) = (start_row.min(end_row), start_row.max(end_row));
        if (r1 - r0 + 1).saturating_mul(c1 - c0 + 1) > 100_000 {
            continue;
        }
        for row in r0..=r1 {
            for col in c0..=c1 {
                cells.push((row, col));
            }
        }
    }
    cells
}

fn cell_matches_condition(value: &str, operator: &str, formula: &str) -> Option<bool> {
    let actual = value.trim().parse::<f64>().ok()?;
    let expected = formula.trim().parse::<f64>().ok()?;
    Some(match operator {
        "greaterThan" => actual > expected,
        "lessThan" => actual < expected,
        "greaterThanOrEqual" => actual >= expected,
        "lessThanOrEqual" => actual <= expected,
        "equal" => (actual - expected).abs() < 1e-9,
        "notEqual" => (actual - expected).abs() >= 1e-9,
        _ => return None,
    })
}

fn parse_cfvo(node: roxmltree::Node<'_, '_>) -> (String, Option<f64>) {
    let kind = node.attribute("type").unwrap_or("num").to_owned();
    let value = node
        .attribute("val")
        .and_then(|value| value.trim().parse::<f64>().ok());
    (kind, value)
}

fn cf_threshold(kind: &str, value: Option<f64>, min: f64, max: f64) -> f64 {
    match kind {
        "min" => min,
        "max" => max,
        "percent" | "percentile" => min + (max - min) * value.unwrap_or(0.0) / 100.0,
        _ => value.unwrap_or(min),
    }
}

fn interpolate_rgb(left: [u8; 3], right: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let mix =
        |a: u8, b: u8| -> u8 { (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8 };
    [
        mix(left[0], right[0]),
        mix(left[1], right[1]),
        mix(left[2], right[2]),
    ]
}

fn color_for_scale(value: f64, thresholds: &[f64], colors: &[[u8; 3]]) -> [u8; 3] {
    if colors.is_empty() {
        return [255, 255, 255];
    }
    if thresholds.len() < 2 || colors.len() < 2 {
        return colors[0];
    }
    if value <= thresholds[0] {
        return colors[0];
    }
    for index in 0..thresholds.len() - 1 {
        let left = thresholds[index];
        let right = thresholds[index + 1];
        if value <= right || index + 2 == thresholds.len() {
            let span = (right - left).abs();
            let t = if span < 1e-9 {
                0.0
            } else {
                (value - left) / span
            };
            let left_color = colors[index.min(colors.len() - 1)];
            let right_color = colors[(index + 1).min(colors.len() - 1)];
            return interpolate_rgb(left_color, right_color, t);
        }
    }
    *colors.last().unwrap_or(&[255, 255, 255])
}

fn attr_value(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_owned())
}

fn find_element_fragments<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let open_prefix = format!("<{tag}");
    let close = format!("</{tag}>");
    while let Some(rel) = xml[pos..].find(&open_prefix) {
        let start = pos + rel;
        let after = start + open_prefix.len();
        let next = xml[after..].chars().next();
        if !matches!(next, Some(ch) if ch.is_whitespace() || ch == '>' || ch == '/') {
            pos = start + 1;
            continue;
        }
        let bytes = xml.as_bytes();
        let mut index = after;
        let mut quote = 0u8;
        while index < bytes.len() {
            let byte = bytes[index];
            if quote != 0 {
                if byte == quote {
                    quote = 0;
                }
            } else if byte == b'"' || byte == b'\'' {
                quote = byte;
            } else if byte == b'>' {
                break;
            }
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let self_closing = xml[start..index].trim_end().ends_with('/');
        if self_closing {
            out.push(&xml[start..=index]);
            pos = index + 1;
        } else if let Some(close_rel) = xml[index + 1..].find(&close) {
            let close_start = index + 1 + close_rel;
            let end = close_start + close.len();
            out.push(&xml[start..end]);
            pos = end;
        } else {
            break;
        }
    }
    out
}

fn fragment_attribute(fragment: &str, name: &str) -> Option<String> {
    let bytes = fragment.as_bytes();
    let mut index = fragment.find('<')? + 1;
    while index < bytes.len()
        && !bytes[index].is_ascii_whitespace()
        && bytes[index] != b'>'
        && bytes[index] != b'/'
    {
        index += 1;
    }
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' || bytes[index] == b'/' {
            break;
        }
        let attr_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'>'
            && bytes[index] != b'/'
        {
            index += 1;
        }
        let attr_name = &fragment[attr_start..index];
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'=' {
            continue;
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || (bytes[index] != b'"' && bytes[index] != b'\'') {
            continue;
        }
        let quote = bytes[index];
        index += 1;
        let value_start = index;
        while index < bytes.len() && bytes[index] != quote {
            index += 1;
        }
        let value = &fragment[value_start..index];
        if index < bytes.len() {
            index += 1;
        }
        if attr_name == name || attr_name.rsplit(':').next() == Some(name) {
            return Some(value.to_owned());
        }
    }
    None
}

fn normalize_path(base_dir: &str, target: &str) -> String {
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

fn parse_relationships(xml: &str, base_dir: &str) -> HashMap<String, String> {
    let mut relationships = HashMap::new();
    let Ok(document) = Document::parse(xml) else {
        return relationships;
    };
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
        relationships.insert(id, normalize_path(base_dir, &target));
    }
    relationships
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .and_then(|child| child.text())
        .map(str::to_owned)
}

fn column_points(col_widths: &BTreeMap<usize, f64>, column: usize) -> f64 {
    (0..column)
        .map(|index| {
            let width = col_widths.get(&index).copied().unwrap_or(8.43);
            (width * 7.0 + 5.0) * 0.75
        })
        .sum()
}

fn row_points(row_heights: &BTreeMap<usize, String>, row: usize) -> f64 {
    (0..row)
        .map(|index| {
            row_heights
                .get(&index)
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value > 0.0)
                .unwrap_or(15.0)
        })
        .sum()
}

fn anchor_point(
    anchor: roxmltree::Node<'_, '_>,
    section_name: &str,
    col_widths: &BTreeMap<usize, f64>,
    row_heights: &BTreeMap<usize, String>,
) -> Option<(f64, f64)> {
    let section = anchor
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == section_name)?;
    let column = child_text(section, "col")?.trim().parse::<usize>().ok()?;
    let row = child_text(section, "row")?.trim().parse::<usize>().ok()?;
    let col_offset = child_text(section, "colOff")
        .and_then(|value| value.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
        / 12700.0;
    let row_offset = child_text(section, "rowOff")
        .and_then(|value| value.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
        / 12700.0;
    Some((
        column_points(col_widths, column) + col_offset,
        row_points(row_heights, row) + row_offset,
    ))
}

fn anchor_bbox(
    anchor: roxmltree::Node<'_, '_>,
    col_widths: &BTreeMap<usize, f64>,
    row_heights: &BTreeMap<usize, String>,
) -> Option<Rect> {
    let from = anchor_point(anchor, "from", col_widths, row_heights)?;
    if anchor.tag_name().name() == "oneCellAnchor" {
        let extent = anchor
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "ext")?;
        let width = attr_value(extent, "cx")?.parse::<f64>().ok()? / 12700.0;
        let height = attr_value(extent, "cy")?.parse::<f64>().ok()? / 12700.0;
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            return Some(Rect::new(from.0, from.1, width, height));
        }
        return None;
    }
    let to = anchor_point(anchor, "to", col_widths, row_heights)?;
    Some(Rect::new(
        from.0,
        from.1,
        (to.0 - from.0).max(1.0),
        (to.1 - from.1).max(1.0),
    ))
}

fn chart_point_values(holder: roxmltree::Node<'_, '_>) -> Vec<String> {
    let mut points: Vec<(i64, String)> = holder
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "pt")
        .filter_map(|point| {
            let index = point
                .attribute("idx")
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(0);
            let value = point
                .children()
                .find(|child| child.is_element() && child.tag_name().name() == "v")
                .and_then(|node| node.text())
                .map(|text| text.trim().to_owned())?;
            Some((index, value))
        })
        .collect();
    points.sort_by_key(|(index, _)| *index);
    points.into_iter().map(|(_, value)| value).collect()
}

fn chart_series_name(series: roxmltree::Node<'_, '_>) -> Option<String> {
    let tx = series
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "tx")?;
    if let Some(value) = tx
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "v")
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        return Some(value.to_owned());
    }
    let cached: Vec<String> = tx
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "pt")
        .filter_map(|point| {
            point
                .children()
                .find(|child| child.is_element() && child.tag_name().name() == "v")
                .and_then(|node| node.text())
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        })
        .collect();
    if !cached.is_empty() {
        return Some(cached.join(" "));
    }
    tx.descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "f")
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[derive(Default)]
struct ChartSeriesData {
    name: Option<String>,
    raw_values: Vec<String>,
    values: Vec<f64>,
    color: Option<[u8; 3]>,
}

#[derive(Default)]
struct ChartData {
    title: Option<String>,
    kind: String,
    grouping: String,
    categories: Vec<String>,
    series_count: usize,
    series: Vec<ChartSeriesData>,
}

fn parse_chart_data(chart_xml: &str) -> Option<ChartData> {
    let document = Document::parse(chart_xml).ok()?;
    let title = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "title")
        .map(|title| {
            title
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "t")
                .filter_map(|node| node.text())
                .collect::<String>()
        })
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let kind = document
        .descendants()
        .find_map(|node| {
            if !node.is_element() {
                return None;
            }
            let kind = match node.tag_name().name() {
                "barChart" | "bar3DChart" => "bar",
                "lineChart" | "line3DChart" => "line",
                "pieChart" | "pie3DChart" => "pie",
                "doughnutChart" => "doughnut",
                "scatterChart" => "scatter",
                "areaChart" | "area3DChart" => "area",
                "radarChart" => "radar",
                "stockChart" => "stock",
                "surfaceChart" | "surface3DChart" => "surface",
                "bubbleChart" => "bubble",
                _ => return None,
            };
            Some(kind)
        })
        .unwrap_or("chart")
        .to_owned();
    let series_nodes: Vec<roxmltree::Node<'_, '_>> = document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "ser")
        .collect();
    let categories = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cat")
        .map(chart_point_values)
        .unwrap_or_default();
    let series = series_nodes
        .iter()
        .map(|series_node| {
            let name = chart_series_name(*series_node);
            let raw_values = series_node
                .children()
                .find(|node| node.is_element() && matches!(node.tag_name().name(), "val" | "yVal"))
                .or_else(|| {
                    series_node.descendants().find(|node| {
                        node.is_element() && matches!(node.tag_name().name(), "val" | "yVal")
                    })
                })
                .map(chart_point_values)
                .unwrap_or_default();
            let values = raw_values
                .iter()
                .filter_map(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .collect();
            let color = series_node
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "srgbClr")
                .and_then(|node| node.attribute("val"))
                .and_then(style::parse_hex_rgb);
            ChartSeriesData {
                name,
                raw_values,
                values,
                color,
            }
        })
        .collect();
    let grouping = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "grouping")
        .and_then(|node| node.attribute("val"))
        .unwrap_or("clustered")
        .to_owned();
    Some(ChartData {
        title,
        kind,
        grouping,
        categories,
        series_count: series_nodes.len(),
        series,
    })
}

fn chart_placeholder_text(chart_xml: &str) -> Option<String> {
    let data = parse_chart_data(chart_xml)?;
    let mut text = match &data.title {
        Some(title) => format!(
            "Chart: {title} ({}, {} series)",
            data.kind, data.series_count
        ),
        None => format!("Chart ({}, {} series)", data.kind, data.series_count),
    };
    if !data.categories.is_empty() {
        text.push_str(&format!("; Categories: {}", data.categories.join(", ")));
    }
    for (index, series) in data.series.iter().enumerate() {
        if series.name.is_some() || !series.raw_values.is_empty() {
            let label = series
                .name
                .clone()
                .unwrap_or_else(|| format!("Series {}", index + 1));
            text.push_str(&format!(
                "; Series: {label}: {}",
                series.raw_values.join(", ")
            ));
        }
    }
    Some(text)
}

fn chart_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn chart_adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&chart_crc32(&crc_data).to_be_bytes());
}

fn encode_chart_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    let row_bytes = width as usize * 3;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgb[row * row_bytes..(row + 1) * row_bytes]);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut offset = 0usize;
    while offset < raw.len() {
        let length = (raw.len() - offset).min(65_535);
        let final_block = offset + length == raw.len();
        zlib.push(u8::from(final_block));
        zlib.extend_from_slice(&(length as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(length as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + length]);
        offset += length;
    }
    zlib.extend_from_slice(&chart_adler32(&raw).to_be_bytes());
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

fn chart_pixel_fill(
    rgb: &mut [u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    color: [u8; 3],
) {
    if x < width && y < height {
        let index = (y * width + x) * 3;
        rgb[index] = color[0];
        rgb[index + 1] = color[1];
        rgb[index + 2] = color[2];
    }
}

#[expect(clippy::too_many_arguments)]
fn chart_draw_rect(
    rgb: &mut [u8],
    width: usize,
    height: usize,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    color: [u8; 3],
) {
    for y in y0..=y1.min(height.saturating_sub(1)) {
        for x in x0..=x1.min(width.saturating_sub(1)) {
            chart_pixel_fill(rgb, width, height, x, y, color);
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn chart_draw_line(
    rgb: &mut [u8],
    width: usize,
    height: usize,
    x0: isize,
    y0: isize,
    x1: isize,
    y1: isize,
    color: [u8; 3],
) {
    let mut x = x0;
    let mut y = y0;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        if x >= 0 && y >= 0 {
            chart_pixel_fill(rgb, width, height, x as usize, y as usize, color);
        }
        if x == x1 && y == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += sx;
        }
        if doubled <= dx {
            error += dx;
            y += sy;
        }
    }
}

fn chart_glyph(ch: char) -> [u8; 5] {
    match ch.to_ascii_uppercase() {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b111, 0b100, 0b100, 0b100, 0b111],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b111, 0b100, 0b101, 0b101, 0b111],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b111],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b101, 0b111, 0b111, 0b111, 0b101],
        'O' => [0b111, 0b101, 0b101, 0b101, 0b111],
        'P' => [0b111, 0b101, 0b111, 0b100, 0b100],
        'Q' => [0b111, 0b101, 0b101, 0b111, 0b001],
        'R' => [0b111, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b111, 0b100, 0b111, 0b001, 0b111],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        '%' => [0b101, 0b001, 0b010, 0b100, 0b101],
        _ => [0b000, 0b000, 0b000, 0b000, 0b000],
    }
}

fn chart_text_width(text: &str, scale: usize) -> usize {
    text.chars().count() * 4 * scale
}

#[expect(clippy::too_many_arguments)]
fn chart_draw_text(
    rgb: &mut [u8],
    width: usize,
    height: usize,
    x: isize,
    y: isize,
    text: &str,
    color: [u8; 3],
    scale: usize,
) {
    let mut cursor = x;
    for ch in text.chars() {
        let glyph = chart_glyph(ch);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3 {
                if bits & (1 << (2 - col)) != 0 {
                    let px = cursor + (col * scale) as isize;
                    let py = y + (row * scale) as isize;
                    if px >= 0 && py >= 0 {
                        chart_draw_rect(
                            rgb,
                            width,
                            height,
                            px as usize,
                            py as usize,
                            (px + scale as isize - 1) as usize,
                            (py + scale as isize - 1) as usize,
                            color,
                        );
                    }
                }
            }
        }
        cursor += (4 * scale) as isize;
    }
}

fn chart_ascii_label(text: &str, fallback: &str) -> String {
    if !text.is_empty() && text.is_ascii() {
        text.chars().take(12).collect()
    } else {
        fallback.to_owned()
    }
}

fn chart_format_value(value: f64) -> String {
    if (value - value.round()).abs() < 1e-6 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.1}")
    }
}

fn chart_blend(left: [u8; 3], right: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let mix =
        |a: u8, b: u8| -> u8 { (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8 };
    [
        mix(left[0], right[0]),
        mix(left[1], right[1]),
        mix(left[2], right[2]),
    ]
}

fn chart_png(data: &ChartData) -> Option<Vec<u8>> {
    if data.series.iter().all(|series| series.values.is_empty()) {
        return None;
    }
    let width = 480usize;
    let height = 320usize;
    let mut rgb = vec![255u8; width * height * 3];
    let palette: [[u8; 3]; 8] = [
        [68, 114, 196],
        [237, 125, 49],
        [165, 165, 165],
        [255, 192, 0],
        [91, 155, 213],
        [112, 173, 71],
        [112, 48, 160],
        [0, 176, 240],
    ];
    let series_color = |index: usize| -> [u8; 3] {
        data.series
            .get(index)
            .and_then(|series| series.color)
            .unwrap_or(palette[index % palette.len()])
    };
    let left = 42usize;
    let right = width - 16;
    let top = 32usize;
    let bottom = height - 58;
    let plot_width = right - left;
    let plot_height = bottom - top;
    if let Some(title) = &data.title
        && title.is_ascii()
    {
        let label = title.chars().take(40).collect::<String>();
        let text_width = chart_text_width(&label, 2);
        chart_draw_text(
            &mut rgb,
            width,
            height,
            ((width.saturating_sub(text_width)) / 2) as isize,
            8,
            &label,
            [40, 40, 40],
            2,
        );
    }
    for level in 0..=4 {
        let y = bottom - plot_height * level / 4;
        chart_draw_line(
            &mut rgb,
            width,
            height,
            left as isize,
            y as isize,
            right as isize,
            y as isize,
            [225, 225, 225],
        );
    }
    chart_draw_line(
        &mut rgb,
        width,
        height,
        left as isize,
        top as isize,
        left as isize,
        bottom as isize,
        [90, 90, 90],
    );
    chart_draw_line(
        &mut rgb,
        width,
        height,
        left as isize,
        bottom as isize,
        right as isize,
        bottom as isize,
        [90, 90, 90],
    );
    let category_count = data
        .categories
        .len()
        .max(
            data.series
                .iter()
                .map(|series| series.values.len())
                .max()
                .unwrap_or(0),
        )
        .max(1);
    let category_label = |index: usize| -> String {
        data.categories
            .get(index)
            .map(|value| chart_ascii_label(value, &format!("{}", index + 1)))
            .unwrap_or_else(|| format!("{}", index + 1))
    };
    let max_value = data
        .series
        .iter()
        .flat_map(|series| series.values.iter().copied())
        .fold(0.0f64, f64::max)
        .max(1.0);
    let min_value = data
        .series
        .iter()
        .flat_map(|series| series.values.iter().copied())
        .fold(0.0f64, f64::min)
        .min(0.0);
    let value_range = (max_value - min_value).max(1.0);
    let value_to_y = |value: f64| -> usize {
        let ratio = (value - min_value) / value_range;
        bottom.saturating_sub((ratio.clamp(0.0, 1.0) * plot_height as f64).round() as usize)
    };
    let zero_y = value_to_y(0.0);
    let group_width = plot_width as f64 / category_count as f64;
    for index in 0..category_count {
        let label = category_label(index);
        let label_width = chart_text_width(&label, 1);
        let center = left as f64 + (index as f64 + 0.5) * group_width;
        chart_draw_text(
            &mut rgb,
            width,
            height,
            (center - label_width as f64 / 2.0).round() as isize,
            (bottom + 8) as isize,
            &label,
            [70, 70, 70],
            1,
        );
    }
    chart_draw_text(
        &mut rgb,
        width,
        height,
        4,
        (top.saturating_sub(6)) as isize,
        &chart_format_value(max_value),
        [70, 70, 70],
        1,
    );
    chart_draw_text(
        &mut rgb,
        width,
        height,
        4,
        (bottom.saturating_sub(4)) as isize,
        &chart_format_value(min_value),
        [70, 70, 70],
        1,
    );
    match data.kind.as_str() {
        "pie" | "doughnut" => {
            let values: Vec<f64> = data
                .series
                .iter()
                .flat_map(|series| series.values.iter().copied())
                .collect();
            let total: f64 = values.iter().filter(|value| **value > 0.0).sum();
            if total > 0.0 {
                let cx = (left + right) as f64 / 2.0;
                let cy = (top + bottom) as f64 / 2.0;
                let radius = (plot_width.min(plot_height) as f64) * 0.45;
                let mut bounds = Vec::new();
                let mut accumulated = 0.0f64;
                for value in &values {
                    let fraction = if *value > 0.0 { *value / total } else { 0.0 };
                    accumulated += fraction;
                    bounds.push(accumulated * std::f64::consts::TAU);
                }
                let hole = if data.kind == "doughnut" {
                    radius * 0.45
                } else {
                    0.0
                };
                for y in top..=bottom {
                    for x in left..=right {
                        let dx = x as f64 - cx;
                        let dy = y as f64 - cy;
                        let distance = dx * dx + dy * dy;
                        if distance > radius * radius || distance < hole * hole {
                            continue;
                        }
                        let mut angle = dy.atan2(dx);
                        if angle < 0.0 {
                            angle += std::f64::consts::TAU;
                        }
                        let slice = bounds
                            .iter()
                            .position(|bound| angle <= *bound)
                            .unwrap_or(values.len().saturating_sub(1));
                        chart_pixel_fill(
                            &mut rgb,
                            width,
                            height,
                            x,
                            y,
                            palette[slice % palette.len()],
                        );
                    }
                }
            }
        }
        "line" | "scatter" | "area" => {
            for (series_index, series) in data.series.iter().enumerate() {
                let color = series_color(series_index);
                let mut previous: Option<(isize, isize)> = None;
                for (index, value) in series.values.iter().enumerate() {
                    let x = left
                        + ((index as f64 + 0.5) / category_count as f64 * plot_width as f64).round()
                            as usize;
                    let y = value_to_y(*value);
                    if data.kind == "area" {
                        let fill = chart_blend(color, [255, 255, 255], 0.55);
                        chart_draw_rect(&mut rgb, width, height, x, y, x, zero_y.max(y), fill);
                        if let Some((px_signed, py_signed)) = previous {
                            let px = px_signed.max(0) as usize;
                            let py = py_signed.max(0) as usize;
                            for step in px..=x {
                                let t = if x == px {
                                    0.0
                                } else {
                                    (step - px) as f64 / (x - px) as f64
                                };
                                let line_y =
                                    (py as f64 + (y as f64 - py as f64) * t).round() as usize;
                                chart_draw_rect(
                                    &mut rgb,
                                    width,
                                    height,
                                    step,
                                    line_y,
                                    step,
                                    zero_y.max(line_y),
                                    fill,
                                );
                            }
                        }
                    }
                    if (data.kind == "line" || data.kind == "area")
                        && let Some((px, py)) = previous
                    {
                        chart_draw_line(
                            &mut rgb, width, height, px, py, x as isize, y as isize, color,
                        );
                    }
                    chart_draw_rect(
                        &mut rgb,
                        width,
                        height,
                        x.saturating_sub(2),
                        y.saturating_sub(2),
                        x + 2,
                        y + 2,
                        color,
                    );
                    if category_count <= 8 {
                        let label = chart_format_value(*value);
                        chart_draw_text(
                            &mut rgb,
                            width,
                            height,
                            x as isize - (chart_text_width(&label, 1) / 2) as isize,
                            y as isize - 12,
                            &label,
                            [60, 60, 60],
                            1,
                        );
                    }
                    previous = Some((x as isize, y as isize));
                }
            }
        }
        "radar" => {
            let cx = (left + right) as f64 / 2.0;
            let cy = (top + bottom) as f64 / 2.0;
            let radius = (plot_width.min(plot_height) as f64) * 0.42;
            for index in 0..category_count {
                let angle = -std::f64::consts::FRAC_PI_2
                    + index as f64 * std::f64::consts::TAU / category_count as f64;
                let x = cx + angle.cos() * radius;
                let y = cy + angle.sin() * radius;
                chart_draw_line(
                    &mut rgb,
                    width,
                    height,
                    cx as isize,
                    cy as isize,
                    x as isize,
                    y as isize,
                    [210, 210, 210],
                );
            }
            for (series_index, series) in data.series.iter().enumerate() {
                let color = series_color(series_index);
                let mut previous: Option<(isize, isize)> = None;
                let mut first: Option<(isize, isize)> = None;
                for (index, value) in series.values.iter().enumerate() {
                    let angle = -std::f64::consts::FRAC_PI_2
                        + index as f64 * std::f64::consts::TAU / category_count as f64;
                    let ratio = (value.max(0.0) / max_value).clamp(0.0, 1.0);
                    let x = cx + angle.cos() * radius * ratio;
                    let y = cy + angle.sin() * radius * ratio;
                    if let Some((px, py)) = previous {
                        chart_draw_line(
                            &mut rgb, width, height, px, py, x as isize, y as isize, color,
                        );
                    } else {
                        first = Some((x as isize, y as isize));
                    }
                    chart_draw_rect(
                        &mut rgb,
                        width,
                        height,
                        (x as isize - 2).max(0) as usize,
                        (y as isize - 2).max(0) as usize,
                        (x as isize + 2).max(0) as usize,
                        (y as isize + 2).max(0) as usize,
                        color,
                    );
                    previous = Some((x as isize, y as isize));
                }
                if let (Some((px, py)), Some((fx, fy))) = (previous, first) {
                    chart_draw_line(&mut rgb, width, height, px, py, fx, fy, color);
                }
            }
        }
        _ => {
            let stacked = matches!(data.grouping.as_str(), "stacked" | "percentStacked");
            let percent = data.grouping == "percentStacked";
            let stacked_max = if stacked {
                (0..category_count)
                    .map(|index| {
                        let sum: f64 = data
                            .series
                            .iter()
                            .filter_map(|series| series.values.get(index).copied())
                            .filter(|value| *value > 0.0)
                            .sum();
                        if percent { 1.0 } else { sum }
                    })
                    .fold(0.0f64, f64::max)
                    .max(1.0)
            } else {
                max_value
            };
            let series_count = data.series.len().max(1) as f64;
            let bar_width = (group_width * 0.72 / series_count).max(1.0);
            for (series_index, series) in data.series.iter().enumerate() {
                let color = series_color(series_index);
                for (index, value) in series.values.iter().enumerate() {
                    let group_x = left as f64 + index as f64 * group_width;
                    let (x0, x1) = if stacked {
                        let x0 = (group_x + group_width * 0.14).round() as usize;
                        let x1 = (group_x + group_width * 0.86).round() as usize;
                        (x0, x1)
                    } else {
                        let x0 = (group_x + group_width * 0.14 + bar_width * series_index as f64)
                            .round() as usize;
                        (x0, (x0 as f64 + bar_width - 1.0).round() as usize)
                    };
                    let value = if percent {
                        let total: f64 = data
                            .series
                            .iter()
                            .filter_map(|series| series.values.get(index).copied())
                            .filter(|value| *value > 0.0)
                            .sum();
                        if total > 0.0 {
                            value.max(0.0) / total
                        } else {
                            0.0
                        }
                    } else {
                        value.max(0.0)
                    };
                    let bar_height = ((value / stacked_max) * plot_height as f64).round() as usize;
                    let base_y = if stacked {
                        let prior: f64 = data.series[..series_index]
                            .iter()
                            .filter_map(|series| series.values.get(index).copied())
                            .filter(|value| *value > 0.0)
                            .map(|value| {
                                if percent {
                                    let total: f64 = data
                                        .series
                                        .iter()
                                        .filter_map(|series| series.values.get(index).copied())
                                        .filter(|value| *value > 0.0)
                                        .sum();
                                    if total > 0.0 { value / total } else { 0.0 }
                                } else {
                                    value
                                }
                            })
                            .sum();
                        let prior_height =
                            ((prior / stacked_max) * plot_height as f64).round() as usize;
                        bottom.saturating_sub(prior_height)
                    } else {
                        bottom
                    };
                    let y0 = base_y.saturating_sub(bar_height);
                    let y1 = base_y.saturating_sub(1);
                    chart_draw_rect(&mut rgb, width, height, x0, y0, x1, y1, color);
                    if !stacked && x1.saturating_sub(x0) >= 8 && category_count <= 8 {
                        let label = chart_format_value(value);
                        chart_draw_text(
                            &mut rgb,
                            width,
                            height,
                            x0 as isize
                                + ((x1 - x0) as isize - chart_text_width(&label, 1) as isize) / 2,
                            y0 as isize - 10,
                            &label,
                            [60, 60, 60],
                            1,
                        );
                    }
                }
            }
        }
    }
    let legend_y = height - 20;
    let mut legend_x = left as isize;
    for (index, series) in data.series.iter().enumerate().take(6) {
        if legend_x > (right as isize - 30) {
            break;
        }
        let color = series_color(index);
        chart_draw_rect(
            &mut rgb,
            width,
            height,
            legend_x as usize,
            legend_y,
            legend_x as usize + 8,
            legend_y + 8,
            color,
        );
        let label = series
            .name
            .as_deref()
            .map(|name| chart_ascii_label(name, &format!("S{}", index + 1)))
            .unwrap_or_else(|| format!("S{}", index + 1));
        let label = label.chars().take(10).collect::<String>();
        chart_draw_text(
            &mut rgb,
            width,
            height,
            legend_x + 11,
            legend_y as isize + 2,
            &label,
            [50, 50, 50],
            1,
        );
        legend_x += 11 + chart_text_width(&label, 1) as isize + 10;
    }
    Some(encode_chart_png(width as u32, height as u32, &rgb))
}

#[expect(clippy::too_many_arguments)]
fn parse_drawing_images(
    drawing_path: &str,
    drawing_xml: &str,
    drawing_rels: &HashMap<String, String>,
    col_widths: &BTreeMap<usize, f64>,
    row_heights: &BTreeMap<usize, String>,
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    resources: &mut Vec<ResourceRef>,
    media_images: &mut HashMap<String, Vec<u8>>,
    losses: &mut ConversionLoss,
) -> Vec<Block> {
    let Ok(document) = Document::parse(drawing_xml) else {
        return Vec::new();
    };
    let mut blocks = Vec::new();
    for anchor in document.descendants().filter(|node| {
        node.is_element() && matches!(node.tag_name().name(), "twoCellAnchor" | "oneCellAnchor")
    }) {
        if anchor
            .descendants()
            .any(|node| node.is_element() && node.tag_name().name() == "chart")
        {
            let chart_path = anchor
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "chart")
                .and_then(|node| attr_value(node, "id"))
                .and_then(|rid| drawing_rels.get(&rid).cloned());
            let chart_xml = chart_path.as_deref().and_then(|path| {
                let mut xml = String::new();
                archive.by_name(path).ok()?.read_to_string(&mut xml).ok()?;
                Some(xml)
            });
            let placeholder = chart_xml.as_deref().and_then(chart_placeholder_text);
            if let Some(text) = placeholder {
                let bbox = anchor_bbox(anchor, col_widths, row_heights)
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, 240.0, 160.0));
                let chart_image = chart_xml
                    .as_deref()
                    .and_then(parse_chart_data)
                    .and_then(|data| chart_png(&data));
                let mut image_added = false;
                if let Some(data) = chart_image {
                    let resource_name =
                        format!("chart:{}", chart_path.as_deref().unwrap_or("chart"));
                    media_images.insert(resource_name.clone(), data);
                    let resource = ResourceRef {
                        kind: ResourceKind::Image,
                        name: resource_name.clone(),
                        bytes: media_images
                            .get(&resource_name)
                            .map(|data| data.to_vec())
                            .unwrap_or_default(),
                    };
                    resources.push(resource.clone());
                    blocks.push(Block {
                        bbox,
                        kind: BlockKind::Image {
                            resource: Some(resource),
                            alt: Some(text.clone()),
                        },
                        lines: Vec::new(),
                        reading_order: 0,
                    });
                    image_added = true;
                }
                let text_bbox = if image_added {
                    Rect::new(
                        bbox.x,
                        (bbox.y + bbox.height - 14.0).max(0.0),
                        bbox.width,
                        14.0,
                    )
                } else {
                    bbox
                };
                blocks.push(Block {
                    bbox: text_bbox,
                    kind: BlockKind::Text(text.clone()),
                    lines: vec![Line {
                        bbox: text_bbox,
                        baseline: text_bbox.y + 12.0,
                        glyphs: Vec::new(),
                        text,
                        style: Style::default(),
                    }],
                    reading_order: if image_added { 1 } else { 0 },
                });
                losses.record(
                    "xlsx_chart_placeholder",
                    chart_path,
                    "XLSX chart is rendered as an image with a text summary",
                );
            } else {
                losses.record(
                    "xlsx_chart_omitted",
                    Some(drawing_path.to_owned()),
                    "XLSX chart is not converted to IR yet",
                );
            }
            continue;
        }
        let Some(picture) = anchor
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "pic")
        else {
            continue;
        };
        let Some(embed) = picture
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "blip")
            .and_then(|node| attr_value(node, "embed"))
        else {
            continue;
        };
        let Some(media_path) = drawing_rels.get(&embed).cloned() else {
            continue;
        };
        let mut data = Vec::new();
        let Ok(mut entry) = archive.by_name(&media_path) else {
            continue;
        };
        if entry.read_to_end(&mut data).is_err() {
            continue;
        }
        media_images.insert(media_path.clone(), data);
        let bbox = anchor_bbox(anchor, col_widths, row_heights)
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 96.0, 60.0));
        let alt = picture
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "cNvPr")
            .and_then(|node| {
                attr_value(node, "descr")
                    .or_else(|| attr_value(node, "title"))
                    .filter(|value| !value.is_empty())
            });
        let resource = if let Some(existing) = resources
            .iter()
            .find(|resource| resource.kind == ResourceKind::Image && resource.name == media_path)
        {
            existing.clone()
        } else {
            let resource = ResourceRef {
                kind: ResourceKind::Image,
                name: media_path.clone(),
                bytes: media_images.get(&media_path).cloned().unwrap_or_default(),
            };
            resources.push(resource.clone());
            resource
        };
        blocks.push(Block {
            bbox,
            kind: BlockKind::Image {
                resource: Some(resource),
                alt,
            },
            lines: Vec::new(),
            reading_order: 0,
        });
    }
    blocks
}

fn parse_external_relationships(xml: &str) -> HashMap<String, String> {
    let mut relationships = HashMap::new();
    let Ok(document) = Document::parse(xml) else {
        return relationships;
    };
    for relationship in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
    {
        if relationship.attribute("TargetMode") != Some("External") {
            continue;
        }
        let Some(id) = attr_value(relationship, "Id") else {
            continue;
        };
        let Some(target) = attr_value(relationship, "Target") else {
            continue;
        };
        relationships.insert(id, target);
    }
    relationships
}

fn load_sheet_hyperlinks(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    sheet_path: &str,
    sheet_xml: &str,
) -> (BTreeMap<(usize, usize), String>, bool) {
    let fragments = find_element_fragments(sheet_xml, "hyperlink");
    if fragments.is_empty() {
        return (BTreeMap::new(), false);
    }
    let (base_dir, file_name) = sheet_path
        .rsplit_once('/')
        .unwrap_or(("xl/worksheets", sheet_path));
    let rels_path = format!("{base_dir}/_rels/{file_name}.rels");
    let external = read_part(archive, &rels_path)
        .ok()
        .map(|xml| parse_external_relationships(&xml))
        .unwrap_or_default();
    let mut links = BTreeMap::new();
    let mut unresolved = false;
    for fragment in fragments {
        let Some(reference) = fragment_attribute(fragment, "ref") else {
            unresolved = true;
            continue;
        };
        let Some((col, row)) = parse_cell_ref(&reference) else {
            unresolved = true;
            continue;
        };
        let rid = fragment_attribute(fragment, "id");
        if let Some(rid) = rid
            && let Some(url) = external.get(&rid)
        {
            links.insert((row, col), url.clone());
            continue;
        }
        unresolved = true;
    }
    (links, unresolved)
}

#[derive(Debug, Clone)]
struct SheetTable {
    name: String,
    r0: usize,
    c0: usize,
    r1: usize,
    c1: usize,
    columns: Vec<String>,
}

fn load_sheet_tables(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    sheet_path: &str,
    table_ids: &[String],
) -> Vec<SheetTable> {
    if table_ids.is_empty() {
        return Vec::new();
    }
    let (base_dir, file_name) = sheet_path
        .rsplit_once('/')
        .unwrap_or(("xl/worksheets", sheet_path));
    let rels_path = format!("{base_dir}/_rels/{file_name}.rels");
    let rels = read_part(archive, &rels_path)
        .ok()
        .map(|xml| parse_relationships(&xml, base_dir))
        .unwrap_or_default();
    let mut tables = Vec::new();
    for rid in table_ids {
        let Some(target) = rels.get(rid) else {
            continue;
        };
        let Ok(xml) = read_part(archive, target) else {
            continue;
        };
        let Ok(document) = Document::parse(&xml) else {
            continue;
        };
        let Some(table) = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "table")
        else {
            continue;
        };
        let Some(name) = table.attribute("name") else {
            continue;
        };
        let Some((r0, c0, r1, c1)) = table.attribute("ref").and_then(parse_range_bounds) else {
            continue;
        };
        let columns: Vec<String> = table
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "tableColumn")
            .filter_map(|node| node.attribute("name").map(str::to_owned))
            .collect();
        tables.push(SheetTable {
            name: name.to_owned(),
            r0,
            c0,
            r1,
            c1,
            columns,
        });
    }
    tables
}

fn structured_range_replacement(table: &SheetTable, content: &str) -> Option<String> {
    let trimmed = content.trim();
    let (kind, column_name) = if let Some(inner) = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    {
        let parts: Vec<&str> = inner.split("],[").collect();
        let kind = parts.first().map(|value| value.trim()).unwrap_or("");
        let column = parts.get(1).map(|value| value.trim());
        (kind, column)
    } else {
        (trimmed, None)
    };
    let (r0, r1, c0, c1) = if let Some(column_name) = column_name {
        let column_index = table
            .columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(column_name))?;
        let col = table.c0 + column_index;
        match kind.to_ascii_uppercase().as_str() {
            "#ALL" => (table.r0, table.r1, col, col),
            "#HEADERS" => (table.r0, table.r0, col, col),
            "#DATA" => (table.r0 + 1, table.r1, col, col),
            _ => return None,
        }
    } else {
        match trimmed.to_ascii_uppercase().as_str() {
            "#ALL" => (table.r0, table.r1, table.c0, table.c1),
            "#DATA" => (table.r0 + 1, table.r1, table.c0, table.c1),
            "#HEADERS" => (table.r0, table.r0, table.c0, table.c1),
            _ => {
                let column_index = table
                    .columns
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(trimmed))?;
                let col = table.c0 + column_index;
                (table.r0 + 1, table.r1, col, col)
            }
        }
    };
    if r0 > r1 || c0 > c1 {
        return Some("#REF!".to_owned());
    }
    let start = cell_reference(r0, c0);
    let end = cell_reference(r1, c1);
    Some(if start == end {
        start
    } else {
        format!("{start}:{end}")
    })
}

fn rewrite_structured_refs(formula: &str, tables: &[SheetTable]) -> String {
    if tables.is_empty() {
        return formula.to_owned();
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '"' {
            out.push('"');
            index += 1;
            while index < chars.len() {
                out.push(chars[index]);
                if chars[index] == '"' {
                    if index + 1 < chars.len() && chars[index + 1] == '"' {
                        out.push('"');
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }
        let mut matched = false;
        for table in tables {
            let name_chars: Vec<char> = table.name.chars().collect();
            if index + name_chars.len() >= chars.len() {
                continue;
            }
            let same = name_chars
                .iter()
                .enumerate()
                .all(|(offset, ch)| chars[index + offset].eq_ignore_ascii_case(ch));
            if !same || chars[index + name_chars.len()] != '[' {
                continue;
            }
            let bracket_start = index + name_chars.len();
            let mut depth = 0usize;
            let mut end = None;
            for (offset, ch) in chars[bracket_start..].iter().enumerate() {
                match ch {
                    '[' => depth += 1,
                    ']' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = Some(bracket_start + offset);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(end) = end else {
                continue;
            };
            let content: String = chars[bracket_start + 1..end].iter().collect();
            if let Some(replacement) = structured_range_replacement(table, &content) {
                out.push_str(&replacement);
                index = end + 1;
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// Read an XLSX workbook into an IR document.
pub fn xlsx_to_ir(bytes: &[u8]) -> Result<IrDocument, XlsxError> {
    xlsx_to_ir_with_images(bytes).map(|(document, _media)| document)
}

/// Read an XLSX workbook into an IR document and return embedded media bytes.
pub fn xlsx_to_ir_with_images(
    bytes: &[u8],
) -> Result<(IrDocument, HashMap<String, Vec<u8>>), XlsxError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| XlsxError::Zip(error.to_string()))?;
    let archive_names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    let mut losses = ConversionLoss::default();
    let mut media_images: HashMap<String, Vec<u8>> = HashMap::new();
    let mut resources: Vec<ResourceRef> = Vec::new();
    let mut processed_drawings: HashSet<String> = HashSet::new();
    let mut processed_chartsheets: HashSet<String> = HashSet::new();
    let preserved_styles_xml = read_part(&mut archive, "xl/styles.xml").ok();
    let theme_xml = read_part(&mut archive, "xl/theme/theme1.xml").ok();
    let style_table = preserved_styles_xml
        .as_deref()
        .map(|styles_xml| style::load(styles_xml, theme_xml.as_deref()))
        .unwrap_or_default();
    for feature in &style_table.unrendered_features {
        losses.record(
            "xlsx_style_omitted",
            Some("xl/styles.xml"),
            format!("XLSX style detail omitted in flow formats: {feature}"),
        );
    }
    if preserved_styles_xml
        .as_deref()
        .is_some_and(style::has_number_format_color)
    {
        losses.record(
            "xlsx_number_format_color_omitted",
            Some("xl/styles.xml"),
            "XLSX number format color tokens (for example [Red]) are not rendered in flow formats",
        );
    }
    let workbook_xml = read_part(&mut archive, "xl/workbook.xml")?;
    let workbook =
        Document::parse(&workbook_xml).map_err(|error| XlsxError::Xml(error.to_string()))?;

    // Load shared strings if present.
    let theme_colors = style::parse_theme_colors(theme_xml.as_deref());
    let mut shared_rich_text_unsupported = false;
    let mut shared_strings: Vec<String> = Vec::new();
    let mut shared_rich_runs: Vec<Option<Vec<meta::RichRun>>> = Vec::new();
    if let Ok(xml) = read_part(&mut archive, "xl/sharedStrings.xml")
        && let Ok(doc) = Document::parse(&xml)
    {
        for si in doc
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "si")
        {
            let text = si
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "t")
                .filter_map(|t| t.text())
                .collect::<String>();
            let (runs, unsupported) = parse_rich_runs(si, &theme_colors);
            if unsupported {
                shared_rich_text_unsupported = true;
            }
            shared_strings.push(text);
            shared_rich_runs.push(runs);
        }
    }
    if shared_rich_text_unsupported {
        losses.record(
            "xlsx_rich_text_omitted",
            Some("xl/sharedStrings.xml"),
            "XLSX rich text font family is not rendered in PDF flow output",
        );
    }

    // Number formats per cell style index (cellXfs).
    let style_formats = load_style_formats(&mut archive);

    let mut sheet_names = Vec::new();
    let mut sheet_entries: Vec<(String, Option<String>)> = Vec::new();
    for sheet in workbook
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sheet")
    {
        if let Some(name) = sheet.attribute("name") {
            sheet_names.push(name.to_owned());
            sheet_entries.push((name.to_owned(), attr_value(sheet, "id")));
        }
    }
    if sheet_names.is_empty() {
        return Err(XlsxError::NoSheets);
    }
    let sheet_order: Vec<String> = sheet_names
        .iter()
        .map(|name| name.to_ascii_uppercase())
        .collect();
    let date_1904 = workbook
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "workbookPr")
        .and_then(|node| node.attribute("date1904"))
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    // Resolve each sheet's part path through workbook.xml relationships
    // (falling back to positional `sheetN.xml` when rels are absent).
    let workbook_rels = read_part(&mut archive, "xl/_rels/workbook.xml.rels")
        .ok()
        .map(|xml| parse_relationships(&xml, "xl"))
        .unwrap_or_default();
    let sheet_paths: Vec<String> = sheet_entries
        .iter()
        .enumerate()
        .map(|(index, (_, rid))| {
            rid.as_ref()
                .and_then(|rid| workbook_rels.get(rid).cloned())
                .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", index + 1))
        })
        .collect();

    // Print areas from workbook `definedNames` (`_xlnm.Print_Area`):
    // sheet index -> (start_row, end_row, start_col, end_col), inclusive.
    let mut print_areas: BTreeMap<usize, (usize, usize, usize, usize)> = BTreeMap::new();
    for defined in workbook
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "definedName")
    {
        if defined.attribute("name") != Some("_xlnm.Print_Area") {
            continue;
        }
        let sheet_index = defined
            .attribute("localSheetId")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let Some(text) = defined.text() else {
            continue;
        };
        let Some((_, range)) = text.rsplit_once('!') else {
            continue;
        };
        let Some((start, end)) = range.split_once(':') else {
            continue;
        };
        let parse = |reference: &str| -> Option<(usize, usize)> {
            let cleaned: String = reference.chars().filter(|c| *c != '$').collect();
            parse_cell_ref(&cleaned)
        };
        if let (Some((c1, r1)), Some((c2, r2))) = (parse(start), parse(end)) {
            print_areas.insert(
                sheet_index,
                (r1.min(r2), r1.max(r2), c1.min(c2), c1.max(c2)),
            );
        }
    }

    let mut pages: Vec<Page> = Vec::new();
    let mut annotations: Vec<Annotation> = Vec::new();
    if let Some(styles_xml) = preserved_styles_xml {
        annotations.push(Annotation {
            page: 0,
            kind: AnnotationKind::Other,
            rect: Rect::default(),
            contents: styles_xml,
            alt: Some(meta::STYLES_ALT.to_owned()),
            block: None,
            resource: None,
        });
    }

    // External workbook references use cached values from xl/externalLinks/*.
    let external_sheets = load_external_sheets(&mut archive, &archive_names);
    let external_link_parts = load_external_link_parts(&mut archive, &archive_names);
    if !external_link_parts.is_empty() {
        annotations.push(Annotation {
            page: 0,
            kind: AnnotationKind::Other,
            rect: Rect::default(),
            contents: external_link_parts.to_json(),
            alt: Some(meta::EXTERNAL_LINKS_ALT.to_owned()),
            block: None,
            resource: None,
        });
    }

    // Cross-sheet formula evaluation needs the raw values and formulas of
    // the sheets it references. Scan each sheet XML once without retaining
    // all parts, then pre-scan only the referenced sheets (transitively) and
    // drop each XML after use to keep multi-sheet memory bounded.
    let mut workbook_sheets: BTreeMap<String, formula::SheetData> = BTreeMap::new();
    if sheet_names.len() > 1 {
        let mut needed = vec![false; sheet_names.len()];
        let mut any_cross = false;
        let mut scan_all = false;
        let mut per_sheet_refs: Vec<Vec<usize>> = Vec::with_capacity(sheet_names.len());
        for sheet_path in &sheet_paths {
            let Ok(xml) = read_part(&mut archive, sheet_path) else {
                per_sheet_refs.push(Vec::new());
                continue;
            };
            match formula_sheet_references(&xml, &sheet_names) {
                Some(refs) => {
                    if !refs.is_empty() {
                        any_cross = true;
                        for referenced in &refs {
                            needed[*referenced] = true;
                        }
                    }
                    per_sheet_refs.push(refs);
                }
                None => {
                    any_cross = true;
                    scan_all = true;
                    per_sheet_refs.push(Vec::new());
                }
            }
        }
        if scan_all {
            needed.fill(true);
        } else if any_cross {
            loop {
                let mut changed = false;
                for (index, refs) in per_sheet_refs.iter().enumerate() {
                    if !needed[index] {
                        continue;
                    }
                    for referenced in refs {
                        if !needed[*referenced] {
                            needed[*referenced] = true;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        for (sheet_index, is_needed) in needed.iter().enumerate() {
            if !*is_needed {
                continue;
            }
            let Some(sheet_name) = sheet_names.get(sheet_index) else {
                continue;
            };
            let Some(sheet_path) = sheet_paths.get(sheet_index) else {
                continue;
            };
            let Ok(xml) = read_part(&mut archive, sheet_path) else {
                continue;
            };
            if let Some(data) = collect_sheet_raw_data(&xml, &shared_strings) {
                workbook_sheets.insert(sheet_name.to_ascii_uppercase(), data);
            }
        }
    }
    for (key, data) in external_sheets {
        workbook_sheets.insert(key, data);
    }

    for (sheet_index, sheet_name) in sheet_names.iter().enumerate() {
        // Find the sheet's part path via workbook.xml relationships.
        let Some(sheet_path) = sheet_paths.get(sheet_index).cloned() else {
            continue;
        };
        let sheet_xml = match read_part(&mut archive, &sheet_path) {
            Ok(xml) => xml,
            Err(_) => continue,
        };
        if sheet_path.starts_with("xl/chartsheets/") {
            processed_chartsheets.insert(sheet_path.clone());
            let (base_dir, file_name) = sheet_path
                .rsplit_once('/')
                .unwrap_or(("xl/chartsheets", sheet_path.as_str()));
            let rels_path = format!("{base_dir}/_rels/{file_name}.rels");
            let rels = read_part(&mut archive, &rels_path)
                .ok()
                .map(|xml| parse_relationships(&xml, base_dir))
                .unwrap_or_default();
            let mut chart_path = rels
                .values()
                .find(|target| target.contains("charts/chart"))
                .cloned();
            if chart_path.is_none()
                && let Some(drawing_path) = rels
                    .values()
                    .find(|target| target.contains("drawings/"))
                    .cloned()
            {
                let (drawing_dir, drawing_file) = drawing_path
                    .rsplit_once('/')
                    .unwrap_or(("xl/drawings", drawing_path.as_str()));
                let drawing_rels_path = format!("{drawing_dir}/_rels/{drawing_file}.rels");
                if let Ok(drawing_rels_xml) = read_part(&mut archive, &drawing_rels_path) {
                    let drawing_rels = parse_relationships(&drawing_rels_xml, drawing_dir);
                    chart_path = drawing_rels
                        .values()
                        .find(|target| target.contains("charts/chart"))
                        .cloned();
                }
            }
            let chart_xml = chart_path.as_deref().and_then(|path| {
                let mut xml = String::new();
                archive.by_name(path).ok()?.read_to_string(&mut xml).ok()?;
                Some(xml)
            });
            let placeholder = chart_xml.as_deref().and_then(chart_placeholder_text);
            let title = format!("Sheet: {sheet_name}");
            let mut blocks = vec![Block {
                bbox: Rect::new(72.0, 72.0, 500.0, 14.0),
                kind: BlockKind::Text(title.clone()),
                lines: vec![Line {
                    bbox: Rect::new(72.0, 72.0, 500.0, 14.0),
                    baseline: 83.0,
                    glyphs: Vec::new(),
                    text: title,
                    style: Style::default(),
                }],
                reading_order: 0,
            }];
            if let Some(text) = placeholder {
                let chart_image = chart_xml
                    .as_deref()
                    .and_then(parse_chart_data)
                    .and_then(|data| chart_png(&data));
                let mut reading_order = 1u32;
                if let Some(data) = chart_image {
                    let resource_name =
                        format!("chart:{}", chart_path.as_deref().unwrap_or("chart"));
                    media_images.insert(resource_name.clone(), data);
                    let resource = ResourceRef {
                        kind: ResourceKind::Image,
                        name: resource_name,
                        ..Default::default()
                    };
                    resources.push(resource.clone());
                    let bbox = Rect::new(72.0, 96.0, 500.0, 240.0);
                    blocks.push(Block {
                        bbox,
                        kind: BlockKind::Image {
                            resource: Some(resource),
                            alt: Some(text.clone()),
                        },
                        lines: Vec::new(),
                        reading_order,
                    });
                    reading_order += 1;
                }
                let bbox = Rect::new(72.0, 344.0, 500.0, 14.0);
                blocks.push(Block {
                    bbox,
                    kind: BlockKind::Text(text.clone()),
                    lines: vec![Line {
                        bbox,
                        baseline: 356.0,
                        glyphs: Vec::new(),
                        text,
                        style: Style::default(),
                    }],
                    reading_order,
                });
                losses.record(
                    "xlsx_chart_placeholder",
                    chart_path,
                    "XLSX chart sheet is rendered as an image with a text summary",
                );
            } else {
                losses.record(
                    "xlsx_chart_omitted",
                    Some(sheet_path.clone()),
                    "XLSX chart sheet is not converted to IR yet",
                );
            }
            pages.push(Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: (0..2).collect(),
            });
            continue;
        }
        let table_ids: Vec<String> = find_element_fragments(&sheet_xml, "tablePart")
            .into_iter()
            .filter_map(|fragment| fragment_attribute(fragment, "id"))
            .collect();
        let sheet_tables = load_sheet_tables(&mut archive, &sheet_path, &table_ids);
        let drawing_path = find_element_fragments(&sheet_xml, "drawing")
            .into_iter()
            .next()
            .and_then(|fragment| fragment_attribute(fragment, "id"))
            .and_then(|rid| {
                let (dir, file) = sheet_path.rsplit_once('/')?;
                let rels_path = format!("{dir}/_rels/{file}.rels");
                let rels_xml = read_part(&mut archive, &rels_path).ok()?;
                let rels = parse_relationships(&rels_xml, dir);
                rels.get(&rid).cloned()
            });
        let conditional_formats: Vec<String> =
            find_element_fragments(&sheet_xml, "conditionalFormatting")
                .into_iter()
                .map(str::to_owned)
                .collect();
        let data_validations: Vec<String> = find_element_fragments(&sheet_xml, "dataValidations")
            .into_iter()
            .map(str::to_owned)
            .collect();
        let auto_filter = find_element_fragments(&sheet_xml, "autoFilter")
            .into_iter()
            .next()
            .map(str::to_owned);
        let freeze = find_element_fragments(&sheet_xml, "pane")
            .into_iter()
            .next()
            .and_then(|fragment| Document::parse(fragment).ok())
            .map(|document| {
                document
                    .root_element()
                    .attributes()
                    .map(|attribute| (attribute.name().to_owned(), attribute.value().to_owned()))
                    .collect::<Vec<_>>()
            });

        // Parse column widths.
        let mut col_widths: BTreeMap<usize, f64> = BTreeMap::new();
        for cols_fragment in find_element_fragments(&sheet_xml, "cols") {
            let Ok(cols_doc) = Document::parse(cols_fragment) else {
                continue;
            };
            for col in cols_doc
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "col")
            {
                let min = col
                    .attribute("min")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1);
                let max = col
                    .attribute("max")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(min);
                let width = col
                    .attribute("width")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(8.43);
                for c in min..=max {
                    col_widths.insert(c - 1, width);
                }
            }
        }

        // Build grid: rows of cells.
        let mut grid: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut formulas: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut raw_numbers: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut shared_masters: BTreeMap<String, ((usize, usize), String)> = BTreeMap::new();
        let mut shared_dependents: Vec<((usize, usize), String)> = Vec::new();
        let mut cell_styles: BTreeMap<(usize, usize), (String, NumberFormat, Option<String>)> =
            BTreeMap::new();
        let mut cell_style_ids: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut row_heights: BTreeMap<usize, String> = BTreeMap::new();
        let mut has_array_formula = false;
        let mut external_formula_cells: Vec<((usize, usize), String)> = Vec::new();
        let mut has_rich_text_unsupported = false;
        let mut rich_cells: BTreeMap<(usize, usize), Vec<meta::RichRun>> = BTreeMap::new();
        let mut array_formula_refs: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let (hyperlinks, has_unresolved_hyperlink) =
            load_sheet_hyperlinks(&mut archive, &sheet_path, &sheet_xml);
        let mut max_row = 0;
        let mut max_col = 0;
        for row_fragment in find_element_fragments(&sheet_xml, "row") {
            let Ok(row_doc) = Document::parse(row_fragment) else {
                continue;
            };
            let row = row_doc.root_element();
            let r = row
                .attribute("r")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                - 1;
            max_row = max_row.max(r + 1);
            if let Some(height) = row.attribute("ht") {
                row_heights.insert(r, height.to_owned());
            }
            for cell in row
                .descendants()
                .filter(|node| node.is_element() && node.tag_name().name() == "c")
            {
                let ref_text = cell.attribute("r").unwrap_or("");
                let (col, row_idx) = match parse_cell_ref(ref_text) {
                    Some(v) => v,
                    None => continue,
                };
                max_col = max_col.max(col + 1);
                let cell_type = cell.attribute("t").unwrap_or("n");
                let style_attr = cell.attribute("s").and_then(|v| v.parse::<usize>().ok());
                let style_index = style_attr.unwrap_or(0);
                if let Some(style_id) = style_attr {
                    cell_style_ids.insert((row_idx, col), style_id);
                }
                if let Some(formula_node) = cell
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "f")
                {
                    if formula_node.attribute("t") == Some("array") {
                        has_array_formula = true;
                        let array_ref = formula_node
                            .attribute("ref")
                            .map(str::to_owned)
                            .unwrap_or_else(|| cell_reference(row_idx, col));
                        array_formula_refs.insert((row_idx, col), array_ref);
                    }
                    let shared = formula_node.attribute("t") == Some("shared");
                    let formula_text = formula_node
                        .text()
                        .map(str::trim)
                        .filter(|text| !text.is_empty());
                    if let Some(formula_text) = formula_text {
                        if formula_text.contains('[')
                            && formula_text.contains(']')
                            && formula_text.contains('!')
                        {
                            external_formula_cells.push(((row_idx, col), formula_text.to_owned()));
                        }
                        if shared && let Some(si) = formula_node.attribute("si") {
                            shared_masters
                                .insert(si.to_owned(), ((row_idx, col), formula_text.to_owned()));
                        }
                        formulas.insert((row_idx, col), formula_text.to_owned());
                    } else if shared && let Some(si) = formula_node.attribute("si") {
                        shared_dependents.push(((row_idx, col), si.to_owned()));
                    }
                }
                let raw_value_text = cell
                    .descendants()
                    .find(|node| node.is_element() && node.tag_name().name() == "v")
                    .and_then(|node| node.text())
                    .unwrap_or("");
                if let Some(style) = style_formats.get(style_index)
                    && style.code != "General"
                {
                    let raw_numeric = if (cell_type == "n" || cell_type.is_empty())
                        && raw_value_text.trim().parse::<f64>().is_ok()
                    {
                        Some(raw_value_text.trim().to_owned())
                    } else {
                        None
                    };
                    cell_styles.insert(
                        (row_idx, col),
                        (style.code.clone(), style.parsed, raw_numeric),
                    );
                }
                let value = match cell_type {
                    "inlineStr" => {
                        let container = cell
                            .children()
                            .find(|node| node.is_element() && node.tag_name().name() == "is")
                            .unwrap_or(cell);
                        let (runs, unsupported) = parse_rich_runs(container, &theme_colors);
                        if unsupported {
                            has_rich_text_unsupported = true;
                        }
                        if let Some(runs) = runs {
                            let text = runs.iter().map(|run| run.text.as_str()).collect::<String>();
                            rich_cells.insert((row_idx, col), runs);
                            text
                        } else {
                            cell.descendants()
                                .filter(|node| node.is_element() && node.tag_name().name() == "t")
                                .filter_map(|node| node.text())
                                .collect::<String>()
                        }
                    }
                    "str" => {
                        let collected = cell
                            .descendants()
                            .filter(|node| node.is_element() && node.tag_name().name() == "t")
                            .filter_map(|node| node.text())
                            .collect::<String>();
                        if collected.is_empty() {
                            raw_value_text.to_owned()
                        } else {
                            collected
                        }
                    }
                    "s" => {
                        let index = cell
                            .descendants()
                            .find(|node| node.is_element() && node.tag_name().name() == "v")
                            .and_then(|node| node.text())
                            .and_then(|index| index.trim().parse::<usize>().ok());
                        if let Some(index) = index {
                            if let Some(Some(runs)) = shared_rich_runs.get(index) {
                                rich_cells.insert((row_idx, col), runs.clone());
                            }
                            shared_strings.get(index).cloned().unwrap_or_default()
                        } else {
                            String::new()
                        }
                    }
                    _ => {
                        let raw = raw_value_text.to_owned();
                        let is_numeric = cell_type == "n" || cell_type.is_empty();
                        if is_numeric && raw.trim().parse::<f64>().is_ok() {
                            raw_numbers.insert((row_idx, col), raw.trim().to_owned());
                        }
                        if is_numeric
                            && let Some(fmt) = style_formats.get(style_index)
                            && !raw.trim().is_empty()
                        {
                            format_number(&raw, &fmt.parsed)
                        } else {
                            raw
                        }
                    }
                };
                grid.insert((row_idx, col), value);
            }
        }

        let mut conditional_overrides: BTreeMap<(usize, usize), style::DxfStyle> = BTreeMap::new();
        let mut conditional_loss = false;
        let mut data_bar_approximated = false;
        for formatting_xml in &conditional_formats {
            let Ok(formatting_doc) = Document::parse(formatting_xml) else {
                continue;
            };
            let formatting = formatting_doc.root_element();
            let cells = parse_sqref_cells(formatting.attribute("sqref").unwrap_or(""));
            for rule in formatting
                .children()
                .filter(|node| node.is_element() && node.tag_name().name() == "cfRule")
            {
                let rule_type = rule.attribute("type").unwrap_or("");
                if matches!(rule_type, "colorScale" | "dataBar") {
                    let container = rule.children().find(|node| {
                        node.is_element()
                            && node.tag_name().name()
                                == if rule_type == "colorScale" {
                                    "colorScale"
                                } else {
                                    "dataBar"
                                }
                    });
                    let Some(container) = container else {
                        conditional_loss = true;
                        continue;
                    };
                    let cfvos: Vec<(String, Option<f64>)> = container
                        .children()
                        .filter(|node| node.is_element() && node.tag_name().name() == "cfvo")
                        .map(parse_cfvo)
                        .collect();
                    let colors: Vec<[u8; 3]> = container
                        .children()
                        .filter(|node| node.is_element() && node.tag_name().name() == "color")
                        .filter_map(|node| style::resolve_color_node(node, &theme_colors))
                        .collect();
                    let numeric: Vec<((usize, usize), f64)> = cells
                        .iter()
                        .filter_map(|pos| {
                            raw_numbers
                                .get(pos)
                                .or_else(|| grid.get(pos))
                                .and_then(|value| value.trim().parse::<f64>().ok())
                                .map(|value| (*pos, value))
                        })
                        .collect();
                    if numeric.is_empty() {
                        continue;
                    }
                    let min = numeric
                        .iter()
                        .map(|(_, value)| *value)
                        .fold(f64::INFINITY, f64::min);
                    let max = numeric
                        .iter()
                        .map(|(_, value)| *value)
                        .fold(f64::NEG_INFINITY, f64::max);
                    if rule_type == "colorScale" {
                        if cfvos.len() < 2 || colors.len() < 2 {
                            conditional_loss = true;
                            continue;
                        }
                        let thresholds: Vec<f64> = cfvos
                            .iter()
                            .map(|(kind, value)| cf_threshold(kind, *value, min, max))
                            .collect();
                        for (pos, value) in numeric {
                            let color = color_for_scale(value, &thresholds, &colors);
                            conditional_overrides.entry(pos).or_default().fill = Some(color);
                        }
                    } else {
                        let color = colors.first().copied().unwrap_or([99, 142, 198]);
                        for (pos, _) in numeric {
                            conditional_overrides.entry(pos).or_default().fill = Some(color);
                        }
                        data_bar_approximated = true;
                    }
                    continue;
                }
                if rule_type == "iconSet" {
                    conditional_loss = true;
                    continue;
                }
                let Some(dxf_id) = rule
                    .attribute("dxfId")
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    conditional_loss = true;
                    continue;
                };
                let Some(dxf) = style_table.dxfs.get(dxf_id) else {
                    conditional_loss = true;
                    continue;
                };
                if rule_type == "cellIs" {
                    let operator = rule.attribute("operator").unwrap_or("equal");
                    let formula = rule
                        .children()
                        .find(|node| node.is_element() && node.tag_name().name() == "formula")
                        .and_then(|node| node.text())
                        .unwrap_or("")
                        .trim();
                    for (row, col) in &cells {
                        let value = raw_numbers
                            .get(&(*row, *col))
                            .or_else(|| grid.get(&(*row, *col)))
                            .cloned()
                            .unwrap_or_default();
                        if cell_matches_condition(&value, operator, formula) == Some(true) {
                            conditional_overrides.insert((*row, *col), dxf.clone());
                        }
                    }
                } else if matches!(
                    rule_type,
                    "containsText" | "notContainsText" | "beginsWith" | "endsWith"
                ) {
                    let needle = rule.attribute("text").unwrap_or("").to_lowercase();
                    for (row, col) in &cells {
                        let value = grid
                            .get(&(*row, *col))
                            .cloned()
                            .unwrap_or_default()
                            .to_lowercase();
                        let matched = match rule_type {
                            "containsText" => value.contains(&needle),
                            "notContainsText" => !value.contains(&needle),
                            "beginsWith" => value.starts_with(&needle),
                            _ => value.ends_with(&needle),
                        };
                        if matched {
                            conditional_overrides.insert((*row, *col), dxf.clone());
                        }
                    }
                } else {
                    conditional_loss = true;
                }
            }
        }
        if data_bar_approximated {
            losses.record(
                "xlsx_conditional_format_approximated",
                Some(sheet_path.clone()),
                "XLSX data bars are approximated as solid cell fills in flow formats",
            );
        }
        if conditional_loss {
            losses.record(
                "xlsx_conditional_format_omitted",
                Some(sheet_path.clone()),
                "XLSX conditional formatting rule type/dxf is not supported and was omitted",
            );
        }

        for (pos, si) in shared_dependents {
            if let Some((master_pos, master_formula)) = shared_masters.get(&si) {
                let row_delta = pos.0 as isize - master_pos.0 as isize;
                let col_delta = pos.1 as isize - master_pos.1 as isize;
                let expanded = shift_formula(master_formula, row_delta, col_delta);
                formulas.insert(pos, expanded);
            }
        }
        if has_array_formula {
            let refs: Vec<&str> = array_formula_refs.values().map(String::as_str).collect();
            losses.record(
                "xlsx_array_formula_approximated",
                Some(sheet_path.clone()),
                format!(
                    "XLSX array formulas ({}) are evaluated with cell-level spill results",
                    refs.join(", ")
                ),
            );
        }
        for (pos, formula_text) in &external_formula_cells {
            let books = external_books_in_formula(formula_text);
            let cached = !books.is_empty()
                && books.iter().all(|book| {
                    let prefix = format!("{}!", book.to_ascii_uppercase());
                    workbook_sheets.keys().any(|key| key.starts_with(&prefix))
                });
            if cached {
                losses.record(
                    "xlsx_external_reference_cached",
                    Some(sheet_path.clone()),
                    format!(
                        "XLSX external workbook reference at {} uses cached xl/externalLinks values",
                        cell_reference(pos.0, pos.1)
                    ),
                );
            } else {
                losses.record(
                    "xlsx_external_reference_omitted",
                    Some(sheet_path.clone()),
                    format!(
                        "XLSX external workbook reference at {} is evaluated as #REF!",
                        cell_reference(pos.0, pos.1)
                    ),
                );
            }
        }
        if has_rich_text_unsupported {
            losses.record(
                "xlsx_rich_text_omitted",
                Some(sheet_path.clone()),
                "XLSX inline rich text font family is not rendered in PDF flow output",
            );
        }
        if has_unresolved_hyperlink {
            losses.record(
                "xlsx_hyperlink_omitted",
                Some(sheet_path.clone()),
                "XLSX hyperlink without an external target is not converted to a PDF link",
            );
        }

        // Parse merged cells into ranges before formula evaluation so dynamic
        // array spill conflicts can detect merged targets.
        let mut merged_ranges: Vec<(usize, usize, usize, usize)> = Vec::new();
        for merge_fragment in find_element_fragments(&sheet_xml, "mergeCell") {
            let Some(ref_text) = fragment_attribute(merge_fragment, "ref") else {
                continue;
            };
            let mut parts = ref_text.split(':');
            let start_ref = parts.next().unwrap_or("");
            let end_ref = parts.next().unwrap_or(start_ref);
            if let (Some((start_col, start_row)), Some((end_col, end_row))) =
                (parse_cell_ref(start_ref), parse_cell_ref(end_ref))
            {
                let (start_col, end_col) = (start_col.min(end_col), start_col.max(end_col));
                let (start_row, end_row) = (start_row.min(end_row), start_row.max(end_row));
                max_row = max_row.max(end_row + 1);
                max_col = max_col.max(end_col + 1);
                merged_ranges.push((start_row, end_row, start_col, end_col));
            }
        }
        // Evaluate formula cells; both numeric and text/error results are kept,
        // and raw numeric values feed formulas even when display formatting
        // (thousands separators/percent) changes the grid text.
        let mut eval_formulas = formulas.clone();
        if !sheet_tables.is_empty() {
            for text in eval_formulas.values_mut() {
                *text = rewrite_structured_refs(text, &sheet_tables);
            }
        }
        let mut evaluated_raw: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut dynamic_spill_refs: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let mut spill_conflicts: BTreeMap<(usize, usize), String> = BTreeMap::new();
        if !formulas.is_empty() {
            let mut formula_values = grid.clone();
            for (pos, raw) in &raw_numbers {
                formula_values.insert(*pos, raw.clone());
            }
            let mut spilled_values: BTreeMap<(usize, usize), String> = BTreeMap::new();
            let mut spilled_top_lefts: BTreeMap<(usize, usize), String> = BTreeMap::new();
            // Pass 1: evaluate array formulas and dynamic array spills.
            for (pos, formula_text) in &eval_formulas {
                let result = {
                    let context = formula::Context {
                        values: &formula_values,
                        formulas: &eval_formulas,
                        sheets: if workbook_sheets.is_empty() {
                            None
                        } else {
                            Some(&workbook_sheets)
                        },
                        sheet_order: Some(sheet_order.as_slice()),
                        sheet: Some(sheet_name.as_str()),
                        date_1904,
                    };
                    formula::evaluate_array_result(formula_text, &context)
                };
                let Ok(result) = result else {
                    continue;
                };
                if let Some(array_ref) = array_formula_refs.get(pos) {
                    let Some((r0, c0, r1, c1)) = parse_range_bounds(array_ref) else {
                        continue;
                    };
                    let rows = r1 - r0 + 1;
                    let cols = c1 - c0 + 1;
                    let cells = rows.saturating_mul(cols);
                    if cells <= 1 || result.values.len() < cells {
                        continue;
                    }
                    for (offset, value) in result.values.into_iter().take(cells).enumerate() {
                        let row = r0 + offset / cols;
                        let col = c0 + offset % cols;
                        let raw = value.to_cell_string();
                        if (row, col) == *pos {
                            spilled_top_lefts.insert(*pos, raw.clone());
                        }
                        spilled_values.insert((row, col), raw);
                    }
                    continue;
                }
                if result.values.len() <= 1 {
                    continue;
                }
                let rows = result.rows.max(1);
                let cols = result.cols.max(1);
                let r0 = pos.0;
                let c0 = pos.1;
                let r1 = r0 + rows - 1;
                let c1 = c0 + cols - 1;
                let mut conflict = r1 >= 1_048_576 || c1 >= 16_384;
                if !conflict {
                    for &(mr0, mr1, mc0, mc1) in &merged_ranges {
                        if r0 <= mr1 && r1 >= mr0 && c0 <= mc1 && c1 >= mc0 {
                            conflict = true;
                            break;
                        }
                    }
                }
                if !conflict {
                    'cells: for row in r0..=r1 {
                        for col in c0..=c1 {
                            if (row, col) == *pos {
                                continue;
                            }
                            if eval_formulas.contains_key(&(row, col))
                                || spilled_values.contains_key(&(row, col))
                                || grid.get(&(row, col)).is_some_and(|value| !value.is_empty())
                            {
                                conflict = true;
                                break 'cells;
                            }
                        }
                    }
                }
                if conflict {
                    spill_conflicts.insert(
                        *pos,
                        format!("{}:{}", cell_reference(r0, c0), cell_reference(r1, c1)),
                    );
                    continue;
                }
                let array_ref = format!("{}:{}", cell_reference(r0, c0), cell_reference(r1, c1));
                dynamic_spill_refs.insert(*pos, array_ref);
                for (offset, value) in result.values.into_iter().enumerate() {
                    let row = r0 + offset / cols;
                    let col = c0 + offset % cols;
                    let raw = value.to_cell_string();
                    if (row, col) == *pos {
                        spilled_top_lefts.insert(*pos, raw.clone());
                    }
                    spilled_values.insert((row, col), raw);
                }
            }
            for (pos, raw) in &spilled_values {
                formula_values.insert(*pos, raw.clone());
            }
            for pos in spill_conflicts.keys() {
                formula_values.insert(*pos, "#SPILL!".to_owned());
                evaluated_raw.insert(*pos, "#SPILL!".to_owned());
            }
            for (pos, array_ref) in &dynamic_spill_refs {
                losses.record(
                    "xlsx_dynamic_array_spilled",
                    Some(sheet_path.clone()),
                    format!(
                        "XLSX dynamic array formula at {} spilled to {}",
                        cell_reference(pos.0, pos.1),
                        array_ref
                    ),
                );
            }
            for (pos, range) in &spill_conflicts {
                losses.record(
                    "xlsx_spill_conflict",
                    Some(sheet_path.clone()),
                    format!(
                        "XLSX dynamic array formula at {} conflicts in {} and was replaced by #SPILL!",
                        cell_reference(pos.0, pos.1),
                        range
                    ),
                );
            }
            for (pos, formula_text) in &formulas {
                if formula::text_uses_color_format(formula_text) {
                    losses.record(
                        "xlsx_text_format_color_omitted",
                        Some(sheet_path.clone()),
                        format!(
                            "XLSX TEXT format color token at {} is not rendered in flow formats",
                            cell_reference(pos.0, pos.1)
                        ),
                    );
                }
            }
            let context = formula::Context {
                values: &formula_values,
                formulas: &eval_formulas,
                sheets: if workbook_sheets.is_empty() {
                    None
                } else {
                    Some(&workbook_sheets)
                },
                sheet_order: Some(sheet_order.as_slice()),
                sheet: Some(sheet_name.as_str()),
                date_1904,
            };
            let mut evaluated: Vec<((usize, usize), String)> = Vec::new();
            for (pos, formula_text) in &eval_formulas {
                if let Some(raw) = spilled_top_lefts.get(pos) {
                    evaluated_raw.insert(*pos, raw.clone());
                    let display = cell_styles
                        .get(pos)
                        .map(|(_, parsed, _)| {
                            if raw.trim().parse::<f64>().is_ok() {
                                format_number(raw, parsed)
                            } else {
                                raw.clone()
                            }
                        })
                        .unwrap_or_else(|| raw.clone());
                    evaluated.push((*pos, display));
                    continue;
                }
                if spill_conflicts.contains_key(pos) {
                    let raw = "#SPILL!".to_owned();
                    evaluated_raw.insert(*pos, raw.clone());
                    evaluated.push((*pos, raw));
                    continue;
                }
                match formula::evaluate_array_result(formula_text, &context) {
                    Ok(result) => {
                        let value = result
                            .values
                            .into_iter()
                            .next()
                            .unwrap_or(formula::Value::Number(0.0));
                        let raw = value.to_cell_string();
                        evaluated_raw.insert(*pos, raw.clone());
                        let display = cell_styles
                            .get(pos)
                            .map(|(_, parsed, _)| {
                                if raw.trim().parse::<f64>().is_ok() {
                                    format_number(&raw, parsed)
                                } else {
                                    raw.clone()
                                }
                            })
                            .unwrap_or_else(|| raw.clone());
                        evaluated.push((*pos, display));
                    }
                    Err(formula::FormulaError::Circular) => {
                        if grid.get(pos).is_none_or(|cached| cached.is_empty()) {
                            evaluated.push((*pos, "#REF!".to_owned()));
                        }
                    }
                    Err(_) => {
                        if grid.get(pos).is_none_or(|cached| cached.is_empty()) {
                            evaluated.push((*pos, "#VALUE!".to_owned()));
                        }
                    }
                }
            }
            for ((row, col), raw) in &spilled_values {
                if spilled_top_lefts.contains_key(&(*row, *col)) {
                    continue;
                }
                let display = cell_styles
                    .get(&(*row, *col))
                    .map(|(_, parsed, _)| {
                        if raw.trim().parse::<f64>().is_ok() {
                            format_number(raw, parsed)
                        } else {
                            raw.clone()
                        }
                    })
                    .unwrap_or_else(|| raw.clone());
                grid.insert((*row, *col), display);
            }
            for (pos, value) in evaluated {
                grid.insert(pos, value);
            }
            for (row, col) in spilled_values.keys() {
                max_row = max_row.max(row + 1);
                max_col = max_col.max(col + 1);
            }
        }

        let mut meta_cells: BTreeMap<(usize, usize), meta::CellMeta> = BTreeMap::new();
        for (pos, (code, _, raw_numeric)) in &cell_styles {
            let entry = meta_cells.entry(*pos).or_default();
            entry.format = Some(code.clone());
            if let Some(raw) = raw_numeric {
                entry.raw = Some(raw.clone());
            }
        }
        for (pos, formula) in &formulas {
            let entry = meta_cells.entry(*pos).or_default();
            entry.formula = Some(formula.clone());
            if let Some(array_ref) = array_formula_refs
                .get(pos)
                .or_else(|| dynamic_spill_refs.get(pos))
            {
                entry.array = Some(array_ref.clone());
            }
            if let Some(raw) = evaluated_raw.get(pos) {
                entry.raw = Some(raw.clone());
            } else if entry.raw.is_none() {
                entry.raw = raw_numbers
                    .get(pos)
                    .cloned()
                    .or_else(|| grid.get(pos).cloned())
                    .filter(|value| !value.is_empty());
            }
        }
        for (pos, style_id) in &cell_style_ids {
            meta_cells.entry(*pos).or_default().style_id = Some(*style_id);
        }
        for (pos, runs) in &rich_cells {
            meta_cells.entry(*pos).or_default().rich = Some(serde_json::Value::Array(
                runs.iter().map(meta::RichRun::to_json).collect(),
            ));
        }

        let mut cell_spans = vec![1usize; max_row.saturating_mul(max_col)];
        for &(r0, r1, c0, c1) in &merged_ranges {
            for r in r0..=r1 {
                for c in c0..=c1 {
                    let index = r * max_col + c;
                    if index < cell_spans.len() {
                        cell_spans[index] = if r == r0 && c == c0 {
                            (r1 - r0 + 1).max(1)
                        } else {
                            0
                        };
                    }
                }
            }
        }

        // Pagination: explicit `<rowBreaks>` plus a default of 40 rows per page.
        let mut breaks: Vec<usize> = find_element_fragments(&sheet_xml, "brk")
            .into_iter()
            .filter_map(|fragment| fragment_attribute(fragment, "id"))
            .filter_map(|id| id.parse::<usize>().ok())
            .collect();
        breaks.sort_unstable();
        let sheet_meta = meta::SheetMeta {
            freeze,
            row_breaks: breaks.clone(),
            row_heights: row_heights.clone(),
            cells: meta_cells,
            conditional_formats,
            data_validations,
            auto_filter,
        };
        let sheet_has_meta = !sheet_meta.is_empty();
        // The sheet XML is no longer needed; release it before building rows.
        drop(sheet_xml);

        // Flatten grid into text table rows, clipped to the print area.
        // Values are moved out of the grid so large sheets do not keep two
        // full copies alive at once.
        let mut table_rows: Vec<Vec<String>> = Vec::new();
        let mut row_origins: Vec<usize> = Vec::new();
        let (row_start, row_end, col_start, col_end) = print_areas.get(&sheet_index).map_or(
            (0, max_row.saturating_sub(1), 0, max_col.saturating_sub(1)),
            |range| {
                (
                    range.0.min(max_row.saturating_sub(1)),
                    range.1.min(max_row.saturating_sub(1)),
                    range.2.min(max_col.saturating_sub(1)),
                    range.3.min(max_col.saturating_sub(1)),
                )
            },
        );
        for r in row_start..=row_end {
            let mut row_cells = Vec::new();
            for c in col_start..=col_end {
                row_cells.push(grid.remove(&(r, c)).unwrap_or_default());
            }
            if !row_cells.is_empty()
                && (row_cells.iter().any(|c| !c.is_empty()) || !table_rows.is_empty())
            {
                table_rows.push(row_cells);
                row_origins.push(r);
            }
        }
        drop(grid);
        let rows_per_page = 40usize;
        let mut chunk_starts = vec![0usize];
        for (row_number, _) in table_rows.iter().enumerate() {
            let after_row = row_number + 1;
            if after_row < table_rows.len()
                && (breaks.contains(&after_row) || after_row % rows_per_page == 0)
            {
                chunk_starts.push(after_row);
            }
        }
        if table_rows.is_empty() {
            chunk_starts = vec![0];
        }
        let first_page_index = pages.len();
        for chunk_index in 0..chunk_starts.len() {
            let start = chunk_starts[chunk_index];
            let end = chunk_starts
                .get(chunk_index + 1)
                .copied()
                .unwrap_or(table_rows.len());
            let chunk_rows = if start >= end {
                &table_rows[0..0]
            } else {
                &table_rows[start..end]
            };
            let mut blocks: Vec<Block> = Vec::new();
            let mut reading_order = 0u32;
            let page_title = if chunk_starts.len() > 1 && chunk_index > 0 {
                format!("Sheet: {sheet_name} (page {})", chunk_index + 1)
            } else {
                format!("Sheet: {sheet_name}")
            };
            blocks.push(Block {
                bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 30.0, 500.0, 14.0),
                kind: BlockKind::Text(page_title.clone()),
                lines: vec![Line {
                    bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 30.0, 500.0, 14.0),
                    baseline: 72.0 + reading_order as f64 * 30.0 + 11.0,
                    glyphs: Vec::new(),
                    text: page_title.clone(),
                    style: Style::default(),
                }],
                reading_order,
            });
            reading_order += 1;
            let columns = table_rows.first().map_or(0, |row| row.len());
            let mut chunk_spans = Vec::with_capacity(chunk_rows.len() * columns);
            for origin in row_origins
                .get(start..end.min(row_origins.len()))
                .unwrap_or(&[])
            {
                for c in col_start..col_start + columns {
                    chunk_spans.push(cell_spans.get(origin * max_col + c).copied().unwrap_or(1));
                }
            }
            let table_block_index = reading_order;
            blocks.push(Block {
                bbox: Rect::new(
                    72.0,
                    72.0 + reading_order as f64 * 30.0,
                    500.0,
                    20.0 * chunk_rows.len().max(1) as f64,
                ),
                kind: BlockKind::Table {
                    rows: chunk_rows.len(),
                    columns,
                    row_spans: chunk_spans,
                    column_widths: if col_widths.is_empty() {
                        Vec::new()
                    } else {
                        (col_start..col_start + columns)
                            .map(|column| col_widths.get(&column).copied().unwrap_or(8.43))
                            .collect()
                    },
                },
                lines: Vec::new(),
                reading_order,
            });
            reading_order += 1;
            let mut style_rows: Vec<serde_json::Value> = Vec::with_capacity(chunk_rows.len());
            let mut has_cell_styles = false;
            for origin in row_origins
                .get(start..end.min(row_origins.len()))
                .unwrap_or(&[])
            {
                let origin = *origin;
                let mut row_styles = serde_json::Map::new();
                for column in 0..columns {
                    let original_column = col_start + column;
                    let style_id = cell_style_ids.get(&(origin, original_column));
                    let mut resolved = style_id.and_then(|id| style_table.styles.get(*id)).cloned();
                    if let Some(dxf) = conditional_overrides.get(&(origin, original_column)) {
                        let entry = resolved.get_or_insert_with(Default::default);
                        if let Some(fill) = dxf.fill {
                            entry.fill = Some(fill);
                        }
                        if let Some(color) = dxf.color {
                            entry.color = Some(color);
                        }
                        if dxf.bold {
                            entry.bold = true;
                        }
                        if dxf.italic {
                            entry.italic = true;
                        }
                    }
                    if let Some(link) = hyperlinks.get(&(origin, original_column)) {
                        let entry = resolved.get_or_insert_with(Default::default);
                        entry.link = Some(link.clone());
                    }
                    if let Some(resolved) = resolved
                        && resolved.is_visual()
                    {
                        row_styles.insert(column.to_string(), resolved.to_json());
                    }
                }
                if row_styles.is_empty() {
                    style_rows.push(serde_json::Value::Null);
                } else {
                    has_cell_styles = true;
                    style_rows.push(serde_json::Value::Object(row_styles));
                }
            }
            let mut chunk_row_heights = serde_json::Map::new();
            for (local_index, origin) in row_origins
                .get(start..end.min(row_origins.len()))
                .unwrap_or(&[])
                .iter()
                .enumerate()
            {
                if let Some(height) = row_heights.get(origin) {
                    chunk_row_heights.insert(local_index.to_string(), serde_json::json!(height));
                }
            }
            if has_cell_styles {
                let contents = if chunk_row_heights.is_empty() {
                    serde_json::json!({"rows": style_rows})
                } else {
                    serde_json::json!({"rows": style_rows, "row_heights": chunk_row_heights})
                };
                annotations.push(Annotation {
                    page: first_page_index + chunk_index,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: contents.to_string(),
                    alt: Some(format!("xlsx-cell-styles:{sheet_name}")),
                    block: Some(table_block_index),
                    resource: None,
                });
            }
            let mut rich_rows: Vec<serde_json::Value> = Vec::with_capacity(chunk_rows.len());
            let mut has_rich_rows = false;
            for origin in row_origins
                .get(start..end.min(row_origins.len()))
                .unwrap_or(&[])
            {
                let mut row_rich = serde_json::Map::new();
                for column in 0..columns {
                    let original_column = col_start + column;
                    if let Some(runs) = rich_cells.get(&(*origin, original_column)) {
                        row_rich.insert(
                            column.to_string(),
                            serde_json::Value::Array(
                                runs.iter().map(meta::RichRun::to_json).collect(),
                            ),
                        );
                    }
                }
                if row_rich.is_empty() {
                    rich_rows.push(serde_json::Value::Null);
                } else {
                    has_rich_rows = true;
                    rich_rows.push(serde_json::Value::Object(row_rich));
                }
            }
            if has_rich_rows {
                annotations.push(Annotation {
                    page: first_page_index + chunk_index,
                    kind: AnnotationKind::Other,
                    rect: Rect::default(),
                    contents: serde_json::json!({"rows": rich_rows}).to_string(),
                    alt: Some(format!("xlsx-rich-text:{sheet_name}")),
                    block: Some(table_block_index),
                    resource: None,
                });
            }
            for row in chunk_rows {
                let row_text = row.join("\t");
                blocks.push(Block {
                    bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 12.0, 500.0, 12.0),
                    kind: BlockKind::Text(row_text.clone()),
                    lines: vec![Line {
                        bbox: Rect::new(72.0, 72.0 + reading_order as f64 * 12.0, 500.0, 12.0),
                        baseline: 72.0 + reading_order as f64 * 12.0 + 10.0,
                        glyphs: Vec::new(),
                        text: row_text,
                        style: Style::default(),
                    }],
                    reading_order,
                });
                reading_order += 1;
            }
            pages.push(Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: (0..reading_order).collect(),
            });
        }
        if let Some(drawing_path) = drawing_path {
            processed_drawings.insert(drawing_path.clone());
            if let Ok(drawing_xml) = read_part(&mut archive, &drawing_path) {
                let (base_dir, file_name) = drawing_path
                    .rsplit_once('/')
                    .unwrap_or(("xl/drawings", drawing_path.as_str()));
                let rels_path = format!("{base_dir}/_rels/{file_name}.rels");
                let drawing_rels = read_part(&mut archive, &rels_path)
                    .ok()
                    .map(|xml| parse_relationships(&xml, base_dir))
                    .unwrap_or_default();
                let image_blocks = parse_drawing_images(
                    &drawing_path,
                    &drawing_xml,
                    &drawing_rels,
                    &col_widths,
                    &row_heights,
                    &mut archive,
                    &mut resources,
                    &mut media_images,
                    &mut losses,
                );
                if !image_blocks.is_empty()
                    && let Some(page) = pages.last_mut()
                {
                    let start = page.blocks.len() as u32;
                    for (offset, mut block) in image_blocks.into_iter().enumerate() {
                        block.reading_order = start + offset as u32;
                        page.blocks.push(block);
                    }
                    page.reading_order = (0..page.blocks.len() as u32).collect();
                }
            }
        }
        if sheet_has_meta {
            annotations.push(Annotation {
                page: first_page_index,
                kind: AnnotationKind::Other,
                rect: Rect::default(),
                contents: sheet_meta.to_json(),
                alt: Some(format!("{}{}", meta::META_PREFIX, sheet_name)),
                block: None,
                resource: None,
            });
        }
    }

    for name in &archive_names {
        if name.starts_with("xl/drawings/")
            && name.ends_with(".xml")
            && !processed_drawings.contains(name)
        {
            losses.record(
                "xlsx_drawing_omitted",
                Some(name.clone()),
                "XLSX drawing is not referenced by a worksheet or uses an unsupported anchor",
            );
        }
        if name.starts_with("xl/pivotTables/") && name.ends_with(".xml") {
            losses.record(
                "xlsx_pivot_omitted",
                Some(name.clone()),
                "XLSX pivot table is not converted to IR yet",
            );
        } else if name == "xl/vbaProject.bin" {
            losses.record(
                "xlsx_vba_omitted",
                Some(name.clone()),
                "XLSX VBA macros are not converted to IR",
            );
        } else if name.starts_with("xl/chartsheets/")
            && name.ends_with(".xml")
            && !processed_chartsheets.contains(name)
        {
            losses.record(
                "xlsx_chart_omitted",
                Some(name.clone()),
                "XLSX chart sheet is not converted to IR yet",
            );
        }
    }
    let has_drawings = archive_names
        .iter()
        .any(|name| name.starts_with("xl/drawings/"));
    if !has_drawings {
        for name in &archive_names {
            if name.starts_with("xl/media/") {
                losses.record(
                    "xlsx_image_omitted",
                    Some(name.clone()),
                    "XLSX media is not converted to IR yet",
                );
            }
        }
    }
    Ok((
        IrDocument {
            pages,
            resources,
            annotations,
            source_format: SourceFormat::Xlsx,
            losses,
        },
        media_images,
    ))
}

pub mod formula;
mod meta;
mod style;
pub mod write;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_xlsx() {
        let archive = xlsx_archive();
        let ir = xlsx_to_ir(&archive).expect("convert minimal xlsx");
        assert_eq!(ir.source_format, pagella_ir::source::SourceFormat::Xlsx);
        assert!(!ir.pages.is_empty());
    }

    #[test]
    fn scans_sheet_fragments_without_building_a_full_dom() {
        let xml = r#"<worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>2</v></c></row></sheetData><mergeCells count="2"><mergeCell ref="A1:B2"/><mergeCell ref="C1:D2"/></mergeCells><drawing r:id="rId1"/><tableParts count="1"><tablePart r:id="rId2"/></tableParts></worksheet>"#;
        let rows = find_element_fragments(xml, "row");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].contains("<v>1</v>"));
        let merges = find_element_fragments(xml, "mergeCell");
        assert_eq!(merges.len(), 2);
        assert_eq!(
            fragment_attribute(merges[1], "ref").as_deref(),
            Some("C1:D2")
        );
        let drawing = find_element_fragments(xml, "drawing");
        assert_eq!(
            fragment_attribute(drawing[0], "id").as_deref(),
            Some("rId1")
        );
        let table_part = find_element_fragments(xml, "tablePart");
        assert_eq!(
            fragment_attribute(table_part[0], "id").as_deref(),
            Some("rId2")
        );
    }

    fn xlsx_archive() -> Vec<u8> {
        // Minimal XLSX package with one sheet and one cell.
        let mut buf = Vec::new();
        {
            use std::io::Write as _;
            let mut cursor = std::io::Cursor::new(&mut buf);
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("[Content_Types].xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>",
            ).unwrap();
            zip.start_file("_rels/.rels", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>",
            ).unwrap();
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/></sheets></workbook>",
            ).unwrap();
            zip.start_file("xl/_rels/workbook.xml.rels", options)
                .unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>",
            ).unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                b"<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>Hello</t></is></c></row></sheetData></worksheet>",
            ).unwrap();
        }
        buf
    }
}

#[cfg(test)]
mod formula_tests {
    use super::*;

    fn xlsx_with_formula() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut cursor = std::io::Cursor::new(&mut buf);
            let mut zip = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/sharedStrings.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Widget</t></si></sst>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>2</v></c><c r="C1"><v>3</v></c><c r="D1"><f>SUM(B1:C1)</f><v>0</v></c><c r="E1"><f>B1*C1</f><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        buf
    }

    #[test]
    fn formatted_numbers_feed_formula_references() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/styles.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="0"/><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="2"/></cellXfs></styleSheet>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1"><v>2.5</v></c><c r="B1"><f>A1*2</f><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("formatted formula xlsx");
        let joined: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("2.50\t5"), "{joined}");
    }

    #[test]
    fn resolves_shared_strings_and_evaluates_formulas() {
        let ir = xlsx_to_ir(&xlsx_with_formula()).expect("convert");
        let texts: Vec<String> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        let joined = texts.join("\n");
        assert!(joined.contains("Widget"), "{joined}");
        assert!(joined.contains("5"), "SUM should be 5: {joined}");
        assert!(joined.contains("6"), "B1*C1 should be 6: {joined}");
    }

    #[test]
    fn evaluates_cross_sheet_wildcard_and_date_formulas() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Summary" sheetId="1"/><sheet name="Detail" sheetId="2"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>app</t></is></c><c r="B1"><f>Detail!A1+1</f><v>0</v></c><c r="C1"><f>SUM(Detail!A1:A3)</f><v>0</v></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>apricot</t></is></c><c r="B2"><f>COUNTIF(A1:A2,"ap*")</f><v>0</v></c><c r="C2"><f>1E3+1</f><v>0</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>banana</t></is></c><c r="B3"><f>DATE(2026,12,31)</f><v>0</v></c><c r="C3"><f>YEAR(B3)</f><v>0</v></c></row><row r="4"><c r="A4"><v>2</v></c><c r="B4"><v>10</v></c><c r="C4"><f>SUMPRODUCT(Detail!A1:A3,Detail!A1:A3)</f><v>0</v></c></row><row r="5"><c r="A5"><v>3</v></c><c r="B5"><v>20</v></c><c r="C5"><f>IFS(A4&gt;5,"big",A4&gt;1,"mid",TRUE,"small")</f><v>0</v></c></row><row r="6"><c r="A6"><v>7</v></c><c r="B6"><v>30</v></c><c r="C6"><f>XLOOKUP(7,Detail!A1:A3,Detail!A1:A3)</f><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet2.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>5</v></c></row><row r="2"><c r="A2"><v>7</v></c></row><row r="3"><c r="A3"><v>9</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("multi-sheet formula xlsx");
        let joined: String = ir
            .pages
            .iter()
            .flat_map(|page| page.blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("app\t6\t21"), "summary row 1: {joined}");
        assert!(
            joined.contains("apricot\t2\t1001"),
            "summary row 2: {joined}"
        );
        assert!(
            joined.contains("banana\t46387\t2026"),
            "summary row 3: {joined}"
        );
        assert!(joined.contains("2\t10\t155"), "summary row 4: {joined}");
        assert!(joined.contains("3\t20\tmid"), "summary row 5: {joined}");
        assert!(joined.contains("7\t30\t7"), "summary row 6: {joined}");
    }

    #[test]
    fn resolves_sheet_paths_from_workbook_relationships() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Second" sheetId="2" r:id="rIdB"/><sheet name="First" sheetId="1" r:id="rIdA"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/_rels/workbook.xml.rels", options)
                .unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdA" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rIdB" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>FirstCell</t></is></c><c r="B1"><f>Second!A1+1</f><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet2.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>41</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("reordered sheets xlsx");
        let pages: Vec<String> = ir
            .pages
            .iter()
            .map(|page| {
                page.blocks
                    .iter()
                    .filter_map(|block| match &block.kind {
                        BlockKind::Text(text) => Some(text.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
        assert!(pages[0].contains("Sheet: Second"), "{pages:?}");
        assert!(pages[0].contains("41"), "{pages:?}");
        assert!(pages[1].contains("Sheet: First"), "{pages:?}");
        assert!(pages[1].contains("FirstCell"), "{pages:?}");
        assert!(pages[1].contains("42"), "{pages:?}");
    }

    #[test]
    fn evaluates_array_text_3d_1904_and_external_formula_sheets() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><workbookPr date1904="1"/><sheets><sheet name="Sheet1" sheetId="1"/><sheet name="Sheet2" sheetId="2"/><sheet name="Sheet3" sheetId="3"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br###"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>TEXT(DATE(2026,12,31),"yyyy-mm-dd")</f><v>0</v></c><c r="C1"><f>SUM(Sheet1:Sheet3!A1)</f><v>0</v></c><c r="D1"><f>COUNTBLANK(E1:G1)</f><v>0</v></c></row><row r="2"><c r="A2"><f t="array" ref="A2">SUM({1,2,3})</f><v>0</v></c><c r="B2"><f>TEXT(1234.567,"#,##0.00")</f><v>0</v></c><c r="C2"><f>[Book1.xlsx]Sheet1!A1+1</f><v>0</v></c></row></sheetData></worksheet>"###,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet2.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>2</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet3.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>3</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("formula phase 3 xlsx");
        let sheet1_text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            sheet1_text.contains("1\t2026-12-31\t6\t3"),
            "sheet1 row1: {sheet1_text}"
        );
        assert!(
            sheet1_text.contains("6\t1,234.57\t#REF!"),
            "sheet1 row2: {sheet1_text}"
        );
        assert!(
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_array_formula_approximated"
                    && loss.path.as_deref() == Some("xl/worksheets/sheet1.xml")),
            "array formula loss: {:?}",
            ir.losses.records
        );
        assert!(
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_external_reference_omitted"
                    && loss.path.as_deref() == Some("xl/worksheets/sheet1.xml")),
            "external reference loss: {:?}",
            ir.losses.records
        );
    }
}

#[cfg(test)]
mod pagination_and_format_tests {
    use super::*;

    fn package(sheet_inner: &str, extra: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(sheet_inner.as_bytes()).unwrap();
            for (name, data) in extra {
                zip.start_file(*name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn paginates_long_sheets_and_respects_row_breaks() {
        let mut rows = String::new();
        for r in 1..=45 {
            rows.push_str(&format!(
                r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>Row{r}</t></is></c></row>"#
            ));
        }
        let sheet = format!(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#
        );
        let ir = xlsx_to_ir(&package(&sheet, &[])).expect("paged xlsx");
        assert!(
            ir.pages.len() >= 2,
            "expected multiple pages, got {}",
            ir.pages.len()
        );
        let first_text = format!("{:?}", ir.pages[0].blocks[0].kind);
        assert!(first_text.contains("Sheet: Sheet1"));
        let second_text = format!("{:?}", ir.pages[1].blocks[0].kind);
        assert!(second_text.contains("page 2"), "{second_text}");

        // Explicit row break after row 5.
        let mut rows = String::new();
        for r in 1..=12 {
            rows.push_str(&format!(
                r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>Row{r}</t></is></c></row>"#
            ));
        }
        let sheet = format!(
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData><rowBreaks count="1" manualBreakCount="1"><brk id="5" max="16383" man="1"/></rowBreaks></worksheet>"#
        );
        let ir = xlsx_to_ir(&package(&sheet, &[])).expect("break xlsx");
        assert_eq!(ir.pages.len(), 2, "explicit break should give 2 pages");
    }

    #[test]
    fn applies_number_formats_from_styles() {
        let styles = r##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0.00"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="2"/><xf numFmtId="10"/><xf numFmtId="164"/></cellXfs></styleSheet>"##;
        let sheet = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1"><v>1234.567</v></c><c r="B1" s="2"><v>0.5</v></c><c r="C1" s="3"><v>1234567.891</v></c><c r="D1" s="0"><v>42</v></c></row></sheetData></worksheet>"#;
        let ir = xlsx_to_ir(&package(sheet, &[("xl/styles.xml", styles)])).expect("styled xlsx");
        let texts: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(texts.contains("1234.57"), "{texts}");
        assert!(texts.contains("50.00%"), "{texts}");
        assert!(texts.contains("1,234,567.89"), "{texts}");
        assert!(texts.contains("42"), "{texts}");
    }
    #[test]
    fn clips_to_print_area_defined_name() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$B$2</definedName></definedNames></workbook>"#).unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>R1A</t></is></c><c r="B1" t="inlineStr"><is><t>R1B</t></is></c><c r="C1" t="inlineStr"><is><t>OUTSIDE-COL</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>R2A</t></is></c><c r="B2" t="inlineStr"><is><t>R2B</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>OUTSIDE-ROW</t></is></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("print area xlsx");
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(t) => Some(t.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(text.contains("R1A") && text.contains("R2B"), "{text}");
        assert!(
            !text.contains("OUTSIDE-ROW") && !text.contains("OUTSIDE-COL"),
            "{text}"
        );
    }
    #[test]
    fn records_merged_cell_row_spans() {
        let sheet = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>MergedHeader</t></is></c><c r="B1"/></row><row r="2"><c r="A2" t="inlineStr"><is><t>Row2</t></is></c><c r="B2" t="inlineStr"><is><t>B2</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Row3</t></is></c><c r="B3" t="inlineStr"><is><t>B3</t></is></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:B2"/></mergeCells></worksheet>"#;
        let ir = xlsx_to_ir(&package(sheet, &[])).expect("merged xlsx");
        let table = ir.pages[0]
            .blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::Table { row_spans, .. } => Some(row_spans.clone()),
                _ => None,
            })
            .expect("table block");
        assert_eq!(table, vec![2, 0, 0, 0, 1, 1]);
        let text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(
            text.contains("MergedHeader") && text.contains("B3"),
            "{text}"
        );
    }

    #[test]
    fn expands_shared_formulas_and_writes_error_cells() {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>3</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2</f><v>0</v></c><c r="C1"><f t="shared" ref="C1:C3" si="1">$A$1*2</f><v>0</v></c><c r="D1"><f>1/0</f><v>0</v></c><c r="E1"><f>IFERROR(1/0,"x")</f><v>0</v></c></row><row r="2"><c r="A2"><v>5</v></c><c r="B2"><f t="shared" si="0"/><v>0</v></c><c r="C2"><f t="shared" si="1"/><v>0</v></c></row><row r="3"><c r="A3"><v>7</v></c><c r="B3"><f t="shared" si="0"/><v>0</v></c><c r="C3"><f t="shared" si="1"/><v>0</v></c></row></sheetData></worksheet>"#,
            )
            .unwrap();
        }
        let ir = xlsx_to_ir(&buf).expect("shared formula xlsx");
        let joined: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("3\t6\t6\t#DIV/0!\tx"), "row 1: {joined}");
        assert!(joined.contains("5\t10\t6"), "row 2: {joined}");
        assert!(joined.contains("7\t14\t6"), "row 3: {joined}");
    }
}

#[cfg(test)]
mod write_roundtrip_tests {
    use super::*;

    fn styled_formula_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("xl/workbook.xml", options).unwrap();
            zip.write_all(
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
            )
            .unwrap();
            zip.start_file("xl/styles.xml", options).unwrap();
            zip.write_all(
                br##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="2"><numFmt numFmtId="164" formatCode="#,##0.00"/><numFmt numFmtId="165" formatCode="0.00%"/></numFmts><cellXfs count="3"><xf numFmtId="0"/><xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/></cellXfs></styleSheet>"##,
            )
            .unwrap();
            zip.start_file("xl/worksheets/sheet1.xml", options).unwrap();
            zip.write_all(
                br##"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="2" width="17.5"/></cols><sheetData><row r="1"><c r="A1" s="1"><v>1234.567</v></c><c r="B1" s="2"><v>0.125</v></c><c r="C1" s="2"><f>SUM(B1:B2)</f><v>0</v></c></row><row r="2" ht="24" customHeight="1"><c r="A2"><v>10</v></c><c r="B2" s="2"><v>0.25</v></c><c r="C2" s="2"><f>B1+B2</f><v>0</v></c></row><row r="3"><c r="A3"><v>30</v></c><c r="B3"><v>3</v></c><c r="C3"><f>A2+A3</f><v>0</v></c></row></sheetData><rowBreaks count="1" manualBreakCount="1"><brk id="2" max="16383" man="1"/></rowBreaks></worksheet>"##,
            )
            .unwrap();
        }
        buf
    }

    #[test]
    fn round_trips_formula_styles_freeze_and_row_breaks() {
        let source = styled_formula_xlsx();
        let first = xlsx_to_ir(&source).expect("read styled xlsx");
        let joined: String = first
            .pages
            .iter()
            .flat_map(|page| page.blocks.iter())
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        assert!(joined.contains("1,234.57"), "display format: {joined}");
        assert!(joined.contains("12.50%"), "percent format: {joined}");
        assert!(joined.contains("37.50%"), "percent formula: {joined}");
        assert!(joined.contains("40"), "sum formula: {joined}");
        assert_eq!(
            first.pages.len(),
            2,
            "explicit row break should split pages"
        );
        let written = crate::write::ir_to_xlsx(&first).expect("write xlsx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(written)).expect("open xlsx");
        use std::io::Read;
        let mut styles = String::new();
        archive
            .by_name("xl/styles.xml")
            .expect("styles.xml")
            .read_to_string(&mut styles)
            .expect("read styles");
        assert!(styles.contains("#,##0.00"), "styles: {styles}");
        assert!(styles.contains("0.00%"), "styles: {styles}");
        let mut sheet = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .expect("sheet1")
            .read_to_string(&mut sheet)
            .expect("read sheet");
        assert!(
            sheet.contains("<pane ySplit=\"1\" topLeftCell=\"A2\""),
            "{sheet}"
        );
        assert!(sheet.contains("<f>SUM(B1:B2)</f>"), "{sheet}");
        assert!(sheet.contains("<f>B1+B2</f>"), "{sheet}");
        assert!(sheet.contains("<f>A2+A3</f>"), "{sheet}");
        assert!(sheet.contains("<v>1234.567</v>"), "{sheet}");
        assert!(sheet.contains("<v>0.125</v>"), "{sheet}");
        assert!(sheet.contains("s=\"1\""), "{sheet}");
        assert!(sheet.contains("s=\"2\""), "{sheet}");
        assert!(sheet.contains("ht=\"24\""), "{sheet}");
        assert!(sheet.contains("<rowBreaks count=\"1\""), "{sheet}");
        assert!(sheet.contains("brk id=\"2\""), "{sheet}");
        let second =
            xlsx_to_ir(&crate::write::ir_to_xlsx(&first).expect("write xlsx")).expect("read back");
        assert_eq!(first.pages, second.pages);
        assert_eq!(
            first
                .annotations
                .iter()
                .filter(|annotation| {
                    annotation
                        .alt
                        .as_deref()
                        .is_some_and(|alt| alt.starts_with("xlsx-meta:"))
                })
                .count(),
            1
        );
        assert_eq!(
            first
                .annotations
                .iter()
                .map(|annotation| annotation.contents.clone())
                .collect::<Vec<_>>(),
            second
                .annotations
                .iter()
                .map(|annotation| annotation.contents.clone())
                .collect::<Vec<_>>()
        );
    }
}

#[cfg(test)]
mod visual_style_tests {
    use super::*;

    pub(crate) fn styled_validation_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Styled" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/styles.xml",
                    r##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="14"/><color rgb="FFFF0000"/><name val="Arial"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="2"><border/><border><left style="thin"/><right style="thin"/><top style="thin"/><bottom style="thin"/></border></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="1" borderId="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf></cellXfs><dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>"##,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Styled</t></is></c><c r="B1"><v>2</v></c></row></sheetData><autoFilter ref="A1:B1"/><conditionalFormatting sqref="B1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="list" allowBlank="1" sqref="B1"><formula1>"Yes,No"</formula1></dataValidation></dataValidations></worksheet>"#,
                ),
                (
                    "xl/drawings/drawing1.xml",
                    r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn round_trips_visual_styles_conditional_validation_and_drawing_loss() {
        let source = styled_validation_xlsx();
        let first = xlsx_to_ir(&source).expect("read styled xlsx");
        assert!(
            first
                .losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_drawing_omitted"
                    && loss
                        .path
                        .as_deref()
                        .is_some_and(|path| path == "xl/drawings/drawing1.xml")),
            "drawing loss missing: {:?}",
            first.losses.records
        );
        assert!(
            first
                .losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_style_omitted"),
            "style loss missing: {:?}",
            first.losses.records
        );
        let styles = first
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("xlsx-styles"))
            .expect("xlsx-styles annotation");
        assert!(styles.contents.contains("<b/>"), "{}", styles.contents);
        assert!(styles.contents.contains("FFFF0000"), "{}", styles.contents);
        assert!(styles.contents.contains("FFFFFF00"), "{}", styles.contents);
        assert!(
            styles.contents.contains("horizontal=\"center\""),
            "{}",
            styles.contents
        );
        let meta = first
            .annotations
            .iter()
            .find(|annotation| {
                annotation
                    .alt
                    .as_deref()
                    .is_some_and(|alt| alt.starts_with("xlsx-meta:"))
            })
            .expect("xlsx-meta annotation");
        assert!(
            meta.contents.contains("\"style_id\":1"),
            "{}",
            meta.contents
        );
        assert!(
            meta.contents.contains("conditional_formats"),
            "{}",
            meta.contents
        );
        assert!(
            meta.contents.contains("data_validations"),
            "{}",
            meta.contents
        );
        assert!(meta.contents.contains("auto_filter"), "{}", meta.contents);

        let written = crate::write::ir_to_xlsx(&first).expect("write xlsx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(written)).expect("open xlsx");
        use std::io::Read;
        let mut out_styles = String::new();
        archive
            .by_name("xl/styles.xml")
            .expect("styles")
            .read_to_string(&mut out_styles)
            .expect("read styles");
        for needle in [
            "<b/>",
            "FFFF0000",
            "FFFFFF00",
            "horizontal=\"center\"",
            "wrapText=\"1\"",
            "<dxfs count=\"1\">",
        ] {
            assert!(
                out_styles.contains(needle),
                "missing {needle}: {out_styles}"
            );
        }
        let mut sheet = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .expect("sheet1")
            .read_to_string(&mut sheet)
            .expect("read sheet");
        assert!(sheet.contains(r#"<c r="A1" s="1""#), "{sheet}");
        assert!(sheet.contains(r#"<autoFilter ref="A1:B1"/>"#), "{sheet}");
        assert!(
            sheet.contains(r#"<conditionalFormatting sqref="B1">"#),
            "{sheet}"
        );
        assert!(sheet.contains(r#"<dataValidations count="1">"#), "{sheet}");
        let second =
            xlsx_to_ir(&crate::write::ir_to_xlsx(&first).expect("write xlsx")).expect("read back");
        assert_eq!(first.pages, second.pages);
        assert_eq!(
            first
                .annotations
                .iter()
                .map(|annotation| (annotation.alt.clone(), annotation.contents.clone()))
                .collect::<Vec<_>>(),
            second
                .annotations
                .iter()
                .map(|annotation| (annotation.alt.clone(), annotation.contents.clone()))
                .collect::<Vec<_>>()
        );
    }

    pub(crate) fn chart_pivot_style_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Styled" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/theme/theme1.xml",
                    r#"<?xml version="1.0"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme></a:themeElements></a:theme>"#,
                ),
                (
                    "xl/styles.xml",
                    r##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><i/><sz val="14"/><color rgb="FFFF0000"/><name val="Arial"/></font><font><sz val="12"/><color theme="4"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style="thin"><color rgb="FF000000"/></left><right style="thin"/><top style="thin"/><bottom style="thin"/></border></borders><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="1" borderId="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf><xf numFmtId="0" fontId="2" fillId="0" borderId="0" applyFont="1"/></cellXfs></styleSheet>"##,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Styled</t></is></c><c r="B1" s="2" t="inlineStr"><is><t>Theme</t></is></c><c r="C1" t="inlineStr"><is><t>Plain</t></is></c></row></sheetData><drawing r:id="rIdDraw1"/></worksheet>"#,
                ),
                (
                    "xl/worksheets/_rels/sheet1.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDraw1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#,
                ),
                (
                    "xl/drawings/drawing1.xml",
                    r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="1828800" cy="914400"/><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rIdChart1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#,
                ),
                (
                    "xl/drawings/_rels/drawing1.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdChart1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#,
                ),
                (
                    "xl/charts/chart1.xml",
                    r#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:pt idx="0"><c:v>10</c:v></c:pt><c:pt idx="1"><c:v>20</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:ser><c:idx val="1"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:tx><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>30</c:v></c:pt><c:pt idx="1"><c:v>40</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#,
                ),
                (
                    "xl/pivotTables/pivotTable1.xml",
                    r#"<?xml version="1.0"?><pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1"/>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
            zip.start_file("xl/vbaProject.bin", options).unwrap();
            zip.write_all(b"vba-bytes").unwrap();
        }
        buf
    }

    #[test]
    fn resolves_visual_styles_theme_colors_charts_pivot_and_vba() {
        let source = chart_pivot_style_xlsx();
        let ir = xlsx_to_ir(&source).expect("read chart/style xlsx");
        let has_loss = |kind: &str, path: &str| {
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == kind && loss.path.as_deref() == Some(path))
        };
        assert!(
            has_loss("xlsx_chart_placeholder", "xl/charts/chart1.xml"),
            "chart placeholder loss: {:?}",
            ir.losses.records
        );
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_chart_omitted"),
            "chart must not be plain omitted: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_pivot_omitted", "xl/pivotTables/pivotTable1.xml"),
            "pivot loss: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_vba_omitted", "xl/vbaProject.bin"),
            "vba loss: {:?}",
            ir.losses.records
        );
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
            text.contains("Chart: Sales (bar, 2 series)"),
            "chart placeholder: {text}"
        );
        assert!(
            text.contains("Categories: Q1, Q2"),
            "chart categories missing: {text}"
        );
        assert!(
            text.contains("Series: North: 10, 20"),
            "north series missing: {text}"
        );
        assert!(
            text.contains("Series: South: 30, 40"),
            "south series missing: {text}"
        );
        let styles = ir
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("xlsx-cell-styles:Styled"))
            .expect("cell styles annotation");
        assert_eq!(
            styles.block,
            Some(1),
            "cell styles must point at table block"
        );
        for needle in [
            "\"bold\":true",
            "\"italic\":true",
            "\"color\":[255,0,0]",
            "\"fill\":[255,255,0]",
            "\"border\":[0,0,0]",
            "\"align\":\"center\"",
            "\"color\":[68,114,196]",
        ] {
            assert!(
                styles.contents.contains(needle),
                "missing {needle}: {}",
                styles.contents
            );
        }
    }
}

#[cfg(test)]
mod chart_series_tests {
    use super::*;

    fn chart_series_rich_merge_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Report" sheetId="1" r:id="rId1"/><sheet name="Chart1" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">Report!$B$1:$C$2</definedName></definedNames></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#,
                ),
                (
                    "xl/sharedStrings.xml",
                    r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="1" uniqueCount="1"><si><r><rPr><b/></rPr><t>Shared </t></r><r><t>Rich</t></r></si></sst>"#,
                ),
                (
                    "xl/styles.xml",
                    r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="[Red]#,##0.00"/></numFmts><fonts count="1"><font><sz val="11"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" applyNumberFormat="1"/></cellXfs></styleSheet>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="1" width="5"/><col min="2" max="2" width="20"/><col min="3" max="3" width="30"/></cols><sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><b/></rPr><t>Hello </t></r><r><t>World</t></r></is></c><c r="B1" s="1"><v>1234.5</v></c><c r="C1"><v>2</v></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2" t="inlineStr"><is><r><rPr><i/></rPr><t>Inline </t></r><r><t>Rich</t></r></is></c><c r="C2" t="s"><v>0</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="B1:C1"/></mergeCells></worksheet>"#,
                ),
                (
                    "xl/chartsheets/sheet1.xml",
                    r#"<?xml version="1.0"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetViews><sheetView workbookViewId="0"/></sheetViews><drawing r:id="rId1"/></chartsheet>"#,
                ),
                (
                    "xl/chartsheets/_rels/sheet1.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing2.xml"/></Relationships>"#,
                ),
                (
                    "xl/drawings/drawing2.xml",
                    r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="1828800" cy="914400"/><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 2"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rIdChart2"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#,
                ),
                (
                    "xl/drawings/_rels/drawing2.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdChart2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart2.xml"/></Relationships>"#,
                ),
                (
                    "xl/charts/chart2.xml",
                    r#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>SheetSales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>East</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>M1</c:v></c:pt><c:pt idx="1"><c:v>M2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>5</c:v></c:pt><c:pt idx="1"><c:v>6</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn resolves_chart_series_merged_print_area_rich_text_and_chartsheet() {
        let source = chart_series_rich_merge_xlsx();
        let (ir, media) = xlsx_to_ir_with_images(&source).expect("read chart series/merge xlsx");
        let has_loss = |kind: &str, path: &str| {
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == kind && loss.path.as_deref() == Some(path))
        };
        let rich = ir
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("xlsx-rich-text:Report"))
            .expect("rich text annotation");
        assert!(
            rich.contents.contains("\"italic\":true") && rich.contents.contains("\"bold\":true"),
            "rich run styles missing: {}",
            rich.contents
        );
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_rich_text_omitted"),
            "supported rich runs must not be reported omitted: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_number_format_color_omitted", "xl/styles.xml"),
            "number format color loss: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_chart_placeholder", "xl/charts/chart2.xml"),
            "chartsheet placeholder loss: {:?}",
            ir.losses.records
        );
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_chart_omitted"),
            "chartsheet must not be omitted: {:?}",
            ir.losses.records
        );
        assert_eq!(ir.pages.len(), 2, "worksheet + chartsheet pages");
        let chart_image = ir.pages[1]
            .blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::Image {
                    resource: Some(resource),
                    ..
                } if resource.name.starts_with("chart:") => Some(resource.name.clone()),
                _ => None,
            })
            .expect("chart image block");
        let png = media.get(&chart_image).expect("chart PNG media");
        assert!(
            png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "chart media must be PNG"
        );
        let report_text: String = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for needle in ["1,234.50", "Inline Rich", "Shared Rich"] {
            assert!(
                report_text.contains(needle),
                "report text missing {needle}: {report_text}"
            );
        }
        let (rows, columns, spans, widths) = ir.pages[0]
            .blocks
            .iter()
            .find_map(|block| match &block.kind {
                BlockKind::Table {
                    rows,
                    columns,
                    row_spans,
                    column_widths,
                } => Some((*rows, *columns, row_spans.clone(), column_widths.clone())),
                _ => None,
            })
            .expect("table block");
        assert_eq!((rows, columns), (2, 2));
        assert_eq!(spans, vec![1, 0, 1, 1]);
        assert_eq!(widths, vec![20.0, 30.0]);
        let chart_text: String = ir.pages[1]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            "Sheet: Chart1",
            "Chart: SheetSales (bar, 1 series)",
            "Categories: M1, M2",
            "Series: East: 5, 6",
        ] {
            assert!(
                chart_text.contains(needle),
                "chart page missing {needle}: {chart_text}"
            );
        }
    }
}

#[cfg(test)]
mod drawing_image_tests {
    use super::*;

    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn xlsx_with_image() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "[Content_Types].xml",
                    br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/></Types>"#.as_slice(),
                ),
                (
                    "_rels/.rels",
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.as_slice(),
                ),
                (
                    "xl/workbook.xml",
                    br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Images" sheetId="1"/></sheets></workbook>"#.as_slice(),
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.as_slice(),
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="2" width="8.43"/></cols><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Pic</t></is></c></row></sheetData><drawing r:id="rIdDraw1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/></worksheet>"#.as_slice(),
                ),
                (
                    "xl/worksheets/_rels/sheet1.xml.rels",
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDraw1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#.as_slice(),
                ),
                (
                    "xl/drawings/drawing1.xml",
                    br#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>127000</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>63500</xdr:rowOff></xdr:from><xdr:ext cx="914400" cy="457200"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1" descr="Tiny"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rIdImg1"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#.as_slice(),
                ),
                (
                    "xl/drawings/_rels/drawing1.xml.rels",
                    br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/></Relationships>"#.as_slice(),
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.start_file("xl/media/image1.png", options).unwrap();
            zip.write_all(TINY_PNG).unwrap();
        }
        buf
    }

    #[test]
    fn round_trips_drawing_image_block_and_media() {
        let source = xlsx_with_image();
        let ir = xlsx_to_ir(&source).expect("read image xlsx");
        let image = ir.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Image { .. }))
            .expect("xlsx drawing image must produce Image block");
        match &image.kind {
            BlockKind::Image { resource, alt } => {
                assert_eq!(
                    resource.as_ref().map(|resource| resource.name.as_str()),
                    Some("xl/media/image1.png")
                );
                assert_eq!(alt.as_deref(), Some("Tiny"));
            }
            _ => unreachable!(),
        }
        assert!(
            (image.bbox.x - 10.0).abs() <= 1.0,
            "bbox x: {:?}",
            image.bbox
        );
        assert!(
            (image.bbox.y - 5.0).abs() <= 1.0,
            "bbox y: {:?}",
            image.bbox
        );
        assert!(
            (image.bbox.width - 72.0).abs() <= 1.0,
            "bbox w: {:?}",
            image.bbox
        );
        assert!(
            (image.bbox.height - 36.0).abs() <= 1.0,
            "bbox h: {:?}",
            image.bbox
        );
        assert!(
            ir.resources
                .iter()
                .any(|resource| resource.name == "xl/media/image1.png"),
            "resources: {:?}",
            ir.resources
        );
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_drawing_omitted"),
            "referenced image drawing should not be reported omitted: {:?}",
            ir.losses.records
        );
        let (ir_with_media, media) =
            xlsx_to_ir_with_images(&source).expect("read image xlsx with media");
        assert_eq!(
            media.get("xl/media/image1.png").map(Vec::as_slice),
            Some(TINY_PNG)
        );
        let written =
            crate::write::ir_to_xlsx_with_images(&ir_with_media, &media).expect("write image xlsx");
        let (back, back_media) = xlsx_to_ir_with_images(&written).expect("read back image xlsx");
        let back_image = back.pages[0]
            .blocks
            .iter()
            .find(|block| matches!(block.kind, BlockKind::Image { .. }))
            .expect("image block survives round trip");
        assert_eq!(back_image.kind, image.kind);
        assert!((back_image.bbox.x - image.bbox.x).abs() <= 1.0);
        assert!((back_image.bbox.y - image.bbox.y).abs() <= 1.0);
        assert!((back_image.bbox.width - image.bbox.width).abs() <= 1.0);
        assert!((back_image.bbox.height - image.bbox.height).abs() <= 1.0);
        assert_eq!(
            back_media.get("xl/media/image1.png").map(Vec::as_slice),
            Some(TINY_PNG)
        );
    }
}

#[cfg(test)]
mod formula_phase4_tests {
    use super::*;
    use crate::write::ir_to_xlsx;

    fn dynamic_array_external_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rIdExt1"/></externalReferences></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rIdExt1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#,
                ),
                (
                    "xl/externalLinks/externalLink1.xml",
                    r#"<?xml version="1.0"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"><sheetNames><sheetName val="Data"/></sheetNames><sheetDataSet><sheetData sheetId="0"><row r="1"><cell r="A1"><v>10</v></cell></row><row r="2"><cell r="A2"><v>20</v></cell></row><row r="3"><cell r="A3"><v>30</v></cell></row></sheetData></sheetDataSet></externalBook></externalLink>"#,
                ),
                (
                    "xl/externalLinks/_rels/externalLink1.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="Book1.xlsx"/></Relationships>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>7</v></c><c r="B1"><v>8</v></c><c r="C1"><v>9</v></c></row><row r="2"><c r="A2"><f t="array" ref="A2:C2">{1,2,3}</f><v>0</v></c></row><row r="3"><c r="A3"><f>[Book1.xlsx]Data!A1</f><v>0</v></c><c r="B3"><f>SUM([Book1.xlsx]Data!A1:A3)</f><v>0</v></c><c r="C3"><f>[Missing.xlsx]Data!A1</f><v>0</v></c></row><row r="4"><c r="A4"><f>TEXT(0.5,"hh:mm")</f><v>0</v></c><c r="B4"><f>TRIM("  a  b  ")</f><v>0</v></c><c r="C4"><f>SUM(A1:A2)</f><v>0</v></c></row><row r="5"><c r="A5"><f t="array" ref="A5:A6">{10;20}</f><v>0</v></c></row></sheetData></worksheet>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    fn dynamic_spill_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r##"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f>SEQUENCE(3)</f><v>0</v></c><c r="B1"><f>SORT({3;1;2})</f><v>0</v></c><c r="C1"><f>UNIQUE({1;2;1;3})</f><v>0</v></c><c r="D1"><f>FILTER({10;20;30},E1:E3)</f><v>0</v></c><c r="E1"><v>1</v></c><c r="F1"><f>SEQUENCE(2,2)</f><v>0</v></c><c r="H1"><f>SEQUENCE(3)</f><v>0</v></c><c r="H2"><v>99</v></c><c r="I1"><f>SEQUENCE(2)</f><v>0</v></c><c r="J1"><f>SEQUENCE(3)</f><v>0</v></c><c r="K2"><f>SEQUENCE(2)</f><v>0</v></c><c r="L1"><f>SEQUENCE(3)</f><v>0</v></c><c r="M1"><f>SEQUENCE(3)</f><v>0</v></c><c r="M2"><f>SEQUENCE(2)</f><v>0</v></c></row><row r="2"><c r="E2"><v>0</v></c><c r="E3"><v>1</v></c></row><row r="4"><c r="A4"><f>TEXT(0.75,"h:mm AM/PM")</f><v>0</v></c><c r="B4"><f>TIME(12,30,0)</f><v>0</v></c><c r="C4"><f>HOUR(TIME(12,30,0))</f><v>0</v></c><c r="D4"><f>EXACT("a","A")</f><v>0</v></c><c r="E4"><f>REPT("ab",3)</f><v>0</v></c><c r="F4"><f>TEXTBEFORE("a-b-c","-",2)</f><v>0</v></c><c r="G4"><f>TEXTAFTER("a-b-c","-",2)</f><v>0</v></c><c r="H4"><f>VALUE("1,234.5")</f><v>0</v></c><c r="I4"><f>SEARCH("a*","abc")</f><v>0</v></c></row><row r="5"><c r="A5"><f>TEXT(1234567,"#,##0,""K""")</f><v>0</v></c><c r="B5"><f>TEXT(150,"[&gt;100]""big"";""small""")</f><v>0</v></c><c r="C5"><f>TEXT(0.5,"[Red]hh:mm")</f><v>0</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="I2:I3"/></mergeCells></worksheet>"##,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn spills_dynamic_arrays_detects_conflicts_and_round_trips_metadata() {
        let ir = xlsx_to_ir(&dynamic_spill_xlsx()).expect("read dynamic spill xlsx");
        let lines: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.trim_end_matches('\t')),
                _ => None,
            })
            .collect();
        for expected in [
            "1	1	1	10	1	1	2	#SPILL!	#SPILL!	1		1	#SPILL!",
            "2	2	2	30	0	3	4	99		2	1	2	1",
            "3	3	3		1					3	2	3	2",
            "6:00 PM	0.5208333333333334	12	FALSE	ababab	a-b	c	1234.5	1",
            "1,235K	big	12:00",
        ] {
            assert!(
                lines.contains(&expected),
                "missing row {expected:?} in {lines:?}"
            );
        }
        let has_loss = |kind: &str| {
            ir.losses.records.iter().any(|loss| {
                loss.kind == kind && loss.path.as_deref() == Some("xl/worksheets/sheet1.xml")
            })
        };
        assert!(
            has_loss("xlsx_dynamic_array_spilled"),
            "losses: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_spill_conflict"),
            "losses: {:?}",
            ir.losses.records
        );
        assert!(
            has_loss("xlsx_text_format_color_omitted"),
            "losses: {:?}",
            ir.losses.records
        );
        let bytes = ir_to_xlsx(&ir).expect("write dynamic spill xlsx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open output");
        let mut sheet1 = String::new();
        {
            use std::io::Read as _;
            archive
                .by_name("xl/worksheets/sheet1.xml")
                .expect("sheet1")
                .read_to_string(&mut sheet1)
                .expect("read sheet1");
        }
        for needle in [
            "<f t=\"array\" ref=\"A1:A3\">SEQUENCE(3)</f><v>1</v>",
            "<c r=\"A2\"><v>2</v></c>",
            "<f t=\"array\" ref=\"B1:B3\">SORT({3;1;2})</f><v>1</v>",
            "<f t=\"array\" ref=\"F1:G2\">SEQUENCE(2,2)</f><v>1</v>",
            "<c r=\"G2\"><v>4</v></c>",
            "<f t=\"array\" ref=\"M2:M3\">SEQUENCE(2)</f><v>1</v>",
            "<f>SEQUENCE(3)</f><v>#SPILL!</v>",
        ] {
            assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
        }
    }

    fn structured_table_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                (
                    "xl/worksheets/_rels/sheet1.xml.rels",
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#,
                ),
                (
                    "xl/tables/table1.xml",
                    r#"<?xml version="1.0"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Table1" displayName="Table1" ref="A1:B3"><tableColumns count="2"><tableColumn id="1" name="Name"/><tableColumn id="2" name="Amount"/></tableColumns></table>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>a</t></is></c><c r="B2"><v>10</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>b</t></is></c><c r="B3"><v>20</v></c></row><row r="4"><c r="A4"><f>SUM(Table1[Amount])</f><v>0</v></c><c r="B4"><f>SUM(Table1[[#Data],[Amount]])</f><v>0</v></c><c r="C4"><f>SUM(Table1[#All])</f><v>0</v></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn evaluates_structured_table_references_and_preserves_formula_text() {
        let ir = xlsx_to_ir(&structured_table_xlsx()).expect("read table xlsx");
        let lines: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.trim_end_matches('\t')),
                _ => None,
            })
            .collect();
        for expected in ["Name\tAmount", "a\t10", "b\t20", "30\t30\t30"] {
            assert!(
                lines.contains(&expected),
                "missing {expected:?} in {lines:?}"
            );
        }
        let bytes = ir_to_xlsx(&ir).expect("write table xlsx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open output");
        let mut sheet1 = String::new();
        {
            use std::io::Read as _;
            archive
                .by_name("xl/worksheets/sheet1.xml")
                .expect("sheet1")
                .read_to_string(&mut sheet1)
                .expect("read sheet1");
        }
        for needle in [
            "<f>SUM(Table1[Amount])</f><v>30</v>",
            "<f>SUM(Table1[[#Data],[Amount]])</f><v>30</v>",
            "<f>SUM(Table1[#All])</f><v>30</v>",
        ] {
            assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
        }
    }

    #[test]
    fn round_trips_external_link_parts_and_per_formula_losses() {
        let ir = xlsx_to_ir(&dynamic_array_external_xlsx()).expect("read external xlsx");
        let cached: Vec<_> = ir
            .losses
            .records
            .iter()
            .filter(|loss| loss.kind == "xlsx_external_reference_cached")
            .collect();
        let omitted: Vec<_> = ir
            .losses
            .records
            .iter()
            .filter(|loss| loss.kind == "xlsx_external_reference_omitted")
            .collect();
        assert_eq!(cached.len(), 2, "cached losses: {:?}", ir.losses.records);
        assert_eq!(omitted.len(), 1, "omitted losses: {:?}", ir.losses.records);
        assert!(
            cached
                .iter()
                .all(|loss| loss.message.contains("A3") || loss.message.contains("B3"))
        );
        assert!(omitted[0].message.contains("C3"));
        let bytes = ir_to_xlsx(&ir).expect("write external xlsx");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open output");
        let mut names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        names.sort();
        for expected in [
            "xl/externalLinks/externalLink1.xml",
            "xl/externalLinks/_rels/externalLink1.xml.rels",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}: {names:?}"
            );
        }
        let mut workbook = String::new();
        let mut workbook_rels = String::new();
        let mut external = String::new();
        {
            use std::io::Read as _;
            archive
                .by_name("xl/workbook.xml")
                .expect("workbook")
                .read_to_string(&mut workbook)
                .expect("read workbook");
            archive
                .by_name("xl/_rels/workbook.xml.rels")
                .expect("rels")
                .read_to_string(&mut workbook_rels)
                .expect("read rels");
            archive
                .by_name("xl/externalLinks/externalLink1.xml")
                .expect("external")
                .read_to_string(&mut external)
                .expect("read external");
        }
        assert!(
            workbook.contains(
                "<externalReferences><externalReference r:id=\"rIdExt1\"/></externalReferences>"
            ),
            "workbook: {workbook}"
        );
        assert!(
            workbook_rels.contains("Target=\"externalLinks/externalLink1.xml\""),
            "rels: {workbook_rels}"
        );
        assert!(
            external.contains("<v>10</v>") && external.contains("<v>30</v>"),
            "external: {external}"
        );
        let inner = archive.into_inner();
        let back = xlsx_to_ir(inner.get_ref()).expect("re-read external xlsx");
        let lines: Vec<&str> = back.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(lines.contains(&"10	60	#REF!"), "rows: {lines:?}");
    }

    #[test]
    fn evaluates_dynamic_array_spill_external_cache_and_text_time() {
        let ir = xlsx_to_ir(&dynamic_array_external_xlsx()).expect("read array/external xlsx");
        let lines: Vec<&str> = ir.pages[0]
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BlockKind::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "7\t8\t9",
            "1\t2\t3",
            "10\t60\t#REF!",
            "12:00\ta b\t8",
            "10\t\t",
            "20\t\t",
        ] {
            assert!(
                lines.contains(&expected),
                "missing row {expected:?} in {lines:?}"
            );
        }
        let has_loss = |kind: &str, path: &str| {
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == kind && loss.path.as_deref() == Some(path))
        };
        assert!(
            has_loss(
                "xlsx_array_formula_approximated",
                "xl/worksheets/sheet1.xml"
            ),
            "array loss: {:?}",
            ir.losses.records
        );
        let cached: Vec<_> = ir
            .losses
            .records
            .iter()
            .filter(|loss| loss.kind == "xlsx_external_reference_cached")
            .collect();
        let omitted: Vec<_> = ir
            .losses
            .records
            .iter()
            .filter(|loss| loss.kind == "xlsx_external_reference_omitted")
            .collect();
        assert_eq!(
            cached.len(),
            2,
            "external cached losses: {:?}",
            ir.losses.records
        );
        assert_eq!(
            omitted.len(),
            1,
            "external omitted losses: {:?}",
            ir.losses.records
        );
        assert!(
            omitted[0].message.contains("C3"),
            "omitted message: {}",
            omitted[0].message
        );
    }
}

#[cfg(test)]
mod style_phase3_tests {
    use super::*;

    fn side_border_dxf_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/styles.xml",
                    r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Arial"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="2"><border/><border><left style="thin"><color rgb="FFFF0000"/></left><right style="thin"><color rgb="FF00FF00"/></right><top style="thin"><color rgb="FF0000FF"/></top><bottom style="thin"><color rgb="FF000000"/></bottom></border></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf></cellXfs><dxfs count="1"><dxf><font><b/><color rgb="FFFF00FF"/></font><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/></patternFill></fill></dxf></dxfs></styleSheet>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1" ht="36" customHeight="1"><c r="A1" s="1"><v>5</v></c><c r="B1" s="1"><v>2</v></c></row></sheetData><conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting><hyperlinks><hyperlink ref="A1" r:id="rId1"/></hyperlinks></worksheet>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    fn rich_roundtrip_xlsx() -> Vec<u8> {
        use std::io::Write as _;
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in [
                (
                    "xl/workbook.xml",
                    r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
                ),
                (
                    "xl/sharedStrings.xml",
                    r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="1" uniqueCount="1"><si><r><rPr><b/><color rgb="FFFF0000"/></rPr><t>Shared </t></r><r><t>Rich</t></r></si></sst>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><i/></rPr><t>Inline </t></r><r><t>Rich</t></r></is></c><c r="B1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
                ),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
        }
        buf
    }

    #[test]
    fn round_trips_rich_text_runs_through_xlsx() {
        let ir = xlsx_to_ir(&rich_roundtrip_xlsx()).expect("read rich roundtrip xlsx");
        let written = crate::write::ir_to_xlsx_with_images(&ir, &HashMap::new())
            .expect("write rich roundtrip xlsx");
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(&written)).expect("open written xlsx");
        let mut sheet_xml = String::new();
        {
            use std::io::Read as _;
            archive
                .by_name("xl/worksheets/sheet1.xml")
                .expect("written sheet1")
                .read_to_string(&mut sheet_xml)
                .expect("read written sheet1");
        }
        assert!(
            sheet_xml.contains("<rPr><i/></rPr>")
                && sheet_xml.contains("<rPr><b/><color rgb=\"FFFF0000\"/></rPr>")
                && sheet_xml.contains("Inline ")
                && sheet_xml.contains("Shared "),
            "rich runs not preserved on xlsx writeback: {sheet_xml}"
        );
        let back = xlsx_to_ir(&written).expect("read back rich xlsx");
        assert!(
            back.annotations
                .iter()
                .any(|annotation| annotation.alt.as_deref() == Some("xlsx-rich-text:Sheet1")),
            "rich annotation missing after round trip"
        );
    }

    #[test]
    fn resolves_side_borders_dxf_row_heights_and_hyperlink_loss() {
        let ir = xlsx_to_ir(&side_border_dxf_xlsx()).expect("read side-border/dxf xlsx");
        let styles = ir
            .annotations
            .iter()
            .find(|annotation| annotation.alt.as_deref() == Some("xlsx-cell-styles:Sheet1"))
            .expect("cell styles annotation");
        for needle in [
            "\"border_sides\"",
            "\"left\":[255,0,0]",
            "\"right\":[0,255,0]",
            "\"top\":[0,0,255]",
            "\"bottom\":[0,0,0]",
            "\"row_heights\":{\"0\":\"36\"}",
            "\"fill\":[0,255,0]",
            "\"color\":[255,0,255]",
            "\"bold\":true",
            "\"vertical\":\"middle\"",
        ] {
            assert!(
                styles.contents.contains(needle),
                "missing {needle} in {}",
                styles.contents
            );
        }
        assert!(
            ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_hyperlink_omitted"),
            "hyperlink loss missing: {:?}",
            ir.losses.records
        );
        assert!(
            !ir.losses
                .records
                .iter()
                .any(|loss| loss.kind == "xlsx_conditional_format_omitted"),
            "supported cellIs rule must not be reported omitted: {:?}",
            ir.losses.records
        );
        let messages: Vec<&str> = ir
            .losses
            .records
            .iter()
            .filter(|loss| loss.kind == "xlsx_style_omitted")
            .map(|loss| loss.message.as_str())
            .collect();
        for feature in ["wrap_text", "font_family", "pattern_fill"] {
            assert!(
                messages.iter().any(|message| message.contains(feature)),
                "style loss feature {feature} missing: {messages:?}"
            );
        }
    }
}
