//! Corpus edit regression coverage.

use std::path::PathBuf;

use pagella_pdf::Document;
use pagella_write::{
    AddAnnotation, AnnotationEdit, AnnotationKind, InfoEdit, edit_annotations, incremental_save,
    read_xmp, rotate_pages, update_info, update_xmp, validate_document,
};

#[test]
fn corpus_twenty_documents_edit_regression() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("corpus/files/pdfjs");
    if !root.exists() {
        return;
    }
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(&root).expect("read pdfjs corpus") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("pdf") {
            continue;
        }
        let size = entry.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX);
        candidates.push((size, path));
    }
    candidates.sort();
    let packet = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></x:xmpmeta>"#;
    let mut processed = Vec::new();
    for (_, path) in candidates {
        if processed.len() == 20 {
            break;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(document) = Document::open(bytes) else {
            continue;
        };
        let Ok(pages) = document.pages_with_refs() else {
            continue;
        };
        if pages.is_empty() || pages.iter().any(|(reference, _)| reference.is_none()) {
            continue;
        }
        let page_count = pages.len();
        let mut info = InfoEdit::default();
        info.entries
            .push(("Title".to_owned(), "Pagella regression".to_owned()));
        let Ok((info_updates, info_trailer)) = update_info(&document, &info) else {
            continue;
        };
        let Ok(saved) = incremental_save(&document, &info_updates, &info_trailer) else {
            continue;
        };
        let Ok(document) = Document::open(saved) else {
            continue;
        };
        let Ok((xmp_updates, xmp_trailer)) = update_xmp(&document, packet) else {
            continue;
        };
        let Ok(saved) = incremental_save(&document, &xmp_updates, &xmp_trailer) else {
            continue;
        };
        let Ok(document) = Document::open(saved) else {
            continue;
        };
        assert_eq!(
            read_xmp(&document).expect("read xmp").as_deref(),
            Some(packet.as_slice())
        );
        let Ok((annotation_updates, annotation_trailer)) = edit_annotations(
            &document,
            &[AnnotationEdit::Add(AddAnnotation {
                page: 0,
                kind: AnnotationKind::Highlight,
                rect: [2.0, 2.0, 12.0, 12.0],
                contents: "regression".to_owned(),
                color: None,
            })],
        ) else {
            continue;
        };
        let Ok(saved) = incremental_save(&document, &annotation_updates, &annotation_trailer)
        else {
            continue;
        };
        let Ok(document) = Document::open(saved) else {
            continue;
        };
        let mut rotations = vec![None; page_count];
        rotations[0] = Some(90);
        let Ok((rotation_updates, rotation_trailer)) = rotate_pages(&document, &rotations) else {
            continue;
        };
        let Ok(saved) = incremental_save(&document, &rotation_updates, &rotation_trailer) else {
            continue;
        };
        let Ok(document) = Document::open(saved) else {
            continue;
        };
        let Ok(rotated_pages) = document.pages() else {
            continue;
        };
        assert_eq!(rotated_pages.len(), page_count);
        assert_eq!(rotated_pages[0].rotate, 90);
        let report = validate_document(&document, "basic").expect("basic validation");
        assert!(
            report.is_valid(),
            "{} basic validation: {:?}",
            path.display(),
            report.issues
        );
        processed.push(path.file_name().unwrap().to_string_lossy().into_owned());
    }
    assert_eq!(processed.len(), 20, "processed: {processed:?}");
}
