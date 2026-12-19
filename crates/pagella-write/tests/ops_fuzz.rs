//! Deterministic random-operation fuzz over writer edit paths.

use pagella_pdf::Document;
use pagella_write::{
    AddAnnotation, AnnotationEdit, AnnotationKind, InfoEdit, edit_annotations, incremental_save,
    remove_xmp, rotate_pages, update_info, update_xmp,
};

fn sample_pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 16
}

#[test]
fn random_writer_operations_256_seeds_4096_steps() {
    let kinds = [
        AnnotationKind::Text,
        AnnotationKind::FreeText,
        AnnotationKind::Highlight,
        AnnotationKind::Stamp,
    ];
    let mut steps = 0usize;
    for seed in 1u64..=256 {
        let mut state = seed;
        let mut current = sample_pdf();
        let mut annotation_count = 0usize;
        for step in 0..16 {
            let op = next(&mut state) % 7;
            let context = format!("seed {seed} step {step} op {op}");
            let document = Document::open(current.clone()).expect(&context);
            let (updates, trailer) = match op {
                0 => {
                    let mut info = InfoEdit::default();
                    info.entries
                        .push(("Title".to_owned(), format!("fuzz-{seed}-{step}")));
                    update_info(&document, &info).expect(&context)
                }
                1 => {
                    let packet = format!(
                        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><fuzz>{seed}-{step}</fuzz></rdf:RDF></x:xmpmeta>"#
                    );
                    update_xmp(&document, packet.as_bytes()).expect(&context)
                }
                2 => remove_xmp(&document).expect(&context),
                3 => {
                    let rotations = [Some(((next(&mut state) % 4) * 90) as i32)];
                    rotate_pages(&document, &rotations).expect(&context)
                }
                4 => {
                    let kind = kinds[(next(&mut state) % 4) as usize];
                    let x = (next(&mut state) % 100) as f64;
                    let y = (next(&mut state) % 50) as f64;
                    let w = 10.0 + (next(&mut state) % 40) as f64;
                    let h = 5.0 + (next(&mut state) % 20) as f64;
                    annotation_count += 1;
                    edit_annotations(
                        &document,
                        &[AnnotationEdit::Add(AddAnnotation {
                            page: 0,
                            kind,
                            rect: [x, y, x + w, y + h],
                            contents: format!("note-{seed}-{step}"),
                            color: Some([
                                (next(&mut state) % 100) as f64 / 100.0,
                                (next(&mut state) % 100) as f64 / 100.0,
                                (next(&mut state) % 100) as f64 / 100.0,
                            ]),
                        })],
                    )
                    .expect(&context)
                }
                5 if annotation_count > 0 => {
                    let index = (next(&mut state) as usize) % annotation_count;
                    annotation_count -= 1;
                    edit_annotations(&document, &[AnnotationEdit::Delete { page: 0, index }])
                        .expect(&context)
                }
                6 if annotation_count > 0 => {
                    let index = (next(&mut state) as usize) % annotation_count;
                    let x = (next(&mut state) % 100) as f64;
                    let y = (next(&mut state) % 50) as f64;
                    edit_annotations(
                        &document,
                        &[AnnotationEdit::Update {
                            page: 0,
                            index,
                            rect: Some([x, y, x + 30.0, y + 15.0]),
                            contents: Some(format!("updated-{seed}-{step}")),
                            color: None,
                        }],
                    )
                    .expect(&context)
                }
                _ => {
                    annotation_count += 1;
                    edit_annotations(
                        &document,
                        &[AnnotationEdit::Add(AddAnnotation {
                            page: 0,
                            kind: AnnotationKind::Text,
                            rect: [1.0, 1.0, 20.0, 20.0],
                            contents: "fallback".to_owned(),
                            color: None,
                        })],
                    )
                    .expect(&context)
                }
            };
            current = incremental_save(&document, &updates, &trailer).expect(&context);
            let reopened = Document::open(current.clone()).expect(&context);
            assert_eq!(reopened.page_count().expect(&context), 1, "{context}");
            steps += 1;
        }
    }
    assert_eq!(steps, 4096);
}
