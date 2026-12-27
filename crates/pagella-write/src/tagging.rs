//! Automatic PDF/UA tagging from existing page content.
//!
//! Builds a structure tree skeleton (`StructTreeRoot` → `Document` → page
//! `P` elements → text `P` elements) and sets catalog-level accessibility
//! entries. Text spans are grouped into paragraphs by their y position and
//! recorded as `/Alt` so assistive technology has a readable description.

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object};
use pagella_pdf::text_extract::extract_page_text_with_document;

use crate::{ObjectUpdate, WriteError, next_object_number};

/// Options for automatic PDF/UA tagging.
#[derive(Debug, Clone)]
pub struct TagOptions {
    /// Document language written to catalog `/Lang`.
    pub lang: String,
    /// Vertical tolerance in points for grouping text spans into paragraphs.
    pub line_tolerance: f64,
}

impl Default for TagOptions {
    fn default() -> Self {
        Self {
            lang: "zh-CN".to_owned(),
            line_tolerance: 4.0,
        }
    }
}

fn allocate(next: &mut u32) -> (u32, Object) {
    let number = *next;
    *next = next.saturating_add(1);
    (number, Object::Reference((number, 0)))
}

fn catalog_of(document: &Document) -> Result<(u32, Dict), WriteError> {
    let reference = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let dict = document
        .get_object(reference.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;
    Ok((reference.0, dict))
}

/// Adds a PDF/UA structure tree and catalog accessibility entries.
///
/// Returns incremental object updates; callers persist them with
/// [`crate::incremental_save`]. Existing structure trees are replaced so the
/// function is idempotent with respect to its own output.
pub fn tag_document_pdfua(
    document: &Document,
    options: &TagOptions,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    if options.lang.trim().is_empty() {
        return Err(WriteError::Invalid(
            "tag language must not be empty".to_owned(),
        ));
    }
    let tolerance = if options.line_tolerance.is_finite() && options.line_tolerance >= 0.0 {
        options.line_tolerance
    } else {
        4.0
    };
    let (catalog_number, mut catalog) = catalog_of(document)?;
    let pages = document
        .pages_with_refs()
        .map_err(|error| WriteError::Invalid(error.to_string()))?;

    // Collect MCID assignments so content streams can be wrapped with
    // BDC/EMC marked-content sequences in a second pass.
    let mut page_mcid_map: std::collections::BTreeMap<pagella_pdf::ObjRef, Vec<u64>> =
        std::collections::BTreeMap::new();
    // Per page: MCID of each non-empty text span, in span order.
    let mut page_span_mcids: std::collections::BTreeMap<pagella_pdf::ObjRef, Vec<u64>> =
        std::collections::BTreeMap::new();
    let mut next = next_object_number(document);

    let (tree_number, tree_ref) = allocate(&mut next);
    let (parent_tree_number, parent_tree_ref) = allocate(&mut next);
    let (doc_number, doc_ref) = allocate(&mut next);

    let mut root_element_kids = Vec::new();
    let mut updates = Vec::new();
    // (page_ref, mcr_object_number, paragraph StructElem reference) per MCID.
    let mut mcids: Vec<(Option<pagella_pdf::ObjRef>, u32, Object)> = Vec::new();
    let mut mcid_index = 0u64;
    for (page_ref, page) in &pages {
        let text = extract_page_text_with_document(document, page, page.index)
            .map_err(|error| WriteError::Invalid(error.to_string()))?;
        let mid = text.width * 0.5;
        let margin = text.width * 0.05;
        let mut left_spans = 0usize;
        let mut right_spans = 0usize;
        let mut crossing_spans = 0usize;
        for span in &text.spans {
            if span.text.trim().is_empty() {
                continue;
            }
            if span.bbox[2] <= mid + margin {
                left_spans += 1;
            } else if span.bbox[0] >= mid - margin {
                right_spans += 1;
            } else {
                crossing_spans += 1;
            }
        }
        let two_column = crossing_spans == 0 && left_spans >= 2 && right_spans >= 2;
        // Bands are (column, y, min_x, max_x, texts).
        let mut bands: Vec<(u8, f64, f64, f64, Vec<String>)> = Vec::new();
        let mut span_bands: Vec<usize> = Vec::new();
        for span in &text.spans {
            let y = span.bbox[1];
            let x0 = span.bbox[0];
            let x1 = span.bbox[2];
            let text = span.text.trim();
            if text.is_empty() {
                continue;
            }
            let col = if two_column && x0 >= mid - margin {
                1u8
            } else {
                0u8
            };
            let existing = bands
                .iter()
                .rposition(|(c, band_y, _, _, _)| *c == col && (y - *band_y).abs() <= tolerance);
            let band_index = match existing {
                Some(index) => {
                    let (_, _, min_x, max_x, items) = &mut bands[index];
                    *min_x = (*min_x).min(x0);
                    *max_x = (*max_x).max(x1);
                    items.push(text.to_owned());
                    index
                }
                None => {
                    bands.push((col, y, x0, x1, vec![text.to_owned()]));
                    bands.len() - 1
                }
            };
            span_bands.push(band_index);
        }
        let mut reading_order: Vec<usize> = (0..bands.len()).collect();
        reading_order.sort_by(|&a, &b| {
            bands[a]
                .0
                .cmp(&bands[b].0)
                .then(bands[b].1.total_cmp(&bands[a].1))
        });
        let mut band_mcid = vec![0u64; bands.len()];
        for (position, &band_index) in reading_order.iter().enumerate() {
            band_mcid[band_index] = mcid_index + position as u64;
        }
        if let Some(page_ref) = page_ref {
            let span_mcids: Vec<u64> = span_bands.iter().map(|&band| band_mcid[band]).collect();
            page_span_mcids.insert(*page_ref, span_mcids);
        }

        // PDF/UA requires /Tabs /S on pages with annotations so keyboard
        // traversal follows the annotation order rather than structure order.
        if let Some(reference) = page_ref {
            if let Some(page_dict) = document
                .get_object(reference.0)
                .ok()
                .and_then(|object| object.as_dict_like().cloned())
            {
                let mut updated = page_dict;
                updated.insert("Tabs", Object::Name("S".to_owned()));
                updates.push(ObjectUpdate {
                    number: reference.0,
                    generation: reference.1,
                    object: Object::Dict(updated),
                });
            }
        }

        let (page_elem_number, page_elem_ref) = allocate(&mut next);
        let mut paragraph_refs = Vec::new();
        for &band_index in &reading_order {
            let (_, _, _, _, items) = &bands[band_index];
            let alt = items.join(" ");
            let (number, reference) = allocate(&mut next);
            let (mcr_number, mcr_ref) = allocate(&mut next);
            if let Some(page_ref) = page_ref {
                mcids.push((Some(*page_ref), mcr_number, reference.clone()));
                page_mcid_map.entry(*page_ref).or_default().push(mcid_index);
            }
            let mut mcr = Dict::new();
            mcr.insert("Type", Object::Name("MCR".to_owned()));
            if let Some(reference) = page_ref {
                mcr.insert("Pg", Object::Reference(*reference));
            }
            mcr.insert(
                "MCID",
                Object::Integer(i64::try_from(mcid_index).unwrap_or(0)),
            );
            mcid_index += 1;
            updates.push(ObjectUpdate {
                number: mcr_number,
                generation: 0,
                object: Object::Dict(mcr),
            });
            let mut elem = Dict::new();
            elem.insert("Type", Object::Name("StructElem".to_owned()));
            elem.insert("S", Object::Name("P".to_owned()));
            elem.insert("P", page_elem_ref.clone());
            elem.insert("K", Object::Array(vec![mcr_ref]));
            elem.insert("Alt", Object::String(alt.into_bytes()));
            if let Some(reference) = page_ref {
                elem.insert("Pg", Object::Reference(*reference));
            }
            updates.push(ObjectUpdate {
                number,
                generation: 0,
                object: Object::Dict(elem),
            });
            paragraph_refs.push(reference);
        }

        let mut elem = Dict::new();
        elem.insert("Type", Object::Name("StructElem".to_owned()));
        elem.insert("S", Object::Name("P".to_owned()));
        elem.insert("P", doc_ref.clone());
        elem.insert("K", Object::Array(paragraph_refs));
        if let Some(reference) = page_ref {
            elem.insert("Pg", Object::Reference(*reference));
        }
        updates.push(ObjectUpdate {
            number: page_elem_number,
            generation: 0,
            object: Object::Dict(elem),
        });
        root_element_kids.push(page_elem_ref);
    }

    let mut doc_elem = Dict::new();
    doc_elem.insert("Type", Object::Name("StructElem".to_owned()));
    doc_elem.insert("S", Object::Name("Document".to_owned()));
    doc_elem.insert("P", tree_ref.clone());
    doc_elem.insert("K", Object::Array(root_element_kids));
    doc_elem.insert("Lang", Object::String(options.lang.clone().into_bytes()));

    let mut tree = Dict::new();
    tree.insert("Type", Object::Name("StructTreeRoot".to_owned()));
    tree.insert("K", Object::Array(vec![doc_ref]));
    tree.insert("ParentTree", parent_tree_ref);
    tree.insert("ParentTreeNextKey", Object::Integer(0));

    let mut nums: Vec<Object> = Vec::new();
    for (_, _, paragraph_ref) in &mcids {
        nums.push(Object::Array(vec![paragraph_ref.clone()]));
    }
    let mut parent_tree = Dict::new();
    parent_tree.insert("Nums", Object::Array(nums));

    catalog.insert("Lang", Object::String(options.lang.clone().into_bytes()));
    catalog.insert("StructTreeRoot", tree_ref);
    let mut mark_info = Dict::new();
    mark_info.insert("Marked", Object::Bool(true));
    catalog.insert("MarkInfo", Object::Dict(mark_info));
    let mut viewer = catalog
        .get("ViewerPreferences")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .unwrap_or_default();
    viewer.insert("DisplayDocTitle", Object::Bool(true));
    catalog.insert("ViewerPreferences", Object::Dict(viewer));

    updates.push(ObjectUpdate {
        number: doc_number,
        generation: 0,
        object: Object::Dict(doc_elem),
    });
    updates.push(ObjectUpdate {
        number: parent_tree_number,
        generation: 0,
        object: Object::Dict(parent_tree),
    });
    updates.push(ObjectUpdate {
        number: tree_number,
        generation: 0,
        object: Object::Dict(tree),
    });
    // Rewrite each page's content stream to wrap spans with BDC/EMC.
    // We record a single MCID per paragraph band so validators and assistive
    // technology can correlate the structure tree with page content.
    for (page_ref_opt, _) in &pages {
        let Some(page_ref) = *page_ref_opt else {
            continue;
        };
        let mcids = page_mcid_map.get(&page_ref).cloned().unwrap_or_default();
        if mcids.is_empty() {
            continue;
        }
        let page_dict = match document.get_object(page_ref.0) {
            Ok(object) => object.as_dict_like().cloned(),
            Err(_) => None,
        };
        let Some(page_dict) = page_dict else {
            continue;
        };
        let contents = page_dict.get("Contents").cloned();
        let Some(contents) = contents else {
            continue;
        };
        let stream_ref = match &contents {
            Object::Reference(reference) => Some(*reference),
            _ => match document.resolve(&contents) {
                Object::Array(items) => items.first().and_then(|item| item.as_ref()),
                _ => None,
            },
        };
        let Some(stream_ref) = stream_ref else {
            continue;
        };
        let stream = match document.get_object(stream_ref.0) {
            Ok(object) => object,
            Err(_) => continue,
        };
        let decoded = match document.decode_stream_object(&Object::Reference(stream_ref)) {
            Ok(data) => data,
            Err(_) => continue,
        };
        let original = String::from_utf8_lossy(&decoded);
        // Per-span BDC/EMC: wrap each `BT ... ET` text block with the MCID of
        // the paragraph band its span belongs to. If the stream layout does
        // not match the extracted spans one-to-one, fall back to wrapping the
        // whole stream in a single /Document marked-content sequence.
        let span_mcids = page_span_mcids.get(&page_ref).cloned().unwrap_or_default();
        let wrapped = match wrap_text_blocks(&original, &span_mcids) {
            Some(per_span) => per_span,
            None => format!(
                "/Document <</MCID {}>> BDC
{}
EMC",
                mcids.first().copied().unwrap_or(0),
                original
            ),
        };
        let mut stream_dict = stream.as_dict_like().cloned().unwrap_or_default();
        stream_dict.insert("Length", Object::Integer(wrapped.len() as i64));
        updates.push(ObjectUpdate {
            number: stream_ref.0,
            generation: stream_ref.1,
            object: Object::Stream(pagella_pdf::object::Stream {
                dict: stream_dict,
                data: wrapped.into_bytes(),
            }),
        });
    }

    updates.push(ObjectUpdate {
        number: catalog_number,
        generation: 0,
        object: Object::Dict(catalog),
    });
    Ok((updates, Dict::new()))
}

fn find_operator(text: &str, op: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let op_bytes = op.as_bytes();
    let mut from = 0usize;
    while let Some(found) = text[from..].find(op) {
        let start = from + found;
        let before_ok = start == 0 || bytes[start - 1].is_ascii_whitespace();
        let after = start + op_bytes.len();
        let after_ok = after >= bytes.len() || bytes[after].is_ascii_whitespace();
        if before_ok && after_ok {
            return Some(start);
        }
        from = start + 1;
    }
    None
}

fn wrap_text_blocks(original: &str, span_mcids: &[u64]) -> Option<String> {
    if span_mcids.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut rest = original;
    let mut count = 0usize;
    loop {
        let Some(start) = find_operator(rest, "BT") else {
            out.push_str(rest);
            break;
        };
        let after_bt = &rest[start + 2..];
        let end_rel = find_operator(after_bt, "ET")?;
        let block_end = start + 2 + end_rel + 2;
        let block = &rest[start..block_end];
        out.push_str(&rest[..start]);
        let mcid = *span_mcids.get(count)?;
        out.push_str(&format!("/P <</MCID {mcid}>> BDC\n{block}\nEMC\n"));
        rest = &rest[block_end..];
        count += 1;
    }
    if count != span_mcids.len() {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pagella_pdf::Document;

    fn tagged_pdf() -> Vec<u8> {
        let content = b"BT /F1 12 Tf 10 70 Td (Hello tagged world) Tj 0 -16 Td (Second line) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                String::from_utf8_lossy(content)
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn tags_document_with_structure_tree_and_language() {
        let document = Document::open(tagged_pdf()).expect("open pdf");
        assert!(
            crate::validate_document(&document, "pdfua")
                .expect("report")
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.lang")
        );
        let (updates, _) = tag_document_pdfua(&document, &TagOptions::default()).expect("tag");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen tagged");
        let catalog = reopened.catalog().expect("catalog");
        assert_eq!(
            catalog.get("Lang").and_then(Object::as_bytes),
            Some(b"zh-CN".as_slice())
        );
        assert!(catalog.get("StructTreeRoot").is_some());
        let report = crate::validate_document(&reopened, "pdfua").expect("report");
        assert!(
            report
                .issues
                .iter()
                .all(|issue| !issue.code.starts_with("pdfua.structure")),
            "{:?}",
            report.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
        );
        assert!(
            tag_document_pdfua(
                &document,
                &TagOptions {
                    lang: String::new(),
                    ..TagOptions::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn tagging_sets_tabs_s_for_annotated_pages() {
        let content = b"BT /F1 12 Tf 10 70 Td (Annotated) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [6 0 R] >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                String::from_utf8_lossy(content)
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Annot /Subtype /Text /Rect [10 10 20 20] /Contents (Note) >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let document = Document::open(pdf).expect("open annotated pdf");
        let before = crate::validate_document(&document, "pdfua").expect("report");
        assert!(before.issues.iter().any(|issue| issue.code == "pdfua.tabs"));
        let (updates, _) = tag_document_pdfua(&document, &TagOptions::default()).expect("tag");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let after = crate::validate_document(&reopened, "pdfua").expect("report");
        assert!(
            !after.issues.iter().any(|issue| issue.code == "pdfua.tabs"),
            "{:?}",
            after.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
        );
    }

    #[test]
    fn paragraphs_carry_mcr_marked_content_references() {
        let document = Document::open(tagged_pdf()).expect("open pdf");
        let (updates, _) = tag_document_pdfua(&document, &TagOptions::default()).expect("tag");
        let mcrs: Vec<&Dict> = updates
            .iter()
            .filter_map(|update| update.object.as_dict_like())
            .filter(|dict| dict.get_name("Type") == Some("MCR"))
            .collect();
        assert!(!mcrs.is_empty(), "MCR dicts present");
        for mcr in &mcrs {
            assert!(mcr.get("MCID").and_then(Object::as_int).is_some());
        }
        let mcids: Vec<i64> = mcrs
            .iter()
            .filter_map(|mcr| mcr.get("MCID").and_then(Object::as_int))
            .collect();
        let expected: Vec<i64> = (0..mcids.len() as i64).collect();
        assert_eq!(mcids, expected, "MCIDs sequential from 0");
        let tree = updates
            .iter()
            .find(|update| {
                update
                    .object
                    .as_dict_like()
                    .is_some_and(|dict| dict.get_name("Type") == Some("StructTreeRoot"))
            })
            .and_then(|update| update.object.as_dict_like().cloned())
            .expect("struct tree root");
        let parent_tree_ref = tree
            .get("ParentTree")
            .and_then(Object::as_ref)
            .expect("ParentTree reference present");
        let parent_tree_object = updates
            .iter()
            .find(|update| update.number == parent_tree_ref.0)
            .and_then(|update| update.object.as_dict_like().cloned())
            .expect("parent tree dict");
        let nums = parent_tree_object
            .get("Nums")
            .and_then(Object::as_array)
            .expect("nums array");
        assert_eq!(nums.len(), mcid_index_len(&updates), "one key per MCID");
    }

    fn mcid_index_len(updates: &[ObjectUpdate]) -> usize {
        updates
            .iter()
            .filter(|update| {
                update
                    .object
                    .as_dict_like()
                    .is_some_and(|dict| dict.get_name("Type") == Some("MCR"))
            })
            .count()
    }
    #[test]
    fn content_stream_has_per_paragraph_bdc_emc() {
        // Two text bands at different y coordinates.
        let content = b"BT /F1 12 Tf 10 80 Td (First paragraph) Tj ET BT /F1 12 Tf 10 60 Td (Second paragraph) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                String::from_utf8_lossy(content)
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let document = Document::open(pdf).expect("open pdf");
        let (updates, _) = tag_document_pdfua(&document, &TagOptions::default()).expect("tag");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let pages = reopened.pages().expect("pages");
        let decoded = reopened
            .decode_stream_object(&pages[0].dict.get("Contents").expect("contents").clone())
            .expect("decode");
        let text = String::from_utf8_lossy(&decoded);
        assert!(
            text.contains("/P <</MCID 0>> BDC"),
            "missing MCID 0: {text}"
        );
        assert!(
            text.contains("/P <</MCID 1>> BDC"),
            "missing MCID 1: {text}"
        );
        assert!(
            text.matches("EMC").count() >= 2,
            "expected at least 2 EMC: {text}"
        );
        let report = crate::validate_document(&reopened, "pdfua").expect("validate");
        assert!(
            report
                .issues
                .iter()
                .all(|i| !i.code.starts_with("pdfua.structure")),
            "{:?}",
            report.issues
        );
    }
    #[test]
    fn two_column_page_uses_column_reading_order() {
        let content = b"BT /F1 10 Tf 10 80 Td (L1) Tj ET BT /F1 10 Tf 110 80 Td (R1) Tj ET BT /F1 10 Tf 10 60 Td (L2) Tj ET BT /F1 10 Tf 110 60 Td (R2) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content)),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let document = Document::open(pdf).expect("open");
        let (updates, _) = tag_document_pdfua(&document, &TagOptions::default()).expect("tag");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let catalog = reopened.catalog().expect("catalog");
        let tree = catalog
            .get("StructTreeRoot")
            .map(|v| reopened.resolve(v))
            .and_then(|o| o.as_dict_like().cloned())
            .expect("tree");
        let doc_elem = reopened
            .resolve(tree.get("K").expect("K"))
            .as_array()
            .and_then(|a| a.first().cloned())
            .map(|v| reopened.resolve(&v))
            .and_then(|o| o.as_dict_like().cloned())
            .expect("document element");
        let page_elem = reopened
            .resolve(doc_elem.get("K").expect("K"))
            .as_array()
            .and_then(|a| a.first().cloned())
            .map(|v| reopened.resolve(&v))
            .and_then(|o| o.as_dict_like().cloned())
            .expect("page element");
        let paragraphs = reopened
            .resolve(page_elem.get("K").expect("K"))
            .as_array()
            .expect("paragraph array")
            .iter()
            .map(|v| reopened.resolve(v))
            .filter_map(|o| o.as_dict_like().cloned())
            .map(|d| {
                String::from_utf8_lossy(d.get("Alt").expect("Alt").as_bytes().unwrap_or(b""))
                    .into_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            paragraphs,
            vec!["L1", "L2", "R1", "R2"],
            "column reading order"
        );
    }
}
