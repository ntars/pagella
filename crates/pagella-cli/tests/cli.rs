//! Integration tests for the `pagella` binary contract.

use std::process::{Command, Output};

use serde_json::Value;

fn pagella(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pagella"))
        .args(args)
        .output()
        .expect("pagella binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn version_prints_true_source() {
    let output = pagella(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        format!("pagella {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn top_level_help_lists_commands() {
    let output = pagella(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    for command in [
        "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split", "models",
        "bench", "serve", "tag", "sbom",
    ] {
        assert!(text.contains(command), "help missing `{command}`:\n{text}");
    }
}

#[test]
fn no_args_prints_help() {
    let output = pagella(&[]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("USAGE:"));
}

#[test]
fn every_subcommand_has_help() {
    for command in [
        "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split", "models",
        "bench", "serve",
    ] {
        let output = pagella(&[command, "--help"]);
        assert_eq!(output.status.code(), Some(0), "`{command} --help`");
        assert!(
            stdout(&output).contains("USAGE:"),
            "`{command} --help` missing usage"
        );
    }
}

#[test]
fn bench_smoke_json_is_valid() {
    let output = pagella(&["bench", "--suite", "smoke", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert_eq!(text.lines().count(), 1, "compact JSON is one line");
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["schema"], "pagella.bench/v1");
    assert_eq!(value["suite"], "smoke");
    assert_eq!(value["tool"]["name"], "pagella");
    assert_eq!(value["tool"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(value["machine"]["os"].is_string());
    assert!(value["machine"]["arch"].is_string());
    assert!(value["started_at"].is_string());
    let cases = value["cases"].as_array().expect("cases array");
    assert!(!cases.is_empty());
    assert!(cases.iter().all(|case| case["passed"] == true));
    let metrics = value["metrics"].as_array().expect("metrics array");
    assert!(metrics.iter().any(|metric| metric["name"] == "pass_rate"));
}

#[test]
fn bench_pretty_json_is_valid() {
    let output = pagella(&["bench", "--suite", "smoke", "--pretty"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains('\n'));
    let value: Value = serde_json::from_str(&text).expect("valid pretty JSON");
    assert_eq!(value["suite"], "smoke");
}

#[test]
fn bench_human_output_works() {
    let output = pagella(&["bench", "--suite", "smoke"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains("pagella bench — suite smoke"));
    assert!(text.contains("metrics:"));
}

#[test]
fn bench_list_names_suites() {
    let output = pagella(&["bench", "--list"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("smoke"));
}

#[test]
fn bench_missing_suite_is_usage_error() {
    let output = pagella(&["bench", "--json"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn bench_unknown_suite_is_usage_error() {
    let output = pagella(&["bench", "--suite", "does-not-exist", "--json"]);
    assert_eq!(output.status.code(), Some(2));
    // --json errors now emit a machine-readable payload on stdout.
    let value: Value = serde_json::from_str(&stdout(&output)).expect("json error payload");
    assert_eq!(value["error"]["code"], "E2");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("unknown benchmark suite")
    );
}

#[test]
fn unimplemented_command_is_runtime_error() {
    let output = pagella(&["render", "in.pdf", "-o", "out"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn unknown_command_is_usage_error() {
    let output = pagella(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
}

fn sample_pdf_bytes() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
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

#[test]
fn edit_info_uses_incremental_save_and_reopens() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    let original = sample_pdf_bytes();
    std::fs::write(&input, &original).expect("write input");
    std::fs::write(&ops, r#"{"info":{"Title":"CLI 测试","Author":"Pagella"}}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input path"),
        "--ops",
        ops.to_str().expect("ops path"),
        "-o",
        output.to_str().expect("output path"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let saved = std::fs::read(&output).expect("saved output");
    assert!(saved.starts_with(&original));
    let reopened = pagella_pdf::Document::open(saved).expect("reopen edited pdf");
    assert_eq!(reopened.page_count().expect("page count"), 1);
    let info_ref = reopened.trailer.get("Info").expect("Info reference");
    let info = reopened
        .resolve(info_ref)
        .as_dict_like()
        .cloned()
        .expect("Info dictionary");
    assert_eq!(
        info.get("Author").and_then(|value| value.as_bytes()),
        Some(&b"Pagella"[..])
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_rotate_updates_page_rotation() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-rotate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    std::fs::write(&ops, r#"{"rotate":[90]}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input path"),
        "--ops",
        ops.to_str().expect("ops path"),
        "-o",
        output.to_str().expect("output path"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened = pagella_pdf::Document::open(std::fs::read(&output).expect("saved output"))
        .expect("reopen rotated pdf");
    let pages = reopened.pages().expect("pages");
    assert_eq!(pages[0].rotate, 90);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_pages_selects_pages() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-pages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    std::fs::write(&ops, r#"{"pages":[1]}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input path"),
        "--ops",
        ops.to_str().expect("ops path"),
        "-o",
        output.to_str().expect("output path"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened = pagella_pdf::Document::open(std::fs::read(&output).expect("saved output"))
        .expect("reopen selected pdf");
    assert_eq!(reopened.page_count().expect("page count"), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_and_split_round_trip_pages() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-merge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let a = dir.join("a.pdf");
    let b = dir.join("b.pdf");
    let merged = dir.join("merged.pdf");
    let split_dir = dir.join("split");
    std::fs::write(&a, sample_pdf_bytes()).expect("write a");
    std::fs::write(&b, sample_pdf_bytes()).expect("write b");
    let result = pagella(&[
        "merge",
        a.to_str().expect("a"),
        b.to_str().expect("b"),
        "-o",
        merged.to_str().expect("merged"),
    ]);
    assert_eq!(result.status.code(), Some(0));
    let document = pagella_pdf::Document::open(std::fs::read(&merged).expect("merged bytes"))
        .expect("open merged");
    assert_eq!(document.page_count().expect("count"), 2);
    let result = pagella(&[
        "split",
        merged.to_str().expect("merged"),
        "--pages",
        "1,2",
        "-o",
        split_dir.to_str().expect("split dir"),
    ]);
    assert_eq!(result.status.code(), Some(0));
    assert!(split_dir.join("page-1.pdf").exists());
    assert!(split_dir.join("page-2.pdf").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn validate_basic_and_pdfa_profiles() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-validate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let basic = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "basic",
    ]);
    assert_eq!(basic.status.code(), Some(0), "stdout: {}", stdout(&basic));
    assert!(stdout(&basic).contains("status: valid"));
    let pdfa = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "pdfa",
    ]);
    assert_eq!(pdfa.status.code(), Some(3));
    assert!(stdout(&pdfa).contains("pdfa.metadata"));
    let unknown = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "nope",
    ]);
    assert_eq!(unknown.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

fn form_pdf_bytes() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 110 30] /V () >>",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

#[test]
fn edit_form_fills_text_field() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-form-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, form_pdf_bytes()).expect("write input");
    std::fs::write(&ops, r#"{"form":{"name":"Alice"}}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened =
        pagella_pdf::Document::open(std::fs::read(&output).expect("saved")).expect("reopen");
    let fields = pagella_write::read_form_fields(&reopened).expect("fields");
    assert_eq!(fields[0].value, "Alice");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_inserts_pages_from_another_file() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-insert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let source = dir.join("source.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    std::fs::write(&source, sample_pdf_bytes()).expect("write source");
    std::fs::write(&ops, r#"{"insert":[{"after":0,"file":"source.pdf"}]}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened =
        pagella_pdf::Document::open(std::fs::read(&output).expect("saved")).expect("reopen");
    assert_eq!(reopened.page_count().expect("count"), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_adds_and_deletes_annotations() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-annot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let add_ops = dir.join("add.json");
    let update_ops = dir.join("update.json");
    let delete_ops = dir.join("delete.json");
    let first = dir.join("first.pdf");
    let updated = dir.join("updated.pdf");
    let second = dir.join("second.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    std::fs::write(
        &add_ops,
        r#"{"annotations":[{"action":"add","page":1,"kind":"highlight","rect":[10,20,80,32],"contents":"important"},{"action":"add","page":1,"kind":"free_text","rect":[100,40,180,70],"contents":"note here","color":[1,1,0.7]}]}"#,
    )
    .expect("write add ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        add_ops.to_str().expect("add ops"),
        "-o",
        first.to_str().expect("first"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened =
        pagella_pdf::Document::open(std::fs::read(&first).expect("first bytes")).expect("reopen");
    let page = reopened.get_object(3).expect("page");
    let annots = page
        .as_dict_like()
        .and_then(|dict| dict.get("Annots"))
        .map(|value| reopened.resolve(value))
        .and_then(|object| {
            object
                .as_array()
                .map(<[pagella_pdf::object::Object]>::to_vec)
        })
        .expect("annots");
    assert_eq!(annots.len(), 2);
    assert_eq!(
        reopened
            .resolve(&annots[1])
            .as_dict_like()
            .and_then(|dict| dict.get_name("Subtype")),
        Some("FreeText")
    );
    std::fs::write(
        &update_ops,
        r#"{"annotations":[{"action":"update","page":1,"index":1,"rect":[110,45,190,75],"contents":"updated note","color":[1,1,1]}]}"#,
    )
    .expect("write update ops");
    let result = pagella(&[
        "edit",
        first.to_str().expect("first"),
        "--ops",
        update_ops.to_str().expect("update ops"),
        "-o",
        updated.to_str().expect("updated"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened = pagella_pdf::Document::open(std::fs::read(&updated).expect("updated bytes"))
        .expect("reopen updated");
    let page = reopened.get_object(3).expect("page after update");
    let annots = page
        .as_dict_like()
        .and_then(|dict| dict.get("Annots"))
        .map(|value| reopened.resolve(value))
        .and_then(|object| {
            object
                .as_array()
                .map(<[pagella_pdf::object::Object]>::to_vec)
        })
        .expect("annots after update");
    assert_eq!(
        reopened
            .resolve(&annots[1])
            .as_dict_like()
            .and_then(|dict| dict.get("Contents"))
            .and_then(|value| match value {
                pagella_pdf::object::Object::String(bytes) => {
                    Some(String::from_utf8_lossy(bytes).into_owned())
                }
                _ => None,
            }),
        Some("updated note".to_owned())
    );
    std::fs::write(
        &delete_ops,
        r#"{"annotations":[{"action":"delete","page":1,"index":0}]}"#,
    )
    .expect("write delete ops");
    let result = pagella(&[
        "edit",
        updated.to_str().expect("updated"),
        "--ops",
        delete_ops.to_str().expect("delete ops"),
        "-o",
        second.to_str().expect("second"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened =
        pagella_pdf::Document::open(std::fs::read(&second).expect("second bytes")).expect("reopen");
    let page = reopened.get_object(3).expect("page after delete");
    let annots = page
        .as_dict_like()
        .and_then(|dict| dict.get("Annots"))
        .map(|value| reopened.resolve(value))
        .and_then(|object| {
            object
                .as_array()
                .map(<[pagella_pdf::object::Object]>::to_vec)
        })
        .expect("annots after delete");
    assert_eq!(annots.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_sets_and_removes_xmp_metadata() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-xmp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let set_ops = dir.join("set.json");
    let remove_ops = dir.join("remove.json");
    let with_xmp = dir.join("with_xmp.pdf");
    let without_xmp = dir.join("without_xmp.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></x:xmpmeta>"#;
    let json_packet = packet.replace('"', "\\\"");
    std::fs::write(&set_ops, format!(r#"{{"xmp":"{json_packet}"}}"#)).expect("write set ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        set_ops.to_str().expect("set ops"),
        "-o",
        with_xmp.to_str().expect("with xmp"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened = pagella_pdf::Document::open(std::fs::read(&with_xmp).expect("with xmp bytes"))
        .expect("reopen");
    let read = pagella_write::read_xmp(&reopened)
        .expect("read xmp")
        .expect("xmp present");
    assert_eq!(String::from_utf8_lossy(&read), packet);
    std::fs::write(&remove_ops, r#"{"remove_xmp":true}"#).expect("write remove ops");
    let result = pagella(&[
        "edit",
        with_xmp.to_str().expect("with xmp"),
        "--ops",
        remove_ops.to_str().expect("remove ops"),
        "-o",
        without_xmp.to_str().expect("without xmp"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reopened =
        pagella_pdf::Document::open(std::fs::read(&without_xmp).expect("without xmp bytes"))
            .expect("reopen removed");
    assert_eq!(
        pagella_write::read_xmp(&reopened).expect("read removed"),
        None
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn render_supports_png_and_raw_rgb_output() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-render-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let png_dir = dir.join("png");
    let raw_dir = dir.join("raw");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let result = pagella(&[
        "render",
        input.to_str().expect("input"),
        "-o",
        png_dir.to_str().expect("png dir"),
        "--dpi",
        "72",
        "--page",
        "1",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let png_bytes = std::fs::read(png_dir.join("page-0001.png")).expect("png bytes");
    let (width, height, png_rgb) = pagella_render::png::decode_rgb(&png_bytes).expect("decode png");

    let result = pagella(&[
        "render",
        input.to_str().expect("input"),
        "-o",
        raw_dir.to_str().expect("raw dir"),
        "--dpi",
        "72",
        "--page",
        "1",
        "--format",
        "raw",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let raw_rgb = std::fs::read(raw_dir.join("page-0001.rgb")).expect("raw bytes");
    assert_eq!(raw_rgb.len(), width * height * 3);
    assert_eq!(raw_rgb, png_rgb);

    let jpeg_dir = dir.join("jpeg");
    let result = pagella(&[
        "render",
        input.to_str().expect("input"),
        "-o",
        jpeg_dir.to_str().expect("jpeg dir"),
        "--dpi",
        "72",
        "--page",
        "1",
        "--format=jpeg",
        "--quality=90",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let jpeg_bytes = std::fs::read(jpeg_dir.join("page-0001.jpg")).expect("jpeg bytes");
    assert_eq!(&jpeg_bytes[..2], &[0xFF, 0xD8]);
    let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(&jpeg_bytes));
    let decoded = decoder.decode().expect("decode jpeg");
    let info = decoder.info().expect("jpeg info");
    assert_eq!((info.width as usize, info.height as usize), (width, height));
    assert_eq!(decoded.len(), width * height * 3);
    let center = (height / 2 * width + width / 2) * 3;
    assert!(decoded[center] > 240 && decoded[center + 1] > 240 && decoded[center + 2] > 240);

    let bad = pagella(&[
        "render",
        input.to_str().expect("input"),
        "-o",
        dir.join("bad").to_str().expect("bad dir"),
        "--format=webp",
    ]);
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

fn two_page_content_pdf() -> Vec<u8> {
    let page_one = b"0 0 1 rg 10 10 60 60 re f\n";
    let page_two = b"1 0 0 rg 20 20 40 40 re f\n";
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 4 0 R >>"
            .to_vec(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            page_one.len(),
            String::from_utf8_lossy(page_one)
        )
        .into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 6 0 R >>"
            .to_vec(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            page_two.len(),
            String::from_utf8_lossy(page_two)
        )
        .into_bytes(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

fn render_page_rgb(document: &pagella_pdf::Document, page_index: usize) -> (usize, usize, Vec<u8>) {
    let pages = document.pages().expect("pages");
    let image = pagella_render::render_page(document, &pages[page_index], 72.0).expect("render");
    (image.width, image.height, image.rgb)
}

#[test]
fn edit_round_trip_preserves_untouched_page_pixels() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-roundtrip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let edited = dir.join("edited.pdf");
    std::fs::write(&input, two_page_content_pdf()).expect("write input");
    let before = pagella_pdf::Document::open(std::fs::read(&input).expect("input bytes"))
        .expect("open input");
    let before_page_one = render_page_rgb(&before, 0);
    let before_page_two = render_page_rgb(&before, 1);
    assert!(
        before_page_one
            .2
            .iter()
            .any(|byte| *byte != before_page_one.2[0])
    );

    let ops_json = serde_json::json!({
        "info": {"Title": "round trip"},
        "xmp": "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>",
        "annotations": [
            {"action": "add", "page": 2, "kind": "highlight", "rect": [10, 10, 60, 60], "contents": "note"}
        ]
    });
    std::fs::write(&ops, ops_json.to_string()).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        edited.to_str().expect("edited"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let after = pagella_pdf::Document::open(std::fs::read(&edited).expect("edited bytes"))
        .expect("open edited");
    assert_eq!(after.pages().expect("pages").len(), 2);
    let after_page_one = render_page_rgb(&after, 0);
    let after_page_two = render_page_rgb(&after, 1);
    assert_eq!(after_page_one.0, before_page_one.0);
    assert_eq!(after_page_one.1, before_page_one.1);
    assert_eq!(
        after_page_one.2, before_page_one.2,
        "untouched page pixel diff must be 0"
    );
    assert_ne!(
        after_page_two.2, before_page_two.2,
        "edited page should re-render with annotation"
    );
    let _ = std::fs::remove_dir_all(dir);
}

fn text_pdf_bytes() -> Vec<u8> {
    let content = b"BT /F1 12 Tf 10 20 Td (Hello) Tj ET";
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            String::from_utf8_lossy(content)
        )
        .into_bytes(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn text_command_extracts_plain_text_and_json_coordinates() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-text-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, text_pdf_bytes()).expect("write input");
    let plain = pagella(&["text", input.to_str().expect("input")]);
    assert_eq!(
        plain.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(stdout(&plain).trim(), "Hello");

    let json_output = pagella(&["text", input.to_str().expect("input"), "--json"]);
    assert_eq!(json_output.status.code(), Some(0));
    let value: Value = serde_json::from_str(&stdout(&json_output)).expect("json");
    assert_eq!(value["schema"], "pagella.text/v1");
    let page = &value["pages"][0];
    assert_eq!(page["page"], 1);
    assert_eq!(page["width"], 200.0);
    assert_eq!(page["height"], 100.0);
    let span = &page["spans"][0];
    assert_eq!(span["text"], "Hello");
    assert_eq!(span["font"], "F1");
    assert_eq!(span["font_size"], 12.0);
    assert_eq!(span["baseline"], serde_json::json!([10.0, 20.0]));
    assert_eq!(span["bbox"].as_array().expect("bbox").len(), 4);
    assert_eq!(span["render_mode"], 0);

    let page_two = pagella(&["text", input.to_str().expect("input"), "--page=2"]);
    assert_eq!(page_two.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_adds_text_block_and_embeds_png_image() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-content-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");

    let text_ops = dir.join("text.json");
    std::fs::write(
        &text_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"World"}}"#,
    )
    .expect("write text ops");
    let text_out = dir.join("text.pdf");
    let edited = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        text_ops.to_str().expect("ops"),
        "-o",
        text_out.to_str().expect("out"),
    ]);
    assert_eq!(
        edited.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&edited.stderr)
    );
    let extracted = pagella(&["text", text_out.to_str().expect("text pdf")]);
    assert_eq!(extracted.status.code(), Some(0));
    assert_eq!(stdout(&extracted).trim(), "World");

    let png_path = dir.join("red.png");
    std::fs::write(
        &png_path,
        pagella_render::png::encode_rgb(1, 1, &[255, 0, 0]),
    )
    .expect("png");
    let image_ops = dir.join("image.json");
    std::fs::write(
        &image_ops,
        r#"{"image":{"page":1,"rect":[0,0,100,100],"file":"red.png"}}"#,
    )
    .expect("write image ops");
    let image_out = dir.join("image.pdf");
    let edited = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        image_ops.to_str().expect("ops"),
        "-o",
        image_out.to_str().expect("out"),
    ]);
    assert_eq!(
        edited.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&edited.stderr)
    );
    let document = pagella_pdf::Document::open(std::fs::read(&image_out).expect("image pdf"))
        .expect("open image pdf");
    let (width, height, rgb) = render_page_rgb(&document, 0);
    assert_eq!((width, height), (100, 100));
    let center = (50 * width + 50) * 3;
    assert_eq!(&rgb[center..center + 3], &[255, 0, 0]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_attaches_and_detaches_embedded_files() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-attach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let attach_ops = dir.join("attach.json");
    let detach_ops = dir.join("detach.json");
    let attached = dir.join("attached.pdf");
    let detached = dir.join("detached.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("input");
    std::fs::write(dir.join("notes.txt"), b"hello attachment").expect("notes");
    std::fs::write(dir.join("data.bin"), [1u8, 2, 3, 4]).expect("data");
    std::fs::write(
        &attach_ops,
        r#"{"attach":[{"name":"notes.txt","file":"notes.txt","description":"greeting"},{"name":"data.bin","file":"data.bin"}]}"#,
    )
    .expect("attach ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        attach_ops.to_str().expect("ops"),
        "-o",
        attached.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let document = pagella_pdf::Document::open(std::fs::read(&attached).expect("attached"))
        .expect("open attached");
    let list = pagella_write::list_attachments(&document).expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "data.bin");
    assert_eq!(list[0].size, 4);
    assert_eq!(list[1].name, "notes.txt");
    assert_eq!(list[1].description, "greeting");
    assert_eq!(list[1].size, b"hello attachment".len());

    std::fs::write(&detach_ops, r#"{"detach":["notes.txt"]}"#).expect("detach ops");
    let result = pagella(&[
        "edit",
        attached.to_str().expect("input"),
        "--ops",
        detach_ops.to_str().expect("ops"),
        "-o",
        detached.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let document = pagella_pdf::Document::open(std::fs::read(&detached).expect("detached"))
        .expect("open detached");
    let list = pagella_write::list_attachments(&document).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "data.bin");
    let _ = std::fs::remove_dir_all(dir);
}

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, options).expect("start zip entry");
            writer.write_all(data).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

#[test]
fn convert_docx_to_pptx_zip_package() {
    let dir = std::env::temp_dir().join(format!("pagella-pptx-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let docx = zip_bytes(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Slides text</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ]);
    let input = dir.join("in.docx");
    let output = dir.join("out.pptx");
    std::fs::write(&input, docx).expect("write docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "pptx stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&output).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slide = String::new();
    {
        use std::io::Read;
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide");
    }
    assert!(slide.contains("Slides text"), "{slide}");
    assert!(archive.by_name("ppt/presentation.xml").is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_docx_epub_ofd_to_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-convert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");

    let docx = zip_bytes(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Converted DOCX</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ]);
    let epub = zip_bytes(&[
        (
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
        ),
        (
            "OEBPS/content.opf",
            br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><metadata><title>CLI Book</title></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#,
        ),
        (
            "OEBPS/ch1.xhtml",
            br#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><body><p>Converted EPUB</p></body></html>"#,
        ),
    ]);
    let ofd = zip_bytes(&[
        (
            "OFD.xml",
            br#"<?xml version="1.0"?><ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>"#,
        ),
        (
            "Doc_0/Document.xml",
            br#"<?xml version="1.0"?><ofd:Document xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Pages><ofd:Page ID="1" BaseLoc="Pages/Page_0/Content.xml"/></ofd:Pages></ofd:Document>"#,
        ),
        (
            "Doc_0/Pages/Page_0/Content.xml",
            br#"<?xml version="1.0"?><ofd:Page xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Content><ofd:Layer><ofd:TextObject ID="2" Boundary="10 20 80 12" Size="12"><ofd:TextCode X="10" Y="32">Converted OFD</ofd:TextCode></ofd:TextObject></ofd:Layer></ofd:Content></ofd:Page>"#,
        ),
    ]);

    for (name, data, marker) in [
        ("sample.docx", docx, "Converted DOCX"),
        ("sample.epub", epub, "Converted EPUB"),
        ("sample.ofd", ofd, "Converted OFD"),
    ] {
        let input = dir.join(name);
        let output = dir.join(format!("{name}.pdf"));
        std::fs::write(&input, data).expect("write input");
        let result = pagella(&[
            "convert",
            input.to_str().expect("input"),
            "-o",
            output.to_str().expect("output"),
        ]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "convert {name} stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let pdf = std::fs::read(&output).expect("read pdf");
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains(marker), "missing {marker} in {name} PDF");
        let parsed = pagella_pdf::Document::open(pdf).expect("parse converted pdf");
        assert!(!parsed.pages().expect("pages").is_empty());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_embeds_media_image_as_pdf_xobject() {
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let dir = std::env::temp_dir().join(format!("pagella-convert-image-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let docx = zip_bytes(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Image doc</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wp:docPr id="1" name="Pic" descr="Tiny"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#,
        ),
        ("word/media/pic.png", TINY_PNG),
    ]);
    let input = dir.join("image.docx");
    let output = dir.join("image.pdf");
    std::fs::write(&input, docx).expect("write input");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "convert image docx stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = std::fs::read(&output).expect("read pdf");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/XObject << /Im1"));
    assert!(text.contains("/Subtype /Image"));
    assert!(text.contains("/Im1 Do"));
    let parsed = pagella_pdf::Document::open(pdf).expect("parse converted pdf");
    assert_eq!(parsed.pages().expect("pages").len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn math_latex_writes_formula_pdf_with_primitives() {
    let dir = std::env::temp_dir().join(format!("pagella-math-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let output = dir.join("formula.pdf");
    let result = pagella(&[
        "math",
        r"\frac{a}{b}",
        "-o",
        output.to_str().expect("output"),
        "--math",
        "latex",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "math stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = std::fs::read(&output).expect("read formula pdf");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("(a) Tj"), "missing numerator in {text}");
    assert!(text.contains("(b) Tj"), "missing denominator in {text}");
    assert!(text.contains(" l S Q"), "missing fraction line in {text}");
    let parsed = pagella_pdf::Document::open(pdf).expect("parse formula pdf");
    assert_eq!(parsed.pages().expect("pages").len(), 1);
    let bad = pagella(&[
        "math",
        r"\frac{a}{b}",
        "-o",
        output.to_str().expect("output"),
        "--math",
        "bad",
    ]);
    assert_ne!(bad.status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn models_pull_verifies_hash_and_populates_cache() {
    let dir = std::env::temp_dir().join(format!("pagella-models-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let source = dir.join("demo.bin");
    std::fs::write(&source, b"abc").expect("write source");
    let manifest = dir.join("manifest.tsv");
    std::fs::write(
        &manifest,
        "demo\tdemo.bin\tba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\t3\tMIT\n",
    )
    .expect("write manifest");
    let cache = dir.join("cache");
    let result = pagella(&[
        "models",
        "pull",
        "demo",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
        "--source",
        source.to_str().expect("source"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "models pull stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        std::fs::read(cache.join("demo.bin")).expect("cached"),
        b"abc"
    );
    assert!(stdout(&result).contains("demo.bin"));
    let bad_manifest = dir.join("bad.tsv");
    std::fs::write(
        &bad_manifest,
        "demo\tdemo.bin\t0000000000000000000000000000000000000000000000000000000000000000\t3\tMIT\n",
    )
    .expect("write bad manifest");
    let bad = pagella(&[
        "models",
        "pull",
        "demo",
        "--manifest",
        bad_manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
        "--source",
        source.to_str().expect("source"),
    ]);
    assert_ne!(bad.status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ocr_json_fixture_writes_markdown_with_coordinates() {
    let dir = std::env::temp_dir().join(format!("pagella-ocr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let input = dir.join("ocr.json");
    std::fs::write(
        &input,
        r#"{
            "width": 595.0,
            "height": 842.0,
            "blocks": [
                {"kind":"text","bbox":[10,10,100,20],"lines":[{"text":"你好世界","bbox":[10,10,100,20],"font_size":12}]},
                {"kind":"formula","bbox":[10,40,100,20],"text":"a^2+b^2","display":true},
                {"kind":"table","bbox":[10,80,200,40],"rows":1,"columns":2,"lines":[
                    {"text":"列一","bbox":[10,80,40,12]},
                    {"text":"列二","bbox":[80,80,40,12]}
                ]}
            ]
        }"#,
    )
    .expect("write input");
    let output = dir.join("out.md");
    let result = pagella(&[
        "ocr",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
        "--coordinates",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "ocr stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let markdown = std::fs::read_to_string(&output).expect("read markdown");
    assert!(markdown.contains("你好世界"));
    assert!(markdown.contains("$$\na^2+b^2\n$$"));
    assert!(markdown.contains("| 列一 | 列二 |"));
    assert!(markdown.contains("<!-- bbox: 10,10,100,20 -->"));
    let pdf = dir.join("scan.pdf");
    std::fs::write(&pdf, b"%PDF-1.4\n").expect("write pdf");
    let unsupported = pagella(&[
        "ocr",
        pdf.to_str().expect("pdf"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_ne!(unsupported.status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ocr_json_output_round_trips_pages_and_blocks() {
    let dir = std::env::temp_dir().join(format!("pagella-ocr-json-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let input = dir.join("ocr.json");
    std::fs::write(
        &input,
        r#"{
            "width": 595.0,
            "height": 842.0,
            "blocks": [
                {"kind":"text","bbox":[10,10,100,20],"lines":[{"text":"你好世界","bbox":[10,10,100,20],"font_size":12}]},
                {"kind":"formula","bbox":[10,40,100,20],"text":"a^2+b^2","display":true}
            ]
        }"#,
    )
    .expect("write input");
    let output = dir.join("out.json");
    let result = pagella(&[
        "ocr",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
        "--json",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "ocr json stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(&output).expect("read json")).expect("parse");
    assert_eq!(report["schema"], "pagella.ocr/v1");
    assert_eq!(
        report["pages"][0]["blocks"][0]["lines"][0]["text"],
        "你好世界"
    );
    assert_eq!(report["pages"][0]["blocks"][1]["kind"], "formula");
    assert_eq!(report["pages"][0]["blocks"][1]["text"], "a^2+b^2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_ocr_json_to_pdf_preserves_text_and_formula() {
    let dir = std::env::temp_dir().join(format!("pagella-convert-ocr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let input = dir.join("ocr.json");
    std::fs::write(
        &input,
        r#"{
            "width": 595.0,
            "height": 842.0,
            "blocks": [
                {"kind":"text","bbox":[72,72,300,20],"lines":[{"text":"OCR PDF","bbox":[72,72,300,20],"font_size":12}]},
                {"kind":"formula","bbox":[72,110,100,20],"text":"a","display":true}
            ]
        }"#,
    )
    .expect("write json");
    let output = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "convert OCR stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = std::fs::read(&output).expect("read pdf");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("OCR PDF"), "missing OCR text in PDF");
    assert!(text.contains("(a) Tj"), "missing OCR formula in PDF");
    let parsed = pagella_pdf::Document::open(pdf).expect("parse converted pdf");
    assert_eq!(parsed.pages().expect("pages").len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edit_replaces_existing_text_bytes() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-replace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let add_ops = dir.join("add.json");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Hello"}}"#,
    )
    .expect("add ops");
    let added = dir.join("added.pdf");
    let edited = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        add_ops.to_str().expect("ops"),
        "-o",
        added.to_str().expect("out"),
    ]);
    assert_eq!(edited.status.code(), Some(0));
    let replace_ops = dir.join("replace.json");
    std::fs::write(
        &replace_ops,
        r#"{"replace_text":{"page":1,"target":"Hello","replacement":"World"}}"#,
    )
    .expect("replace ops");
    let replaced = dir.join("replaced.pdf");
    let edited = pagella(&[
        "edit",
        added.to_str().expect("input"),
        "--ops",
        replace_ops.to_str().expect("ops"),
        "-o",
        replaced.to_str().expect("out"),
    ]);
    assert_eq!(
        edited.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&edited.stderr)
    );
    let extracted = pagella(&["text", replaced.to_str().expect("pdf")]);
    assert_eq!(extracted.status.code(), Some(0));
    assert_eq!(stdout(&extracted).trim(), "World");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_reflow_error_rejects_overflowing_replacement() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-reflow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let add_ops = dir.join("add.json");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Hello"}}"#,
    )
    .expect("add ops");
    let added = dir.join("added.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            input.to_str().expect("input"),
            "--ops",
            add_ops.to_str().expect("ops"),
            "-o",
            added.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let ops = dir.join("replace.json");
    std::fs::write(
        &ops,
        format!(
            "{{\"replace_text\":{{\"page\":1,\"target\":\"Hello\",\"replacement\":\"{}\"}}}}",
            "W".repeat(100)
        ),
    )
    .expect("replace ops");
    let output = dir.join("out.pdf");
    let rejected = pagella(&[
        "edit",
        added.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "--reflow",
        "error",
        "-o",
        output.to_str().expect("out"),
    ]);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("exceeds available width"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ocr_pdf_uses_embedded_text_when_no_recognition_model() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-ocr-pdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("input pdf");
    let ops = dir.join("ops.json");
    std::fs::write(
        &ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Hello PDF OCR"}}"#,
    )
    .expect("ops");
    let edited = dir.join("edited.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            input.to_str().expect("input"),
            "--ops",
            ops.to_str().expect("ops"),
            "-o",
            edited.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let output = dir.join("out.md");
    let result = pagella(&[
        "ocr",
        edited.to_str().expect("pdf"),
        "-o",
        output.to_str().expect("md"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let markdown = std::fs::read_to_string(&output).expect("markdown");
    assert!(markdown.contains("Hello PDF OCR"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_pdf_uses_embedded_text_through_ocr_to_ir() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-convert-pdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("input pdf");
    let ops = dir.join("ops.json");
    std::fs::write(
        &ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"PDF"}}"#,
    )
    .expect("ops");
    let edited = dir.join("edited.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            input.to_str().expect("input"),
            "--ops",
            ops.to_str().expect("ops"),
            "-o",
            edited.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let output = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        edited.to_str().expect("input"),
        "-o",
        output.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let extracted = pagella(&["text", output.to_str().expect("pdf")]);
    assert_eq!(extracted.status.code(), Some(0));
    assert_eq!(stdout(&extracted).trim(), "PDF");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bench_ocr_suite_outputs_json_report() {
    let list = pagella(&["bench", "--list"]);
    assert_eq!(list.status.code(), Some(0));
    assert!(stdout(&list).lines().any(|line| line == "ocr"));

    let report = pagella(&["bench", "--suite", "ocr", "--json"]);
    assert_eq!(
        report.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    let value: serde_json::Value =
        serde_json::from_str(stdout(&report).trim()).expect("bench JSON");
    assert_eq!(value["suite"], "ocr");
    let cases = value["cases"].as_array().expect("cases").len();
    assert!(cases >= 8, "ocr suite cases: {cases}");
    assert_eq!(value["metrics"][1]["name"], "cases_passed");
    assert_eq!(value["metrics"][1]["value"], cases as f64);
}

#[test]
fn edit_removes_existing_text_bytes() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-remove-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let add_ops = dir.join("add.json");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Remove"}}"#,
    )
    .expect("add ops");
    let added = dir.join("added.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            input.to_str().expect("input"),
            "--ops",
            add_ops.to_str().expect("ops"),
            "-o",
            added.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let ops = dir.join("remove.json");
    std::fs::write(&ops, r#"{"remove_text":{"page":1,"target":"Remove"}}"#).expect("remove ops");
    let output = dir.join("out.pdf");
    let result = pagella(&[
        "edit",
        added.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let extracted = pagella(&["text", output.to_str().expect("pdf")]);
    assert_eq!(extracted.status.code(), Some(0));
    assert_eq!(stdout(&extracted).trim(), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn models_verify_rechecks_cached_model_and_prints_license() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-verify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let source = dir.join("demo.bin");
    std::fs::write(&source, b"abc").expect("source");
    let manifest = dir.join("manifest.tsv");
    std::fs::write(
        &manifest,
        format!(
            "demo\tdemo.bin\t{}\t3\tMIT\t{}\n",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            source.display()
        ),
    )
    .expect("manifest");
    let cache = dir.join("cache");
    let pulled = pagella(&[
        "models",
        "pull",
        "demo",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
    ]);
    assert_eq!(pulled.status.code(), Some(0));
    let verified = pagella(&[
        "models",
        "verify",
        "demo",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
    ]);
    assert_eq!(verified.status.code(), Some(0));
    assert!(stdout(&verified).contains("license=MIT"));
    std::fs::write(cache.join("demo.bin"), b"bad").expect("corrupt cache");
    let failed = pagella(&[
        "models",
        "verify",
        "demo",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
    ]);
    assert_eq!(failed.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_reflow_shrink_fits_overflowing_replacement() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-shrink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let add_ops = dir.join("add.json");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[70,20],"size":12,"text":"Hi"}}"#,
    )
    .expect("add ops");
    let added = dir.join("added.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            input.to_str().expect("input"),
            "--ops",
            add_ops.to_str().expect("ops"),
            "-o",
            added.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let ops = dir.join("replace.json");
    std::fs::write(
        &ops,
        r#"{"replace_text":{"page":1,"target":"Hi","replacement":"Longer text"}}"#,
    )
    .expect("replace ops");
    let output = dir.join("out.pdf");
    let result = pagella(&[
        "edit",
        added.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "--reflow",
        "shrink",
        "-o",
        output.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let extracted = pagella(&["text", output.to_str().expect("pdf")]);
    let text = stdout(&extracted);
    assert!(text.contains("Longer text"), "text: {text}");
    assert!(!text.contains("Hi"), "text: {text}");
    let bytes = std::fs::read(&output).expect("read output");
    let content = String::from_utf8_lossy(&bytes);
    let smallest_size = content
        .split(" Tf")
        .filter_map(|part| part.split_whitespace().last())
        .filter_map(|token| token.parse::<f64>().ok())
        .fold(f64::INFINITY, f64::min);
    assert!(smallest_size < 8.0, "font sizes did not shrink: {content}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn models_inspect_prints_gguf_tensors_and_metadata() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-inspect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tensors = vec![pagella_understand::gguf::GgufTensor {
        name: "layers.0.weight".to_owned(),
        dims: vec![2, 3],
        data: vec![0.0; 6],
    }];
    let source = dir.join("demo.gguf");
    std::fs::write(
        &source,
        pagella_understand::gguf::write_gguf_f32_multi(&tensors).expect("gguf"),
    )
    .expect("source");
    let digest = pagella_understand::models::sha256_hex(&std::fs::read(&source).expect("read"));
    let manifest = dir.join("manifest.tsv");
    std::fs::write(
        &manifest,
        format!(
            "demo\tdemo.gguf\t{digest}\t{}\tApache-2.0\t{}\n",
            source.metadata().expect("meta").len(),
            source.display()
        ),
    )
    .expect("manifest");
    let cache = dir.join("cache");
    assert_eq!(
        pagella(&[
            "models",
            "pull",
            "demo",
            "--manifest",
            manifest.to_str().expect("manifest"),
            "--cache-dir",
            cache.to_str().expect("cache"),
        ])
        .status
        .code(),
        Some(0)
    );
    let result = pagella(&[
        "models",
        "inspect",
        "demo",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--cache-dir",
        cache.to_str().expect("cache"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let out = stdout(&result);
    assert!(out.contains("license=Apache-2.0"));
    assert!(out.contains("TENSOR layers.0.weight 2x3"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_random_ops_do_not_panic_and_keep_output_readable() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-fuzz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let base = dir.join("base.pdf");
    std::fs::write(&base, sample_pdf_bytes()).expect("base pdf");
    let add_ops = dir.join("add.json");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Fuzz"}}"#,
    )
    .expect("add ops");
    let seeded = dir.join("seeded.pdf");
    assert_eq!(
        pagella(&[
            "edit",
            base.to_str().expect("base"),
            "--ops",
            add_ops.to_str().expect("ops"),
            "-o",
            seeded.to_str().expect("out"),
        ])
        .status
        .code(),
        Some(0)
    );
    let ops_templates = [
        r#"{"info":{"Title":"Fuzz"}}"#,
        r#"{"remove_info":["Title"]}"#,
        r#"{"rotate":[90,null]}"#,
        r#"{"pages":[1]}"#,
        r#"{"text_block":{"page":1,"position":[12,24],"size":9,"text":"Random"}}"#,
        r#"{"remove_text":{"page":1,"target":"Fuzz"}}"#,
        r#"{"replace_text":{"page":1,"target":"Fuzz","replacement":"Fuzz2"}}"#,
        r#"{"form":{}}"#,
        r#"{"xmp":{"dc:title":"Fuzz"}}"#,
    ];
    let mut state = 0x9E37_79B9u64;
    for case in 0..18usize {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let template = ops_templates[(state as usize) % ops_templates.len()];
        let ops = dir.join(format!("ops-{case}.json"));
        std::fs::write(&ops, template).expect("ops");
        let output = dir.join(format!("out-{case}.pdf"));
        let result = pagella(&[
            "edit",
            seeded.to_str().expect("input"),
            "--ops",
            ops.to_str().expect("ops"),
            "-o",
            output.to_str().expect("out"),
        ]);
        let code = result.status.code();
        assert_ne!(code, Some(101), "case {case} panicked: {template}");
        if code == Some(0) {
            let extracted = pagella(&["text", output.to_str().expect("pdf")]);
            assert_eq!(
                extracted.status.code(),
                Some(0),
                "case {case} produced unreadable PDF: {template}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn oracle_suite_and_manifest_cli_work() {
    let list = pagella(&["oracle", "list"]);
    assert_eq!(list.status.code(), Some(0));
    assert!(stdout(&list).lines().any(|line| line == "smoke"));

    let first = pagella(&["oracle", "run", "--suite", "smoke", "--json"]);
    assert_eq!(
        first.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = pagella(&["oracle", "run", "--suite", "smoke", "--json"]);
    assert_eq!(stdout(&first), stdout(&second));
    let reports: serde_json::Value =
        serde_json::from_str(stdout(&first).trim()).expect("oracle reports");
    let reports = reports.as_array().expect("report array");
    assert_eq!(reports.len(), 3);
    assert_eq!(reports[0]["schema"], "pagella-oracle/report@1");
    assert_eq!(reports[0]["verdict"], "pass");

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root")
        .join("corpus/oracle/manifest.json");
    let verified = pagella(&[
        "oracle",
        "verify",
        "--case",
        "smoke-docx",
        "--manifest",
        manifest.to_str().expect("manifest"),
        "--json",
    ]);
    assert_eq!(verified.status.code(), Some(0));
    assert!(stdout(&verified).contains("\"case_id\":\"smoke-docx\""));
}

#[test]
fn oracle_office_suite_reads_corpus_artifacts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let result = pagella(&[
        "oracle",
        "run",
        "--suite",
        "office",
        "--json",
        "--corpus",
        root.join("corpus").to_str().expect("corpus"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reports: serde_json::Value =
        serde_json::from_str(stdout(&result).trim()).expect("office reports");
    let reports = reports.as_array().expect("array");
    assert_eq!(reports.len(), 3);
    assert!(
        reports
            .iter()
            .all(|report| report["suite"] == "office" && report["verdict"] == "pass")
    );
}

// verify_corpus.sh is a POSIX shell script; exercised on Unix CI.
#[cfg(unix)]
#[test]
fn corpus_verification_script_checks_manifest() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let output = std::process::Command::new("bash")
        .arg(root.join("scripts/verify_corpus.sh"))
        .env("PAGELLA_BIN", env!("CARGO_BIN_EXE_pagella"))
        .output()
        .expect("run verify corpus script");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout_text = String::from_utf8_lossy(&output.stdout);
    assert!(stdout_text.contains("ok smoke-docx"));
    assert!(stdout_text.contains("ok smoke-xlsx"));
    assert!(stdout_text.contains("ok smoke-pptx"));
}

// The oracle adapter runs an executable script directly; use a POSIX
// executable script on Unix (Windows has no shebang execution).
#[cfg(unix)]
#[test]
fn oracle_office_suite_can_use_external_script() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let dir = std::env::temp_dir().join(format!("pagella-oracle-script-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let script = dir.join("oracle.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' '{\"metrics\":{\"structural_pages\":1,\"geometry_max_delta\":0.0,\"pixel_ssim\":1.0}}'\n",
    )
    .expect("script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&script).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).expect("chmod");
    }
    let result = pagella(&[
        "oracle",
        "run",
        "--suite",
        "office",
        "--json",
        "--corpus",
        root.join("corpus").to_str().expect("corpus"),
        "--script",
        script.to_str().expect("script"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reports: serde_json::Value =
        serde_json::from_str(stdout(&result).trim()).expect("script reports");
    assert_eq!(reports.as_array().expect("array").len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn oracle_baseline_renders_markdown_table() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let result = pagella(&[
        "oracle",
        "baseline",
        "--baseline",
        root.join("corpus/oracle/baseline-smoke.json")
            .to_str()
            .expect("baseline"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let table = stdout(&result);
    assert!(table.starts_with("| App | Suite | Case |"));
    assert!(table.contains("| smoke-fixture | smoke | smoke-docx |"));
    assert_eq!(table.lines().count(), 5);
}

#[test]
fn tag_command_adds_pdfua_structure_and_language() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-tag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let result = pagella(&[
        "tag",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
        "--lang",
        "en-US",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stdout: {} stderr: {}",
        stdout(&result),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(stdout(&result).contains("lang=en-US"));
    let validate = pagella(&[
        "validate",
        output.to_str().expect("output"),
        "--profile",
        "pdfua",
    ]);
    let report = stdout(&validate);
    assert!(!report.contains("pdfua.structure"), "report: {report}");
    let missing = pagella(&["tag", input.to_str().expect("input")]);
    assert_eq!(missing.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn serve_rejects_invalid_port() {
    let output = pagella(&["serve", "--port", "not-a-number"]);
    assert_eq!(output.status.code(), Some(2));
    let help = pagella(&["serve", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("--port <port>"));
}

#[test]
fn oracle_diff_emits_unified_json_and_score_row() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-oracle-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let golden = dir.join("golden.json");
    let actual = dir.join("actual.json");
    std::fs::write(&golden, r#"{"pages":[{"lines":[{"y":10.0,"text":"a"}]}]}"#)
        .expect("write golden");
    std::fs::write(&actual, r#"{"pages":[{"lines":[{"y":12.0,"text":"a"}]}]}"#)
        .expect("write actual");
    let json = pagella(&[
        "oracle",
        "diff",
        "--kind",
        "docx",
        "--golden",
        golden.to_str().expect("golden"),
        "--actual",
        actual.to_str().expect("actual"),
        "--json",
    ]);
    assert_eq!(json.status.code(), Some(0));
    let value: Value = serde_json::from_str(&stdout(&json)).expect("json report");
    assert_eq!(value["schema"], "pagella-oracle/diff@1");
    assert_eq!(value["metrics"]["line_y_max_delta"], 2.0);
    let row = pagella(&[
        "oracle",
        "diff",
        "--kind",
        "docx",
        "--golden",
        golden.to_str().expect("golden"),
        "--actual",
        actual.to_str().expect("actual"),
    ]);
    assert_eq!(row.status.code(), Some(0));
    assert!(stdout(&row).starts_with("| docx |"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sbom_command_generates_cyclonedx_json() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let dir = std::env::temp_dir().join(format!("pagella-cli-sbom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let output = dir.join("bom.json");
    let result = pagella(&[
        "sbom",
        "--lock",
        root.join("Cargo.lock").to_str().expect("lock"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bom: Value =
        serde_json::from_slice(&std::fs::read(&output).expect("read bom")).expect("parse bom");
    assert_eq!(bom["bomFormat"], "CycloneDX");
    assert!(bom["components"].as_array().is_some_and(|c| c.len() > 50));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn diff_command_reports_regions_and_heatmap() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let reference_path = dir.join("ref.png");
    let actual_path = dir.join("act.png");
    let width = 16usize;
    let height = 16usize;
    let reference = vec![100u8; width * height * 3];
    let mut actual = reference.clone();
    for y in 0..2usize {
        for x in 0..2usize {
            let index = (y * width + x) * 3;
            actual[index] = 255;
        }
    }
    std::fs::write(
        &reference_path,
        pagella_render::png::encode_rgb(width, height, &reference),
    )
    .expect("write ref");
    std::fs::write(
        &actual_path,
        pagella_render::png::encode_rgb(width, height, &actual),
    )
    .expect("write act");
    let result = pagella(&[
        "diff",
        reference_path.to_str().expect("ref"),
        actual_path.to_str().expect("act"),
        "--regions",
        "--heatmap",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("region x0=0 y0=0 x1=1 y1=1 pixels=4"),
        "{stdout}"
    );
    assert!(stdout.contains('░'), "heatmap line present: {stdout}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn merge_and_split_accept_password_option_for_plain_pdfs() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-merge-pw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let a = dir.join("a.pdf");
    let b = dir.join("b.pdf");
    let merged = dir.join("merged.pdf");
    let split_dir = dir.join("split");
    std::fs::write(&a, sample_pdf_bytes()).expect("write a");
    std::fs::write(&b, sample_pdf_bytes()).expect("write b");
    let result = pagella(&[
        "merge",
        a.to_str().expect("a"),
        b.to_str().expect("b"),
        "-o",
        merged.to_str().expect("merged"),
        "--password",
        "secret",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = pagella(&[
        "split",
        merged.to_str().expect("merged"),
        "--pages",
        "1",
        "-o",
        split_dir.to_str().expect("split dir"),
        "--password",
        "secret",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_accepts_password_option_for_plain_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-edit-pw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    std::fs::write(&ops, br#"{"rotate":[90]}"#).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("output"),
        "--password",
        "secret",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tag_accepts_password_option_for_plain_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-tag-pw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let result = pagella(&[
        "tag",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
        "--password",
        "secret",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn validate_json_reports_profile_and_issues() {
    let dir =
        std::env::temp_dir().join(format!("pagella-cli-validate-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let result = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "pdfa",
        "--json",
    ]);
    let code = result.status.code();
    assert!(
        matches!(code, Some(0) | Some(3)),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).expect("parse validate json");
    assert_eq!(report["schema"], "pagella.validate/v1");
    assert_eq!(report["profile"], "pdfa");
    assert_eq!(report["valid"], code == Some(0));
    assert!(
        report["issues"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn validate_accepts_password_option_for_plain_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-validate-pw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let result = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "basic",
        "--password",
        "secret",
    ]);
    assert!(
        matches!(result.status.code(), Some(0) | Some(3)),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bad = pagella(&[
        "validate",
        input.to_str().expect("input"),
        "--profile",
        "basic",
        "--bogus",
    ]);
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn info_command_reports_version_pages_and_json() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-info-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let path = input.to_str().expect("path");
    let text = pagella(&["info", path]);
    assert_eq!(
        text.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&text.stderr)
    );
    let plain = stdout(&text);
    assert!(plain.contains("version=1.4"), "{plain}");
    assert!(plain.contains("pages=1"), "{plain}");
    assert!(plain.contains("encrypted=false"), "{plain}");
    let json = pagella(&["info", path, "--json"]);
    assert_eq!(json.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&json.stdout).expect("parse info json");
    assert_eq!(report["schema"], "pagella.info/v1");
    assert_eq!(report["version"], "1.4");
    assert_eq!(report["pages"], 1);
    assert_eq!(report["page_sizes"][0]["width"], 100.0);
    assert_eq!(report["page_sizes"][0]["height"], 100.0);
    assert_eq!(report["encrypted"], false);
    assert_eq!(report["annotations"], 0);
    assert_eq!(report["has_outlines"], false);
    let bad = pagella(&["info", path, "--unknown"]);
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn diff_mask_writes_red_changed_pixels() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-mask-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let reference_path = dir.join("ref.png");
    let actual_path = dir.join("act.png");
    let mask_path = dir.join("mask.png");
    let width = 4usize;
    let height = 1usize;
    let reference = vec![200u8; width * height * 3];
    let mut actual = reference.clone();
    actual[0] = 0;
    std::fs::write(
        &reference_path,
        pagella_render::png::encode_rgb(width, height, &reference),
    )
    .expect("write ref");
    std::fs::write(
        &actual_path,
        pagella_render::png::encode_rgb(width, height, &actual),
    )
    .expect("write act");
    let result = pagella(&[
        "diff",
        reference_path.to_str().expect("ref"),
        actual_path.to_str().expect("act"),
        "--mask",
        mask_path.to_str().expect("mask"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mask = std::fs::read(&mask_path).expect("mask png");
    let (w, h, rgb) = pagella_render::png::decode_rgb(&mask).expect("decode mask");
    assert_eq!((w, h), (width, height));
    assert_eq!(&rgb[..3], &[255, 0, 0]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn diff_command_emits_json_report() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-diff-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let reference_path = dir.join("ref.png");
    let actual_path = dir.join("act.png");
    let width = 16usize;
    let height = 16usize;
    let reference = vec![100u8; width * height * 3];
    let mut actual = reference.clone();
    for y in 0..2usize {
        for x in 0..2usize {
            actual[(y * width + x) * 3] = 255;
        }
    }
    std::fs::write(
        &reference_path,
        pagella_render::png::encode_rgb(width, height, &reference),
    )
    .expect("write ref");
    std::fs::write(
        &actual_path,
        pagella_render::png::encode_rgb(width, height, &actual),
    )
    .expect("write act");
    let result = pagella(&[
        "diff",
        reference_path.to_str().expect("ref"),
        actual_path.to_str().expect("act"),
        "--region-gap",
        "1",
        "--json",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).expect("parse diff json");
    assert_eq!(report["schema"], "pagella.diff/v1");
    assert_eq!(report["width"], 16);
    assert_eq!(report["height"], 16);
    assert_eq!(report["regions"][0]["x0"], 0);
    assert_eq!(report["regions"][0]["pixels"], 4);
    assert!(report["heatmap"].as_str().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn adr_files_cover_recorded_decisions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let adr = root.join("docs/adr");
    for name in [
        "0001-rust.md",
        "0002-license.md",
        "0009-versioning.md",
        "0010-xlsx-in-core.md",
        "0011-oracle-schema.md",
        "0012-pdfua-dss.md",
        "0003-ffi-boundary.md",
        "0004-raster-backend.md",
        "0005-hayro.md",
        "0006-model-sources.md",
        "0007-metric-fonts.md",
        "0008-wasm-bindings.md",
    ] {
        let path = adr.join(name);
        assert!(path.is_file(), "missing ADR {}", path.display());
        let content = std::fs::read_to_string(&path).expect("read ADR");
        assert!(content.contains("## Context") && content.contains("## Decision"));
    }
}

#[test]
fn docs_site_links_resolve() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let index = std::fs::read_to_string(root.join("docs/index.md")).expect("docs index");
    assert!(index.contains("quickstart.md") && index.contains("api.md"));
    for page in [
        "docs/quickstart.md",
        "docs/api.md",
        "docs/ir.md",
        "docs/oracle.md",
        "docs/adr/README.md",
    ] {
        assert!(root.join(page).is_file(), "missing docs page {page}");
    }
    let pages =
        std::fs::read_to_string(root.join(".github/workflows/pages.yml")).expect("pages workflow");
    assert!(pages.contains("actions/deploy-pages@v4"));
    assert!(pages.contains("path: docs"));
    let competitive =
        std::fs::read_to_string(root.join("docs/competitive.md")).expect("competitive review");
    assert!(competitive.contains("smoke") && competitive.contains("pdf-render"));
    assert!(competitive.contains("决策点"));
}

#[test]
fn diff_rejects_non_finite_min_ssim() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-ssim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let reference_path = dir.join("ref.png");
    let actual_path = dir.join("act.png");
    let rgb = vec![10u8; 8 * 8 * 3];
    std::fs::write(&reference_path, pagella_render::png::encode_rgb(8, 8, &rgb)).expect("ref");
    std::fs::write(&actual_path, pagella_render::png::encode_rgb(8, 8, &rgb)).expect("act");
    let result = pagella(&[
        "diff",
        reference_path.to_str().expect("ref"),
        actual_path.to_str().expect("act"),
        "--min-ssim",
        "nan",
    ]);
    assert_eq!(result.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn gm_cli_hashes_signs_and_parses_tsa() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-gm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("data.txt");
    std::fs::write(&input, b"abc").expect("write input");

    let sm3 = pagella(&["gm", "sm3", input.to_str().expect("input")]);
    assert_eq!(sm3.status.code(), Some(0));
    assert_eq!(
        stdout(&sm3).trim(),
        "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0"
    );

    let keygen = pagella(&["gm", "sm2-keygen"]);
    assert_eq!(keygen.status.code(), Some(0));
    let keys: serde_json::Value = serde_json::from_str(stdout(&keygen).trim()).expect("keys");
    let secret = keys["secret"].as_str().expect("secret");
    let public = keys["public"].as_str().expect("public");

    let sign = pagella(&["gm", "sm2-sign", secret, input.to_str().expect("input")]);
    assert_eq!(sign.status.code(), Some(0));
    let signature = stdout(&sign).trim().to_owned();
    assert_eq!(signature.len(), 128);

    let verify = pagella(&[
        "gm",
        "sm2-verify",
        public,
        input.to_str().expect("input"),
        &signature,
    ]);
    assert_eq!(
        verify.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let mut tampered = signature.clone();
    tampered.replace_range(
        0..2,
        if tampered.starts_with("00") {
            "01"
        } else {
            "00"
        },
    );
    let bad = pagella(&[
        "gm",
        "sm2-verify",
        public,
        input.to_str().expect("input"),
        &tampered,
    ]);
    assert_eq!(bad.status.code(), Some(3));

    let tsq = dir.join("tsq.der");
    let tsq_hex = "30430201013031300d0609608648016503040201050004202cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824020829f98411b8e6c9140101ff";
    let tsq_bytes: Vec<u8> = (0..tsq_hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&tsq_hex[index..index + 2], 16).expect("hex"))
        .collect();
    std::fs::write(&tsq, tsq_bytes).expect("write tsq");
    let parsed = pagella(&["gm", "tsa-parse", tsq.to_str().expect("tsq")]);
    assert_eq!(parsed.status.code(), Some(0));
    let value: serde_json::Value = serde_json::from_str(stdout(&parsed).trim()).expect("tsa");
    assert_eq!(value["kind"], "request");
    assert_eq!(value["cert_req"], true);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sign_gm_and_validate_gm_profile() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-gm-sign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("pdf");

    let keygen = pagella(&["gm", "sm2-keygen"]);
    assert_eq!(keygen.status.code(), Some(0));
    let keys: serde_json::Value = serde_json::from_str(stdout(&keygen).trim()).expect("keys");
    let secret = keys["secret"].as_str().expect("secret").to_owned();
    let key_file = dir.join("key.txt");
    std::fs::write(&key_file, &secret).expect("key");

    let cert_file = dir.join("cert.der");
    let cert = pagella(&["gm", "sm2-cert", &secret, cert_file.to_str().expect("cert")]);
    assert_eq!(
        cert.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&cert.stderr)
    );

    let signed_file = dir.join("signed.pdf");
    let sign = pagella(&[
        "sign",
        input.to_str().expect("input"),
        "--cert",
        cert_file.to_str().expect("cert"),
        "--key",
        key_file.to_str().expect("key"),
        "--gm",
        "-o",
        signed_file.to_str().expect("signed"),
    ]);
    assert_eq!(
        sign.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&sign.stderr)
    );

    let validate = pagella(&[
        "validate",
        signed_file.to_str().expect("signed"),
        "--profile",
        "gm",
        "--json",
    ]);
    assert_eq!(
        validate.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&validate).trim()).expect("report");
    assert_eq!(report["valid"], true);
    assert_eq!(report["profile"], "gm");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn interop_matrix_cli_all_pass() {
    let result = pagella(&["interop", "--matrix", "--json"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&result).trim()).expect("json");
    assert_eq!(report["schema"], "pagella-oracle/diff@1");
    assert_eq!(report["kind"], "interop-matrix");
    for row in report["rows"].as_array().expect("rows") {
        for target in row["targets"].as_array().expect("targets") {
            assert_eq!(
                target["semantic_equal"], true,
                "{} -> {}",
                row["source"], target["target"]
            );
            assert!(target["ssim"].as_f64().unwrap_or(0.0) >= 0.999);
        }
    }
}

#[test]
fn typeset_gongwen_template_emits_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-gongwen-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = dir.join("notice.md");
    let out = dir.join("notice.pdf");
    std::fs::write(&src, "# 通知\n正文内容\n").expect("write md");
    let result = pagella(&[
        "typeset",
        "--template",
        "gongwen-notice",
        src.to_str().expect("src"),
        "-o",
        out.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = std::fs::read(&out).expect("read pdf");
    assert!(pdf.starts_with(b"%PDF-"));
    let doc = pagella_pdf::Document::open(pdf).expect("open pdf");
    assert_eq!(doc.pages().expect("pages").len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn validate_gongwen_and_ofd11_profiles() {
    let dir = std::env::temp_dir().join(format!("pagella-gongwen-validate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    // gongwen: A4 PDF from typeset should validate.
    let md = dir.join("notice.md");
    let pdf = dir.join("notice.pdf");
    std::fs::write(&md, "# 通知\n正文\n").expect("md");
    let ts = pagella(&[
        "typeset",
        "--template",
        "gongwen-notice",
        md.to_str().expect("md"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        ts.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ts.stderr)
    );
    let v = pagella(&[
        "validate",
        pdf.to_str().expect("pdf"),
        "--profile",
        "gongwen",
        "--json",
    ]);
    assert_eq!(
        v.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&v.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&v).trim()).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["profile"], "gongwen");

    // ofd11: minimal OFD from fixture should validate.
    let ofd = dir.join("sample.ofd");
    std::fs::write(&ofd, zip_bytes(&[
        ("OFD.xml", br#"<?xml version="1.0"?><ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>"#),
        ("Doc_0/Document.xml", br#"<?xml version="1.0"?><ofd:Document xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Pages><ofd:Page ID="1" BaseLoc="Pages/Page_0/Content.xml"/></ofd:Pages></ofd:Document>"#),
        ("Doc_0/Pages/Page_0/Content.xml", br#"<?xml version="1.0"?><ofd:Page xmlns:ofd="http://www.ofdspec.org/2016"><ofd:Content/></ofd:Page>"#),
    ])).expect("ofd");
    let ov = pagella(&[
        "validate",
        ofd.to_str().expect("ofd"),
        "--profile",
        "ofd11",
        "--json",
    ]);
    assert_eq!(
        ov.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ov.stderr)
    );
    let orep: serde_json::Value = serde_json::from_str(stdout(&ov).trim()).expect("json");
    assert_eq!(orep["valid"], true);
    assert_eq!(orep["profile"], "ofd11");
    assert_eq!(orep["schema"], "pagella.compliance/v1");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reverse_inspect_reports_encryption_and_structure() {
    let dir = std::env::temp_dir().join(format!("pagella-reverse-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let pdf = dir.join("plain.pdf");
    std::fs::write(&pdf, sample_pdf_bytes()).expect("pdf");
    let result = pagella(&["reverse", "inspect", pdf.to_str().expect("pdf")]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&result).trim()).expect("json");
    assert_eq!(report["schema"], "pagella.reverse/v1");
    assert_eq!(report["kind"], "pdf");
    assert_eq!(report["encrypted"], false);
    assert!(report["pages"].as_u64().unwrap_or(0) >= 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_uof_reads_paragraphs() {
    let dir = std::env::temp_dir().join(format!("pagella-uof-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let uof = zip_bytes(&[(
        "content.xml",
        br#"<?xml version="1.0"?><uof:UOF xmlns:uof="urn:uof"><uof:Content><uof:Paragraph><uof:Text>Hello UOF</uof:Text></uof:Paragraph></uof:Content></uof:UOF>"#,
    )]);
    let input = dir.join("sample.uof");
    let output = dir.join("sample.pdf");
    std::fs::write(&input, uof).expect("write uof");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", output.to_str().expect("pdf")]);
    assert_eq!(text.status.code(), Some(0));
    assert!(stdout(&text).contains("Hello UOF"), "{}", stdout(&text));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_uof_to_epub_writes_package() {
    let dir = std::env::temp_dir().join(format!("pagella-epub-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let uof = zip_bytes(&[(
        "content.xml",
        br#"<?xml version="1.0"?><uof:UOF xmlns:uof="urn:uof"><uof:Content><uof:Paragraph><uof:Text>EPUB Out</uof:Text></uof:Paragraph></uof:Content></uof:UOF>"#,
    )]);
    let input = dir.join("sample.uof");
    let output = dir.join("sample.epub");
    std::fs::write(&input, uof).expect("write uof");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&output).expect("read epub");
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).expect("epub zip");
    let mut chapter = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("OEBPS/chapter1.xhtml").expect("chapter"),
        &mut chapter,
    )
    .expect("read chapter");
    assert!(chapter.contains("EPUB Out"), "{chapter}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_uof_to_ofd_and_validate_ofd11() {
    let dir = std::env::temp_dir().join(format!("pagella-ofd-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let uof = zip_bytes(&[(
        "content.xml",
        br#"<?xml version="1.0"?><uof:UOF xmlns:uof="urn:uof"><uof:Content><uof:Paragraph><uof:Text>OFD Out</uof:Text></uof:Paragraph></uof:Content></uof:UOF>"#,
    )]);
    let input = dir.join("sample.uof");
    let output = dir.join("sample.ofd");
    std::fs::write(&input, uof).expect("write uof");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let validate = pagella(&[
        "validate",
        output.to_str().expect("ofd"),
        "--profile",
        "ofd11",
        "--json",
    ]);
    assert_eq!(
        validate.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&validate).trim()).expect("json");
    assert_eq!(report["valid"], true);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn invoice_extract_reads_xml_fields() {
    let dir = std::env::temp_dir().join(format!("pagella-invoice-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let xml = dir.join("invoice.xml");
    std::fs::write(
        &xml,
        r#"<?xml version="1.0"?><Invoice><InvoiceNumber>25112000000012345678</InvoiceNumber><IssueDate>2026-12-01</IssueDate><Total>113.00</Total></Invoice>"#,
    )
    .expect("write");
    let result = pagella(&["invoice", "extract", xml.to_str().expect("xml"), "--json"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&result).trim()).expect("json");
    assert_eq!(report["schema"], "pagella.invoice/v1");
    assert_eq!(report["number"], "25112000000012345678");
    assert_eq!(report["date"], "2026-12-01");
    assert_eq!(report["total"], "113.00");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn license_extract_reads_xml_fields() {
    let dir = std::env::temp_dir().join(format!("pagella-license-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let xml = dir.join("license.xml");
    std::fs::write(
        &xml,
        r#"<?xml version="1.0"?><License><Kind>营业执照</Kind><Name>示例有限公司</Name><IdNumber>91000000MA0000000X</IdNumber></License>"#,
    )
    .expect("write");
    let result = pagella(&["license", "extract", xml.to_str().expect("xml"), "--json"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&result).trim()).expect("json");
    assert_eq!(report["schema"], "pagella.license/v1");
    assert_eq!(report["kind"], "营业执照");
    assert_eq!(report["name"], "示例有限公司");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ofd_sign_and_verify_smoke() {
    let dir = std::env::temp_dir().join(format!("pagella-ofd-sign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let uof = zip_bytes(&[(
        "content.xml",
        br#"<?xml version="1.0"?><uof:UOF xmlns:uof="urn:uof"><uof:Content><uof:Paragraph><uof:Text>Sign Me</uof:Text></uof:Paragraph></uof:Content></uof:UOF>"#,
    )]);
    let input = dir.join("in.uof");
    let ofd = dir.join("in.ofd");
    let signed = dir.join("signed.ofd");
    std::fs::write(&input, uof).expect("write");
    assert_eq!(
        pagella(&[
            "convert",
            input.to_str().unwrap(),
            "-o",
            ofd.to_str().unwrap()
        ])
        .status
        .code(),
        Some(0)
    );
    let sign = pagella(&[
        "ofd",
        "sign",
        ofd.to_str().unwrap(),
        "-o",
        signed.to_str().unwrap(),
        "--secret",
        "0707070707070707070707070707070707070707070707070707070707070707",
    ]);
    assert_eq!(
        sign.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&sign.stderr)
    );
    let verify = pagella(&["ofd", "verify-sign", signed.to_str().unwrap()]);
    assert_eq!(
        verify.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&verify).trim()).expect("json");
    assert_eq!(report["schema"], "pagella.ofd-sign/v1");
    assert_eq!(report["valid"], true);
    assert_eq!(report["signatures"][0]["status"], "Valid");
    // Seam seal (骑缝章) via --seam signs Document.xml plus all pages.
    let seam_signed = dir.join("seam.ofd");
    let seam = pagella(&[
        "ofd",
        "sign",
        ofd.to_str().unwrap(),
        "-o",
        seam_signed.to_str().unwrap(),
        "--secret",
        "0707070707070707070707070707070707070707070707070707070707070707",
        "--seam",
    ]);
    assert_eq!(
        seam.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&seam.stderr)
    );
    let verify = pagella(&["ofd", "verify-sign", seam_signed.to_str().unwrap()]);
    assert_eq!(verify.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_str(stdout(&verify).trim()).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["signatures"][0]["status"], "Valid");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn vertical_pdf_renders_columns_and_extracts_text() {
    let font = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/PagellaSelfhosted.ttf"
    ))
    .expect("selfhosted font");
    let mut text = String::new();
    for _ in 0..4 {
        text.push_str("天地玄黄宇宙洪荒日月盈昃辰宿列张");
    }
    let document = pagella_ir::Document {
        pages: vec![pagella_ir::Page {
            width: 595.0,
            height: 842.0,
            blocks: vec![pagella_ir::Block {
                bbox: pagella_ir::Rect::new(72.0, 72.0, 450.0, 700.0),
                kind: pagella_ir::BlockKind::Text(text.clone()),
                lines: Vec::new(),
                reading_order: 0,
            }],
            reading_order: vec![0],
        }],
        resources: Vec::new(),
        annotations: Vec::new(),
        source_format: pagella_ir::source::SourceFormat::Unknown,
        losses: pagella_ir::source::ConversionLoss::default(),
    };
    let pdf = pagella_write::ir_to_pdf_vertical(&document, &font).expect("vertical pdf");
    let opened = pagella_pdf::Document::open(pdf.clone()).expect("open vertical pdf");
    let pages = opened.pages().expect("pages");
    assert_eq!(pages.len(), 1);
    let rendered = pagella_render::render_page(&opened, &pages[0], 72.0).expect("render");
    let mut ink_count = 0usize;
    let mut min_x = usize::MAX;
    let mut max_x = 0usize;
    for y in 0..rendered.height {
        for x in 0..rendered.width {
            let idx = (y * rendered.width + x) * 3;
            if rendered.rgb[idx] < 128 && rendered.rgb[idx + 1] < 128 && rendered.rgb[idx + 2] < 128
            {
                ink_count += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
    }
    assert!(
        ink_count > 100,
        "vertical text must paint ink, got {ink_count}"
    );
    // Text starts at the right margin and flows down the rightmost columns.
    assert!(
        min_x > rendered.width / 2,
        "ink should be on the right half: min_x={min_x} width={}",
        rendered.width
    );
    // Multiple columns: ink spans more than one column width.
    assert!(
        max_x - min_x > 20,
        "ink should span columns: {min_x}..{max_x}"
    );
    // Text extraction sees the glyph characters.
    let extracted =
        pagella_pdf::text_extract::extract_page_text_with_document(&opened, &pages[0], 0)
            .expect("extract");
    let joined: String = extracted.spans.iter().map(|s| s.text.clone()).collect();
    assert!(joined.contains('天'), "extracted text: {joined:?}");
    assert!(joined.contains('张'), "extracted text: {joined:?}");
}

#[test]
fn convert_caj_reads_synthetic_container() {
    let dir = std::env::temp_dir().join(format!("pagella-caj-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/cn/caj/caj-001.caj"
    );
    let out = dir.join("caj.pdf");
    let result = pagella(&["convert", src, "-o", out.to_str().expect("out")]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", out.to_str().expect("out")]);
    assert_eq!(text.status.code(), Some(0));
    assert!(
        stdout(&text).contains("中原能源集团培训计划安排"),
        "{}",
        stdout(&text)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn render_cmyk_halftone_and_pdfx_profile() {
    let dir = std::env::temp_dir().join(format!("pagella-cmyk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let pdf = dir.join("plain.pdf");
    std::fs::write(&pdf, sample_pdf_bytes()).expect("pdf");
    let out = dir.join("out");
    let result = pagella(&[
        "render",
        pdf.to_str().expect("pdf"),
        "-o",
        out.to_str().expect("out"),
        "--dpi",
        "72",
        "--format",
        "cmyk",
        "--halftone",
        "4,45",
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let cmyk = out.join("page-0001.cmyk");
    let bytes = std::fs::read(&cmyk).expect("cmyk output");
    assert!(!bytes.is_empty());
    // 4 bytes per pixel.
    assert_eq!(bytes.len() % 4, 0);
    // pdfx profile is accepted and validates an OutputIntent-less PDF as invalid.
    let validate = pagella(&[
        "validate",
        pdf.to_str().expect("pdf"),
        "--profile",
        "pdfx",
        "--json",
    ]);
    assert_eq!(
        validate.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(stdout(&validate).trim()).expect("json");
    assert_eq!(report["profile"], "pdfx");
    assert_eq!(report["valid"], false);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_selfhosted_epub_keeps_chapter_order() {
    let dir = std::env::temp_dir().join(format!("pagella-epub-corpus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/selfhosted-epub/epub-001.epub"
    );
    let out = dir.join("epub.pdf");
    let result = pagella(&["convert", src, "-o", out.to_str().expect("out")]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", out.to_str().expect("out")]);
    assert_eq!(text.status.code(), Some(0));
    let flat: String = stdout(&text).chars().filter(|c| *c != '\n').collect();
    assert!(flat.contains("中原能源集团培训计划安排"), "{flat}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ocr_recognizes_synthetic_scanned_pdf_and_png() {
    let dir = std::env::temp_dir().join(format!("pagella-ocr-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/cn/ocr/ocr-001");
    for ext in ["pdf", "png"] {
        let src = format!("{base}.{ext}");
        let out = dir.join(format!("{ext}.md"));
        let result = pagella(&["ocr", &src, "-o", out.to_str().expect("out")]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let text = std::fs::read_to_string(&out).expect("ocr output");
        assert!(
            text.contains("中原能源集团培训计划安排"),
            "{ext} OCR output: {text}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ocr_vertical_columns_right_to_left() {
    let dir = std::env::temp_dir().join(format!("pagella-ocr-vertical-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/cn/ocr/ocr-vertical-001.png"
    );
    let out = dir.join("vertical.md");
    let result = pagella(&["ocr", "--vertical", src, "-o", out.to_str().expect("out")]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = std::fs::read_to_string(&out).expect("ocr output");
    assert!(text.contains("中文排版系统"), "{text}");
    assert!(text.contains("研描识别引擎"), "{text}");
    assert!(text.find("中文排版系统").unwrap() < text.find("研描识别引擎").unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_text_block_utf8_with_embedded_font() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-utf8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let ops = dir.join("ops.json");
    let output = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("write input");
    let font = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/PagellaSelfhosted.ttf"
    );
    let ops_json = serde_json::json!({
        "text_block": {
            "page": 1,
            "position": [72.0, 100.0],
            "size": 16.0,
            "text": "中文排版",
            "font": font,
        }
    });
    std::fs::write(&ops, ops_json.to_string()).expect("write ops");
    let result = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", output.to_str().expect("output")]);
    assert_eq!(text.status.code(), Some(0));
    assert!(stdout(&text).contains("中文排版"), "{}", stdout(&text));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ocr_marks_red_seal_region_as_image_block() {
    let dir = std::env::temp_dir().join(format!("pagella-ocr-seal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/cn/ocr/ocr-001.png"
    );
    let out = dir.join("seal.json");
    let result = pagella(&["ocr", src, "-o", out.to_str().expect("out"), "--json"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("json")).expect("parse json");
    let blocks = value["pages"][0]["blocks"].as_array().expect("blocks");
    assert!(
        blocks
            .iter()
            .any(|block| block["kind"] == "image" && block["alt"] == "red seal"),
        "seal block missing: {value}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_reflow_wrap_splits_replacement_over_lines() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-reflow-wrap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    let add_ops = dir.join("add.json");
    let wrap_ops = dir.join("wrap.json");
    let mid = dir.join("mid.pdf");
    let out = dir.join("out.pdf");
    std::fs::write(&input, sample_pdf_bytes()).expect("input");
    std::fs::write(
        &add_ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"Hello"}}"#,
    )
    .expect("add ops");
    let first = pagella(&[
        "edit",
        input.to_str().expect("input"),
        "--ops",
        add_ops.to_str().expect("ops"),
        "-o",
        mid.to_str().expect("mid"),
    ]);
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let long = "Hello wonderful world of reflowed text blocks";
    let ops = serde_json::json!({
        "replace_text": {"page": 1, "target": "Hello", "replacement": long}
    });
    std::fs::write(&wrap_ops, ops.to_string()).expect("wrap ops");
    let second = pagella(&[
        "edit",
        mid.to_str().expect("mid"),
        "--ops",
        wrap_ops.to_str().expect("ops"),
        "--reflow",
        "wrap",
        "-o",
        out.to_str().expect("out"),
    ]);
    assert_eq!(
        second.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let text = pagella(&["text", out.to_str().expect("out")]);
    assert_eq!(text.status.code(), Some(0));
    let joined: String = stdout(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(joined.contains("wonderful world"), "{joined}");
    let lines = stdout(&text).lines().count();
    assert!(lines >= 2, "expected wrapped lines, got {lines}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn invoice_extract_reads_scanned_png_and_pdf() {
    for ext in ["png", "pdf"] {
        let src = format!(
            "{}/../../corpus/cn/ocr/invoice-001.{ext}",
            env!("CARGO_MANIFEST_DIR")
        );
        let result = pagella(&["invoice", "extract", &src, "--json"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let value: serde_json::Value = serde_json::from_str(stdout(&result).trim()).expect("json");
        assert_eq!(value["number"], "25112000000012345678");
        assert_eq!(value["buyer"], "华信科技有限公司");
        assert_eq!(value["total"], "113.00");
    }
}

#[test]
fn text_and_convert_read_gb18030_plain_text() {
    let dir = std::env::temp_dir().join(format!("pagella-gb18030-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/cn/encoding/sample-001.txt"
    );
    let text = pagella(&["text", src]);
    assert_eq!(
        text.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    assert!(
        stdout(&text).contains("中原能源集团培训计划安排"),
        "{}",
        stdout(&text)
    );
    let pdf = dir.join("out.pdf");
    let convert = pagella(&["convert", src, "-o", pdf.to_str().expect("pdf")]);
    assert_eq!(
        convert.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&convert.stderr)
    );
    let extracted = pagella(&["text", pdf.to_str().expect("pdf")]);
    assert_eq!(extracted.status.code(), Some(0));
    assert!(
        stdout(&extracted).contains("中原能源集团培训计划安排"),
        "{}",
        stdout(&extracted)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn convert_list_prints_input_output_matrix() {
    let list = pagella(&["convert", "--list"]);
    assert_eq!(list.status.code(), Some(0));
    let text = stdout(&list);
    assert!(text.contains("docx"), "{text}");
    assert!(text.contains("ofd"), "{text}");
    assert!(text.contains("uof"), "{text}");
    let json = pagella(&["convert", "--list", "--json"]);
    assert_eq!(json.status.code(), Some(0));
    let value: serde_json::Value = serde_json::from_str(stdout(&json).trim()).expect("json");
    assert_eq!(value["schema"], "pagella.convert-matrix/v1");
    assert!(
        value["inputs"]
            .as_array()
            .expect("inputs")
            .iter()
            .any(|v| v == "ceb")
    );
    assert!(
        value["outputs"]
            .as_array()
            .expect("outputs")
            .iter()
            .any(|v| v == "uof")
    );
}

#[test]
fn convert_writes_wps_et_dps_packages_readable_back() {
    let dir = std::env::temp_dir().join(format!("pagella-wps-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    // Build a small UOF source then convert into .wps / .et / .dps and back.
    let uof = dir.join("in.uof");
    let seed = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/reverse/cn-proprietary/uof-001.uof"
    );
    std::fs::copy(seed, &uof).expect("copy seed");
    for ext in ["wps", "et", "dps"] {
        let out = dir.join(format!("out.{ext}"));
        let result = pagella(&[
            "convert",
            uof.to_str().expect("in"),
            "-o",
            out.to_str().expect("out"),
        ]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let pdf = dir.join(format!("out-{ext}.pdf"));
        let back = pagella(&[
            "convert",
            out.to_str().expect("out"),
            "-o",
            pdf.to_str().expect("pdf"),
        ]);
        assert_eq!(
            back.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&back.stderr)
        );
        let text = pagella(&["text", pdf.to_str().expect("pdf")]);
        assert_eq!(text.status.code(), Some(0));
        assert!(stdout(&text).contains("中原能源集团"), "{}", stdout(&text));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn edit_encrypted_pdf_reencrypts_new_objects() {
    // R6 (AES-256) sample file from the self-authored corpus.
    let dir = std::env::temp_dir().join(format!("pagella-edit-enc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/reverse/pdf/enc-r6-26.pdf"
    );
    let password = "user-password-01";
    let ops = dir.join("ops.json");
    std::fs::write(
        &ops,
        r#"{"text_block":{"page":1,"position":[10,20],"size":12,"text":"SecretAddition"}}"#,
    )
    .expect("write ops");
    let output = dir.join("out.pdf");
    let result = pagella(&[
        "edit",
        input,
        "--ops",
        ops.to_str().expect("ops"),
        "-o",
        output.to_str().expect("output"),
        "--password",
        password,
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let info = pagella(&[
        "info",
        output.to_str().expect("output"),
        "--password",
        password,
    ]);
    assert_eq!(
        info.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&info.stderr)
    );
    assert!(
        stdout(&info).contains("encrypted=true"),
        "{}",
        stdout(&info)
    );
    let reopened = pagella(&[
        "text",
        output.to_str().expect("output"),
        "--password",
        password,
    ]);
    assert_eq!(
        reopened.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&reopened.stderr)
    );
    assert!(
        stdout(&reopened).contains("SecretAddition"),
        "{}",
        stdout(&reopened)
    );
    let locked = pagella(&["text", output.to_str().expect("output")]);
    assert_ne!(
        locked.status.code(),
        Some(0),
        "encrypted output must require password"
    );
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn every_command_help_and_unknown_command() {
    // Every listed command supports `--help` with a usage line.
    for command in [
        "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split", "models",
        "bench", "serve", "tag", "sbom", "text", "info", "diff", "gm", "interop", "typeset",
        "reverse", "invoice", "license", "ofd", "math", "oracle",
    ] {
        let output = pagella(&[command, "--help"]);
        assert_eq!(output.status.code(), Some(0), "`{command} --help`");
        assert!(
            stdout(&output).contains("USAGE:"),
            "`{command} --help` missing usage"
        );
    }
    // The `help` verb prints the top-level help, or a per-command help.
    let output = pagella(&["help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("USAGE:"));
    let output = pagella(&["help", "info"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("info"));
    // Unknown commands are usage errors with the contract exit code.
    let output = pagella(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
    let output = pagella(&["help", "frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn convert_list_formats_and_required_args() {
    // --list (plain) prints the input/output extension matrices.
    let output = pagella(&["convert", "--list"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains("inputs:"));
    assert!(text.contains("outputs:"));
    assert!(text.contains("docx"));
    // --list --json prints a one-line JSON document.
    let output = pagella(&["convert", "--list", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert_eq!(text.lines().count(), 1);
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["schema"], "pagella.convert-matrix/v1");
    assert!(value["inputs"].as_array().is_some_and(|a| a.len() > 10));
    // Missing input.
    let output = pagella(&["convert"]);
    assert_eq!(output.status.code(), Some(2));
    // Missing output.
    let output = pagella(&["convert", "in.docx"]);
    assert_eq!(output.status.code(), Some(2));
    // Unexpected option.
    let output = pagella(&["convert", "--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    // Nonexistent input file is a runtime error.
    let output = pagella(&["convert", "/no/such/file.docx", "-o", "out.pdf"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn edit_requires_ops_and_output() {
    // Missing input.
    let output = pagella(&["edit"]);
    assert_eq!(output.status.code(), Some(2));
    // Missing -o.
    let output = pagella(&["edit", "in.pdf"]);
    assert_eq!(output.status.code(), Some(2));
    // Missing --ops.
    let output = pagella(&["edit", "in.pdf", "-o", "out.pdf"]);
    assert_eq!(output.status.code(), Some(2));
    // Unexpected option.
    let output = pagella(&[
        "edit", "in.pdf", "-o", "out.pdf", "--ops", "ops.json", "--bogus",
    ]);
    assert_eq!(output.status.code(), Some(2));
    // Two positional inputs.
    let output = pagella(&[
        "edit", "a.pdf", "b.pdf", "-o", "out.pdf", "--ops", "ops.json",
    ]);
    assert_eq!(output.status.code(), Some(2));
    // Nonexistent input is a runtime error.
    let output = pagella(&[
        "edit",
        "/no/such/file.pdf",
        "-o",
        "out.pdf",
        "--ops",
        "ops.json",
    ]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn render_requires_input_and_page_paths() {
    // Missing input.
    let output = pagella(&["render"]);
    assert_eq!(output.status.code(), Some(2));
    // Missing output.
    let output = pagella(&["render", "in.pdf"]);
    assert_eq!(output.status.code(), Some(2));
    // Unexpected option.
    let output = pagella(&["render", "in.pdf", "-o", "out.png", "--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    // Nonexistent input is a runtime error.
    let output = pagella(&["render", "/no/such/file.pdf", "-o", "out.png"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn merge_split_range_errors() {
    // merge: missing inputs.
    let output = pagella(&["merge"]);
    assert_eq!(output.status.code(), Some(2));
    // merge: missing output.
    let output = pagella(&["merge", "a.pdf"]);
    assert_eq!(output.status.code(), Some(2));
    // split: missing output.
    let output = pagella(&["split", "in.pdf"]);
    assert_eq!(output.status.code(), Some(2));
    // split: invalid page range spec.
    let output = pagella(&["split", "in.pdf", "-o", "out.pdf", "--ranges", "abc"]);
    assert_eq!(output.status.code(), Some(2));
    // split: out-of-order range.
    let output = pagella(&["split", "in.pdf", "-o", "out.pdf", "--ranges", "5-2"]);
    assert_eq!(output.status.code(), Some(2));
}

fn write_ops(dir: &std::path::Path, name: &str, content: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, content).expect("write ops");
    path.to_string_lossy().into_owned()
}

#[test]
fn edit_ops_invalid_types_are_usage_errors() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-ops-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    // A minimal real PDF for the input.
    let pdf = dir.join("in.pdf");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
    ];
    let mut body = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, text) in objects.iter().enumerate() {
        offsets.push(body.len());
        body.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, text).as_bytes());
    }
    let xref = body.len();
    body.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    body.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        body.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    body.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}",
            objects.len() + 1,
            xref
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"%%EOF\n");
    std::fs::write(&pdf, &body).expect("write pdf");
    let input = pdf.to_string_lossy().into_owned();
    let out = (dir.join("out.pdf")).to_string_lossy().into_owned();

    let cases = [
        // (ops content, expected exit code)
        ("{ \"info\": 5 }", 2),                // info must be an object
        ("{ \"info\": { \"Title\": 5 } }", 2), // info value must be a string
        ("{ \"remove_info\": 5 }", 2),         // must be an array
        ("{ \"remove_info\": [5] }", 2),       // items must be strings
        ("{ \"rotate\": [90, 90] }", 1),       // too many entries for a 1-page doc (runtime)
        ("{ \"form\": { \"F1\": 5 } }", 2),    // form must be string or array
        ("{ \"insert\": 5 }", 2),              // must be an array
        ("{ \"insert\": [\"x\"] }", 2),        // items must be objects
        ("{ \"xmp\": 5 }", 2),                 // must be a string
        ("{ \"remove_xmp\": \"yes\" }", 2),    // must be a boolean
    ];
    for (content, expected) in cases {
        let ops = write_ops(&dir, "ops.json", content);
        let output = pagella(&["edit", &input, "-o", &out, "--ops", &ops]);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "ops `{content}` expected {expected}, got {:?}",
            output.status.code()
        );
    }
    // ops file missing entirely is a runtime error.
    let output = pagella(&["edit", &input, "-o", &out, "--ops", "/no/such/ops.json"]);
    assert_eq!(output.status.code(), Some(1));
    // ops JSON that is not an object.
    let ops = write_ops(&dir, "ops.json", "[1,2,3]");
    let output = pagella(&["edit", &input, "-o", &out, "--ops", &ops]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn edit_ops_all_valid_keys_apply() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-opsall-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let pdf = dir.join("in.pdf");
    // A real PDF with a single page carrying a couple of form fields and an
    // existing /Info so the ops can round-trip.
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [5 0 R] >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        "<< /Type /Annot /Subtype /Widget /T (name) /V (old) /FT /Tx /P 3 0 R /Rect [10 10 50 20] /DA 1 0 0 0 0 0 >>".to_owned(),
    ];
    let mut body = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, text) in objects.iter().enumerate() {
        offsets.push(body.len());
        body.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, text).as_bytes());
    }
    let xref = body.len();
    body.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    body.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        body.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    body.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}",
            objects.len() + 1,
            xref
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"%%EOF\n");
    std::fs::write(&pdf, &body).expect("write pdf");
    let input = pdf.to_string_lossy().into_owned();
    let out = (dir.join("out.pdf")).to_string_lossy().into_owned();

    let ops = write_ops(
        &dir,
        "ops.json",
        r#"{
          "info": { "Title": "New Title", "Author": "Alice" },
          "remove_info": ["Producer"],
          "rotate": [90],
          "form": { "name": "Bob" },
          "xmp": "<x:xmpmeta xmlns:x='adobe:ns:meta'/></x:xmpmeta>",
          "remove_xmp": false
        }"#,
    );
    let output = pagella(&["edit", &input, "-o", &out, "--ops", &ops]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout={} stderr={}",
        stdout(&output),
        String::from_utf8_lossy(&output.stderr)
    );
    // The output file must exist and be a parseable PDF.
    let bytes = std::fs::read(&out).expect("output written");
    assert!(bytes.starts_with(b"%PDF"));
}

#[test]
fn typeset_gongwen_all_fifteen_templates_emit_pdf() {
    let dir = std::env::temp_dir().join(format!("pagella-gongwen-all-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = dir.join("doc.md");
    std::fs::write(&src, "# 标题\n正文内容\n").expect("write md");
    for id in [
        "gongwen-notice",
        "gongwen-bulletin",
        "gongwen-report",
        "gongwen-request",
        "gongwen-reply",
        "gongwen-letter",
        "gongwen-minutes",
        "gongwen-decision",
        "gongwen-order",
        "gongwen-announcement",
        "gongwen-circular",
        "gongwen-proposal",
        "gongwen-communique",
        "gongwen-resolution",
        "gongwen-instruction",
    ] {
        let out = dir.join(format!("{id}.pdf"));
        let result = pagella(&[
            "typeset",
            "--template",
            id,
            src.to_str().expect("src"),
            "-o",
            out.to_str().expect("out"),
        ]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{id}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let bytes = std::fs::read(&out).expect("output written");
        assert!(bytes.starts_with(b"%PDF-"), "{id} did not emit a PDF");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forms_list_and_fill_roundtrip() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-forms-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.pdf");
    std::fs::write(&input, form_pdf_bytes()).expect("write input");
    let input_s = input.to_str().expect("input");

    // list --json
    let list = pagella(&["forms", "list", input_s, "--json"]);
    assert_eq!(
        list.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&list.stderr)
    );
    let value: Value = serde_json::from_str(&stdout(&list)).expect("forms json");
    assert_eq!(value["schema"], "pagella.forms/v1");
    assert_eq!(value["fields"][0]["name"], "name");
    assert_eq!(value["fields"][0]["type"], "Tx");

    // list (plain text)
    let plain = pagella(&["forms", "list", input_s]);
    assert_eq!(plain.status.code(), Some(0));
    assert!(stdout(&plain).contains("name"));

    // fill and read back
    let out = dir.join("out.pdf");
    let out_s = out.to_str().expect("out");
    let fill = pagella(&["forms", "fill", input_s, "--set", "name=Alice", "-o", out_s]);
    assert_eq!(
        fill.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&fill.stderr)
    );
    let filled = pagella(&["forms", "list", out_s, "--json"]);
    let value: Value = serde_json::from_str(&stdout(&filled)).expect("filled json");
    assert_eq!(value["fields"][0]["value"], "Alice");

    // unknown field name -> runtime error
    let bad = pagella(&["forms", "fill", input_s, "--set", "nope=1", "-o", out_s]);
    assert_ne!(bad.status.code(), Some(0));

    // usage errors
    assert_eq!(pagella(&["forms"]).status.code(), Some(2));
    assert_eq!(pagella(&["forms", "nope"]).status.code(), Some(2));
    assert_eq!(pagella(&["forms", "list"]).status.code(), Some(2));
    assert_eq!(pagella(&["forms", "fill", input_s]).status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_errors_emit_machine_readable_payload() {
    let output = pagella(&["text", "--json", "/nonexistent-pagella-file.pdf"]);
    assert_eq!(output.status.code(), Some(1));
    let value: Value = serde_json::from_str(&stdout(&output)).expect("json error payload");
    assert_eq!(value["error"]["code"], "E1");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("nonexistent-pagella-file")
    );
    assert!(value["error"]["file"].is_null());
}

#[test]
fn convert_batch_converts_multiple_inputs_into_directory() {
    let dir = std::env::temp_dir().join(format!("pagella-batch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let docx = zip_bytes(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Batch text</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ]);
    let mut inputs = Vec::new();
    for name in ["a", "b", "c"] {
        let path = dir.join(format!("{name}.docx"));
        std::fs::write(&path, &docx).expect("write docx");
        inputs.push(path.to_string_lossy().to_string());
    }
    let outdir = dir.join("out");
    let mut args: Vec<&str> = vec!["convert"];
    for input in &inputs {
        args.push(input);
    }
    let out_string = outdir.to_string_lossy().to_string();
    args.extend_from_slice(&["-o", &out_string, "--jobs", "2"]);
    let result = pagella(&args);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    for name in ["a", "b", "c"] {
        let path = outdir.join(format!("{name}.pdf"));
        let bytes = std::fs::read(&path).expect("batch output exists");
        assert!(bytes.starts_with(b"%PDF-"), "{name}.pdf missing PDF header");
    }
    // --jobs 0 is a usage error.
    let bad = pagella(&[
        "convert",
        &inputs[0],
        &inputs[1],
        "-o",
        &out_string,
        "--jobs",
        "0",
    ]);
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_preserves_missing_cjk_characters_in_text_layer() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-font-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("rare.txt");
    let text = "中文测试 罕见汉字 龘 𠀀";
    std::fs::write(&input, text).expect("write txt");
    let pdf = dir.join("rare.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().unwrap(),
        "-o",
        pdf.to_str().unwrap(),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let extracted = pagella(&["text", pdf.to_str().unwrap()]);
    assert_eq!(extracted.status.code(), Some(0));
    let plain: String = stdout(&extracted)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let want: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        plain.contains(&want),
        "missing glyphs collapsed in text layer: {plain:?} (want {want:?})"
    );

    // A caller-supplied CJK font is embedded instead of the built-in subset.
    let font = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/PagellaSelfhosted.ttf"
    );
    let pdf2 = dir.join("rare-font.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().unwrap(),
        "-o",
        pdf2.to_str().unwrap(),
        "--font",
        font,
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let extracted = pagella(&["text", pdf2.to_str().unwrap()]);
    assert_eq!(extracted.status.code(), Some(0));
    let plain: String = stdout(&extracted)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(plain.contains(&want), "custom font text layer: {plain:?}");

    let bad = pagella(&[
        "convert",
        input.to_str().unwrap(),
        "-o",
        dir.join("bad.pdf").to_str().unwrap(),
        "--font",
        "/nonexistent/pagella-font.ttf",
    ]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("font"),
        "stderr: {}",
        String::from_utf8_lossy(&bad.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_preserves_table_cell_text_in_docx_and_pptx() {
    let dir = std::env::temp_dir().join(format!("pagella-table-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let docx_src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/realistic/docx/real-01.docx"
    );
    let xlsx_src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/realistic/xlsx/real-01.xlsx"
    );
    let read_part = |path: &std::path::Path, part: &str| -> String {
        let bytes = std::fs::read(path).expect("read package");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open zip");
        let mut text = String::new();
        use std::io::Read;
        archive
            .by_name(part)
            .unwrap_or_else(|error| panic!("{part} missing in {}: {error}", path.display()))
            .read_to_string(&mut text)
            .expect("read part");
        text
    };
    let table_fragment = |xml: &str, open: &str, close: &str| -> String {
        xml.split_once(open)
            .and_then(|(_, rest)| rest.split_once(close))
            .map(|(table, _)| table.to_owned())
            .unwrap_or_else(|| panic!("table element missing in {xml}"))
    };

    // DOCX -> DOCX: real cells inside <w:tbl>, no R0C0 placeholders, no duplicate paragraphs.
    let out_docx = dir.join("real-01.docx");
    let result = pagella(&["convert", docx_src, "-o", out_docx.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let document_xml = read_part(&out_docx, "word/document.xml");
    assert!(
        !document_xml.contains("R0C0"),
        "placeholder leaked: {document_xml}"
    );
    let docx_table = table_fragment(&document_xml, "<w:tbl>", "</w:tbl>");
    for token in ["序号", "事项 1", "完成时间"] {
        assert!(
            docx_table.contains(token),
            "missing {token} in table: {docx_table}"
        );
        assert_eq!(
            document_xml.matches(token).count(),
            1,
            "cell text {token} duplicated: {document_xml}"
        );
    }

    // DOCX -> PPTX: table cells carry text instead of an empty grid or detached text boxes.
    let out_pptx = dir.join("real-01.pptx");
    let result = pagella(&["convert", docx_src, "-o", out_pptx.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let slide = read_part(&out_pptx, "ppt/slides/slide1.xml");
    let pptx_table = table_fragment(&slide, "<a:tbl>", "</a:tbl>");
    assert!(
        pptx_table.contains("<a:t>序号</a:t>"),
        "table cell missing: {pptx_table}"
    );
    assert!(
        pptx_table.contains("事项 1"),
        "table cell missing: {pptx_table}"
    );
    assert_eq!(
        slide.matches("序号").count(),
        1,
        "cell text duplicated: {slide}"
    );

    // XLSX -> DOCX/PPTX: tab-separated row blocks become real cells.
    let xlsx_docx = dir.join("real-01.xlsx.docx");
    let result = pagella(&["convert", xlsx_src, "-o", xlsx_docx.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let document_xml = read_part(&xlsx_docx, "word/document.xml");
    assert!(!document_xml.contains("R0C0"), "placeholder leaked");
    assert!(
        !document_xml.contains("\t"),
        "xlsx row tab leaked into docx"
    );
    let docx_table = table_fragment(&document_xml, "<w:tbl>", "</w:tbl>");
    for token in ["编号", "A001", "项目 1"] {
        assert!(
            docx_table.contains(token),
            "xlsx cell {token} missing: {docx_table}"
        );
    }
    let xlsx_pptx = dir.join("real-01.xlsx.pptx");
    let result = pagella(&["convert", xlsx_src, "-o", xlsx_pptx.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let slide = read_part(&xlsx_pptx, "ppt/slides/slide1.xml");
    let pptx_table = table_fragment(&slide, "<a:tbl>", "</a:tbl>");
    for token in ["编号", "A001", "项目 1"] {
        assert!(
            pptx_table.contains(token),
            "xlsx pptx cell {token} missing: {pptx_table}"
        );
    }
    assert!(!slide.contains("\t"), "xlsx row tab leaked into pptx");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn oracle_external_adapter_suite_cli_works() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let cases = root.join("examples/toy-kernel/cases");
    let adapter = root.join("examples/toy-kernel/toykv.py");
    let golden = root.join("examples/toy-kernel/golden");
    let run_external = |json: bool, golden: &std::path::Path| -> Output {
        let mut args = vec![
            "oracle",
            "run",
            "--suite",
            "toy",
            "--cases",
            cases.to_str().expect("cases"),
            "--adapter",
            adapter.to_str().expect("adapter"),
            "--golden",
            golden.to_str().expect("golden"),
        ];
        if json {
            args.push("--json");
        }
        pagella(&args)
    };

    let result = run_external(true, &golden);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reports: Value = serde_json::from_str(stdout(&result).trim()).expect("external reports");
    let reports = reports.as_array().expect("report array");
    assert_eq!(reports.len(), 3);
    for (index, case_id) in ["case01", "case02", "case03"].iter().enumerate() {
        let report = &reports[index];
        assert_eq!(report["schema"], "pagella-oracle/report@1");
        assert_eq!(report["suite"], "toy");
        assert_eq!(report["case_id"], *case_id);
        assert_eq!(report["verdict"], "pass");
        assert!(
            report["oracle"]["build"]
                .as_str()
                .is_some_and(|build| build.starts_with("script:")),
            "{report}"
        );
        assert!(
            report["sha256"]
                .as_str()
                .is_some_and(|sha| sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit())),
            "{report}"
        );
        for metric in ["row_count", "key_count", "value_length"] {
            assert_eq!(report["metrics"][metric], 0.0, "{report}");
        }
    }
    let plain = run_external(false, &golden);
    assert_eq!(plain.status.code(), Some(0));
    let plain_text = stdout(&plain);
    let lines: Vec<&str> = plain_text.lines().collect();
    assert_eq!(lines.len(), 3, "plain output: {lines:?}");
    assert!(lines.iter().all(|line| line.ends_with("pass toy")));

    // Golden divergence of 1.0 must fail with validation exit code 3.
    let dir = std::env::temp_dir().join(format!("pagella-external-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let bad_golden = dir.join("golden");
    std::fs::create_dir_all(&bad_golden).expect("golden dir");
    for name in ["case01.json", "case02.json", "case03.json"] {
        let value = if name == "case02.json" {
            r#"{"metrics":{"key_count":3.0,"row_count":4.0,"value_length":20.0}}"#
        } else {
            r#"{"metrics":{"key_count":3.0,"row_count":3.0,"value_length":20.0}}"#
        };
        std::fs::write(bad_golden.join(name), value).expect("golden");
    }
    let mismatch = run_external(true, &bad_golden);
    assert_eq!(
        mismatch.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&mismatch.stderr)
    );
    let reports: Value = serde_json::from_str(stdout(&mismatch).trim()).expect("mismatch reports");
    let reports = reports.as_array().expect("report array");
    assert_eq!(reports.len(), 3);
    let failing = reports
        .iter()
        .find(|report| report["case_id"] == "case02")
        .expect("case02");
    assert_eq!(failing["verdict"], "fail");
    assert_eq!(failing["metrics"]["row_count"], 1.0);
    assert!(
        reports
            .iter()
            .filter(|report| report["case_id"] != "case02")
            .all(|report| report["verdict"] == "pass")
    );

    // Adapter output missing metrics or with a non-number must error (exit 1).
    let write_adapter = |name: &str, body: &str| -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, body).expect("adapter");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod");
        path
    };
    let no_metrics = write_adapter(
        "no_metrics.sh",
        "#!/bin/sh\nprintf '%s\\n' '{\"case_id\":\"case01\"}'\n",
    );
    let bad_number = write_adapter(
        "bad_number.sh",
        "#!/bin/sh\nprintf '%s\\n' '{\"metrics\":{\"row_count\":\"many\"}}'\n",
    );
    for bad in [&no_metrics, &bad_number] {
        let result = pagella(&[
            "oracle",
            "run",
            "--suite",
            "toy",
            "--cases",
            cases.to_str().expect("cases"),
            "--adapter",
            bad.to_str().expect("adapter"),
            "--golden",
            golden.to_str().expect("golden"),
            "--json",
        ]);
        assert_eq!(result.status.code(), Some(1), "adapter {}", bad.display());
        let combined = format!(
            "{}{}",
            stdout(&result),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            combined.contains("metrics") || combined.contains("invalid artifact"),
            "unexpected error: {combined}"
        );
    }

    // --cases/--adapter without --golden is a usage error.
    let usage = pagella(&[
        "oracle",
        "run",
        "--suite",
        "toy",
        "--cases",
        cases.to_str().expect("cases"),
        "--adapter",
        adapter.to_str().expect("adapter"),
    ]);
    assert_eq!(usage.status.code(), Some(2));

    // Empty cases directory must fail rather than pass vacuously.
    let empty_cases = dir.join("empty-cases");
    std::fs::create_dir_all(&empty_cases).expect("empty cases");
    let empty = pagella(&[
        "oracle",
        "run",
        "--suite",
        "toy",
        "--cases",
        empty_cases.to_str().expect("empty"),
        "--adapter",
        adapter.to_str().expect("adapter"),
        "--golden",
        golden.to_str().expect("golden"),
        "--json",
    ]);
    assert_eq!(empty.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_realistic_docx_includes_header_footer_text() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let input = root.join("corpus/realistic/docx/real-01.docx");
    let dir = std::env::temp_dir().join(format!("pagella-header-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let pdf = dir.join("real-01.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    assert_eq!(text.status.code(), Some(0));
    let plain: String = stdout(&text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(plain.contains("页眉01"), "header missing: {plain}");
    assert!(plain.contains("页脚01"), "footer missing: {plain}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_preserves_media_image_in_docx_and_pptx() {
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let dir = std::env::temp_dir().join(format!("pagella-image-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let docx = zip_bytes(&[
        (
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="png" ContentType="image/png"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Image doc</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Pic" descr="Tiny"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#,
        ),
        ("word/media/pic.png", TINY_PNG),
    ]);
    let input = dir.join("image.docx");
    std::fs::write(&input, docx).expect("write docx");
    let out_docx = dir.join("out.docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_docx.to_str().expect("docx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_docx).expect("read out docx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open docx");
    let media: Vec<String> = archive
        .file_names()
        .filter(|name| name.starts_with("word/media/"))
        .map(str::to_owned)
        .collect();
    assert!(!media.is_empty(), "docx output lost word/media/*");
    let mut document_xml = String::new();
    {
        use std::io::Read;
        archive
            .by_name("word/document.xml")
            .expect("document.xml")
            .read_to_string(&mut document_xml)
            .expect("read document.xml");
    }
    assert!(
        document_xml.contains("r:embed=\"rIdImg"),
        "document.xml missing image drawing: {document_xml}"
    );
    let out_pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_pptx).expect("read out pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let media: Vec<String> = archive
        .file_names()
        .filter(|name| name.starts_with("ppt/media/"))
        .map(str::to_owned)
        .collect();
    assert!(!media.is_empty(), "pptx output lost ppt/media/*");
    let mut slide = String::new();
    {
        use std::io::Read;
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide");
    }
    assert!(slide.contains("<p:pic>"), "slide missing picture: {slide}");
    assert!(
        slide.contains("r:embed="),
        "slide missing image rel: {slide}"
    );
    let pptx_bytes = std::fs::read(&out_pptx).expect("read out pptx bytes");
    let ir = pagella_pptx::pptx_to_ir(&pptx_bytes).expect("pptx to ir");
    let image = ir.pages[0]
        .blocks
        .iter()
        .find(|block| matches!(block.kind, pagella_ir::BlockKind::Image { .. }))
        .expect("pptx_to_ir must produce Image block");
    match &image.kind {
        pagella_ir::BlockKind::Image { resource, alt } => {
            assert!(
                resource
                    .as_ref()
                    .is_some_and(|resource| resource.name.starts_with("ppt/media/")),
                "image resource: {resource:?}"
            );
            assert_eq!(alt.as_deref(), Some("Tiny"));
        }
        _ => unreachable!(),
    }
    assert!(
        (image.bbox.width - 72.0).abs() <= 1.0 && (image.bbox.height - 36.0).abs() <= 1.0,
        "image bbox: {:?}",
        image.bbox
    );
    assert!(
        ir.resources
            .iter()
            .any(|resource| resource.name.starts_with("ppt/media/")),
        "pptx resources missing image: {:?}",
        ir.resources
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn interop_matrix_plain_output_prints_summary() {
    let result = pagella(&["interop", "--matrix"]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = stdout(&result);
    assert!(
        text.contains("25 cells"),
        "summary missing cell count: {text}"
    );
    assert!(
        text.contains("25 pass"),
        "summary missing pass count: {text}"
    );
    assert!(
        text.contains("0 fail"),
        "summary missing fail count: {text}"
    );
}

#[test]
fn convert_rejects_unknown_output_extension_without_writing_file() {
    let dir = std::env::temp_dir().join(format!("pagella-convert-ext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.txt");
    std::fs::write(&input, "hello\n").expect("write input");
    let output = dir.join("out.bin");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_ne!(
        result.status.code(),
        Some(0),
        "unknown output extension must fail; stdout: {} stderr: {}",
        stdout(&result),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        !output.exists(),
        "unknown output extension must not create a file"
    );
    let pdf = dir.join("out.PDF");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        std::fs::read(&pdf).is_ok_and(|bytes| bytes.starts_with(b"%PDF-")),
        "uppercase .PDF must still produce a PDF"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_to_xlsx_round_trip() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let input = root.join("corpus/realistic/xlsx/real-01.xlsx");
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let output = dir.join("rt.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        output.to_str().expect("output"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&output).expect("read output xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx zip");
    use std::io::Read;
    let mut workbook = String::new();
    archive
        .by_name("xl/workbook.xml")
        .expect("workbook.xml")
        .read_to_string(&mut workbook)
        .expect("read workbook");
    assert!(
        workbook.contains("明细") && workbook.contains("附表"),
        "{workbook}"
    );
    let mut sheet1 = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet1)
        .expect("read sheet1");
    assert!(sheet1.contains("A001"), "{sheet1}");
    assert!(sheet1.contains("<v>427</v>"), "{sheet1}");
    assert!(sheet1.contains("mergeCell ref=\"A8:C8\""), "{sheet1}");
    assert!(
        sheet1.contains("<pane ySplit=\"1\" topLeftCell=\"A2\""),
        "freeze pane not preserved: {sheet1}"
    );
    for part in [
        "xl/styles.xml",
        "xl/_rels/workbook.xml.rels",
        "_rels/.rels",
        "[Content_Types].xml",
    ] {
        assert!(archive.by_name(part).is_ok(), "missing part {part}");
    }
    let back_pdf = dir.join("rt.pdf");
    let result = pagella(&[
        "convert",
        output.to_str().expect("output"),
        "-o",
        back_pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", back_pdf.to_str().expect("pdf")]);
    assert!(stdout(&text).contains("A001"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_merged_cells_to_docx_and_pptx() {
    let sheet = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Block</t></is></c><c r="B1"/><c r="C1" t="inlineStr"><is><t>Top</t></is></c></row><row r="2"><c r="A2"/><c r="B2"/><c r="C2" t="inlineStr"><is><t>Mid</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Wide</t></is></c><c r="B3"/><c r="C3"/></row></sheetData><mergeCells count="2"><mergeCell ref="A1:B2"/><mergeCell ref="A3:C3"/></mergeCells></worksheet>"#;
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("merged.xlsx");
    std::fs::write(&input, xlsx).expect("write xlsx");
    let docx = dir.join("merged.docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        docx.to_str().expect("docx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&docx).expect("read docx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open docx");
    let mut xml = String::new();
    {
        use std::io::Read;
        archive
            .by_name("word/document.xml")
            .expect("document.xml")
            .read_to_string(&mut xml)
            .expect("read document.xml");
    }
    assert!(xml.contains("<w:gridSpan w:val=\"2\"/>"), "{xml}");
    assert!(xml.contains("<w:gridSpan w:val=\"3\"/>"), "{xml}");
    assert!(xml.contains("<w:vMerge w:val=\"restart\"/>"), "{xml}");
    assert!(xml.contains("<w:vMerge/>"), "{xml}");
    let pptx = dir.join("merged.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slide = String::new();
    {
        use std::io::Read;
        archive
            .by_name("ppt/slides/slide1.xml")
            .expect("slide1")
            .read_to_string(&mut slide)
            .expect("read slide");
    }
    assert!(slide.contains("gridSpan=\"2\""), "{slide}");
    assert!(slide.contains("gridSpan=\"3\""), "{slide}");
    assert!(slide.contains("rowSpan=\"2\""), "{slide}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_realistic_docx_round_trip_keeps_header_footer_parts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace")
        .parent()
        .expect("root");
    let input = root.join("corpus/realistic/docx/real-01.docx");
    let dir = std::env::temp_dir().join(format!("pagella-docx-aux-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let out_docx = dir.join("out.docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_docx.to_str().expect("docx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_docx).expect("read docx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open docx");
    use std::io::Read;
    let mut header = String::new();
    let mut footer = String::new();
    let mut document = String::new();
    archive
        .by_name("word/header1.xml")
        .expect("word/header1.xml")
        .read_to_string(&mut header)
        .expect("read header");
    archive
        .by_name("word/footer1.xml")
        .expect("word/footer1.xml")
        .read_to_string(&mut footer)
        .expect("read footer");
    archive
        .by_name("word/document.xml")
        .expect("word/document.xml")
        .read_to_string(&mut document)
        .expect("read document");
    assert!(header.contains("页眉 01"), "{header}");
    assert!(footer.contains("页脚 01"), "{footer}");
    assert!(!document.contains("页眉 01"), "duplicate header in body");
    assert!(!document.contains("页脚 01"), "duplicate footer in body");
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        out_docx.to_str().expect("docx"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(plain.contains("页眉01"), "header missing in pdf: {plain}");
    assert!(plain.contains("页脚01"), "footer missing in pdf: {plain}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_round_trip_preserves_footnote_comment_sections_and_types() {
    use std::io::{Read, Write as _};
    let dir = std::env::temp_dir().join(format!("pagella-docx-refs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.docx");
    let source = {
        let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/></Types>"#;
        let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>Section one body </w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t> end </w:t></w:r><w:r><w:commentReference w:id="2"/></w:r><w:fldSimple w:instr=" TOC \o &quot;1-3&quot; "><w:r><w:t>Table of Contents</w:t></w:r></w:fldSimple></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:footerReference w:type="default" r:id="rIdF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1200" w:bottom="1000" w:left="1200" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>Section two body </w:t></w:r><w:fldSimple w:instr=" REF _Ref123 \h "><w:r><w:t>Figure 1</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:hyperlink r:id="rIdLink"><w:r><w:t>Example</w:t></w:r></w:hyperlink><w:r><w:t> </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> REF _Ref456 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Section 1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:sectPr><w:headerReference w:type="first" r:id="rIdH2"/><w:footerReference w:type="first" r:id="rIdF2"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/><w:titlePg/></w:sectPr></w:body></w:document>"#;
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
                zip.start_file(name, options).expect("part");
                zip.write_all(content.as_bytes()).expect("write part");
            }
        }
        buf
    };
    std::fs::write(&input, source).expect("write input docx");
    let out_docx = dir.join("out.docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_docx.to_str().expect("docx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_docx).expect("read out docx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open docx");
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
        document.contains(r#"<w:fldSimple w:instr="TOC \o &quot;1-3&quot;">"#),
        "{document}"
    );
    assert!(
        document.contains(r#"<w:fldSimple w:instr="REF _Ref123 \h">"#),
        "{document}"
    );
    assert!(
        document.contains(r#"<w:fldSimple w:instr="REF _Ref456 \h">"#),
        "{document}"
    );
    let mut comments = String::new();
    archive
        .by_name("word/comments.xml")
        .expect("comments")
        .read_to_string(&mut comments)
        .expect("read comments");
    assert!(comments.contains("w:author=\"Alice\""), "{comments}");
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        out_docx.to_str().expect("docx"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf_bytes = std::fs::read(&pdf).expect("read pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    let mut boxes: Vec<(f64, f64)> = Vec::new();
    let mut rest = pdf_text.as_ref();
    while let Some(pos) = rest.find("/MediaBox [0 0 ") {
        rest = &rest[pos + "/MediaBox [0 0 ".len()..];
        let Some(end) = rest.find(']') else {
            break;
        };
        let values: Vec<f64> = rest[..end]
            .split_whitespace()
            .filter_map(|part| part.parse::<f64>().ok())
            .collect();
        if values.len() == 2 {
            boxes.push((values[0], values[1]));
        }
        rest = &rest[end..];
    }
    assert!(
        boxes.len() >= 2,
        "expected at least two PDF pages, got {boxes:?}"
    );
    assert!(
        (boxes[0].0 - 595.3).abs() <= 1.0 && (boxes[0].1 - 841.9).abs() <= 1.0,
        "portrait section MediaBox: {boxes:?}"
    );
    assert!(
        boxes
            .iter()
            .any(|(w, h)| (*w - 841.9).abs() <= 1.0 && (*h - 595.3).abs() <= 1.0),
        "landscape section MediaBox missing: {boxes:?}"
    );
    let total_pages = boxes.len();
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    for needle in [
        "Footnotebody",
        "Commentbody",
        "DefaultHeader",
        "FirstHeader",
        "DefaultFooter",
        "FirstFooter",
        "TableofContents",
        "Figure1",
        "Example",
        "Section1",
        &format!("Page1of{total_pages}"),
    ] {
        assert!(
            plain.contains(needle),
            "missing {needle} in pdf text: {plain}"
        );
    }
    assert_eq!(
        plain.matches("DefaultHeader").count(),
        1,
        "running header must appear once per section page, not duplicated in flow: {plain}"
    );
    for literal in [
        "{{FN:",
        "{{EN:",
        "{{CM:",
        "{{FLD:",
        "{{PAGE}}",
        "{{NUMPAGES}}",
    ] {
        assert!(
            !plain.contains(literal),
            "placeholder literal {literal} leaked into pdf text: {plain}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_round_trip_preserves_visual_styles_and_validation() {
    use std::io::{Read, Write as _};
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-style-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.xlsx");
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
                r##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="14"/><color rgb="FFFF0000"/><name val="Arial"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="2"><border/><border><left style="thin"/></border></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="1" borderId="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf></cellXfs><dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>"##,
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
            zip.start_file(name, options).expect("part");
            zip.write_all(data.as_bytes()).expect("write part");
        }
    }
    std::fs::write(&input, buf).expect("write input");
    let out = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out.to_str().expect("out"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
    let mut styles = String::new();
    archive
        .by_name("xl/styles.xml")
        .expect("styles")
        .read_to_string(&mut styles)
        .expect("read styles");
    for needle in [
        "<b/>",
        "FFFF0000",
        "FFFFFF00",
        "horizontal=\"center\"",
        "<dxfs count=\"1\">",
    ] {
        assert!(styles.contains(needle), "missing {needle}: {styles}");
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
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_with_image_to_xlsx_pdf_and_pptx() {
    use std::io::Read;
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-image-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("in.xlsx");
    let mut buf = Vec::new();
    {
        use std::io::Write as _;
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
                br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Pic</t></is></c></row></sheetData><drawing r:id="rIdDraw1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/></worksheet>"#.as_slice(),
            ),
            (
                "xl/worksheets/_rels/sheet1.xml.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDraw1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#.as_slice(),
            ),
            (
                "xl/drawings/drawing1.xml",
                br#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="914400" cy="457200"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1" descr="Tiny"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rIdImg1"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#.as_slice(),
            ),
            (
                "xl/drawings/_rels/drawing1.xml.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/></Relationships>"#.as_slice(),
            ),
        ] {
            zip.start_file(name, options).expect("part");
            zip.write_all(data).expect("write part");
        }
        zip.start_file("xl/media/image1.png", options)
            .expect("media");
        zip.write_all(TINY_PNG).expect("write media");
    }
    std::fs::write(&input, buf).expect("write input");
    let out_xlsx = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_xlsx.to_str().expect("xlsx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_xlsx).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    assert!(
        names.iter().any(|name| name == "xl/media/image1.png"),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name == "xl/drawings/drawing1.xml"),
        "{names:?}"
    );
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet)
        .expect("read sheet");
    assert!(sheet.contains("<drawing r:id=\"rIdDraw1\"/>"), "{sheet}");
    let out_pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = std::fs::read(&out_pdf).expect("read pdf");
    let pdf_text = String::from_utf8_lossy(&pdf);
    assert!(
        pdf_text.contains("/Subtype /Image"),
        "xlsx->pdf missing image"
    );
    let out_pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pptx_bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut pptx = zip::ZipArchive::new(std::io::Cursor::new(pptx_bytes)).expect("open pptx");
    let mut slide = String::new();
    pptx.by_name("ppt/slides/slide1.xml")
        .expect("slide1")
        .read_to_string(&mut slide)
        .expect("read slide");
    assert!(
        slide.contains("<p:pic>"),
        "xlsx->pptx missing picture: {slide}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_cross_sheet_wildcard_and_date_formulas() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-formula-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("formulas.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Summary" sheetId="1"/><sheet name="Detail" sheetId="2"/></sheets></workbook>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>app</t></is></c><c r="B1"><f>Detail!A1+1</f><v>0</v></c><c r="C1"><f>SUM(Detail!A1:A3)</f><v>0</v></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>apricot</t></is></c><c r="B2"><f>COUNTIF(A1:A2,"ap*")</f><v>0</v></c><c r="C2"><f>1E3+1</f><v>0</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>banana</t></is></c><c r="B3"><f>DATE(2026,12,31)</f><v>0</v></c><c r="C3"><f>YEAR(B3)</f><v>0</v></c></row><row r="4"><c r="A4"><v>2</v></c><c r="B4"><v>10</v></c><c r="C4"><f>SUMPRODUCT(Detail!A1:A3,Detail!A1:A3)</f><v>0</v></c></row><row r="5"><c r="A5"><v>3</v></c><c r="B5"><v>20</v></c><c r="C5"><f>IFS(A4&gt;5,"big",A4&gt;1,"mid",TRUE,"small")</f><v>0</v></c></row><row r="6"><c r="A6"><v>7</v></c><c r="B6"><v>30</v></c><c r="C6"><f>XLOOKUP(7,Detail!A1:A3,Detail!A1:A3)</f><v>0</v></c></row></sheetData></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>5</v></c></row><row r="2"><c r="A2"><v>7</v></c></row><row r="3"><c r="A3"><v>9</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let out_xlsx = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_xlsx.to_str().expect("xlsx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_xlsx).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
    let mut sheet1 = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet1)
        .expect("read sheet1");
    for needle in [
        "<f>Detail!A1+1</f><v>6</v>",
        "<f>SUM(Detail!A1:A3)</f><v>21</v>",
        "<f>COUNTIF(A1:A2,&quot;ap*&quot;)</f><v>2</v>",
        "<f>1E3+1</f><v>1001</v>",
        "<f>DATE(2026,12,31)</f><v>46387</v>",
        "<f>YEAR(B3)</f><v>2026</v>",
        "<f>SUMPRODUCT(Detail!A1:A3,Detail!A1:A3)</f><v>155</v>",
        "<f>IFS(A4&gt;5,&quot;big&quot;,A4&gt;1,&quot;mid&quot;,TRUE,&quot;small&quot;)</f><v>mid</v>",
        "<f>XLOOKUP(7,Detail!A1:A3,Detail!A1:A3)</f><v>7</v>",
    ] {
        assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
    }
    let out_pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", out_pdf.to_str().expect("pdf")]);
    let plain = stdout(&text);
    for needle in ["6", "21", "1001", "46387", "2026", "155", "mid"] {
        assert!(plain.contains(needle), "pdf text missing {needle}: {plain}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_sections_place_table_image_and_columns() {
    use std::io::Write as _;
    const TINY_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let dir = std::env::temp_dir().join(format!("pagella-docx-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("sections.docx");
    let mut columns = String::new();
    for index in 0..50 {
        columns.push_str(&format!(
            "<w:p><w:r><w:t>ColumnFlow {index:02}</w:t></w:r></w:p>"
        ));
    }
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/header2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><w:body><w:p><w:r><w:t>SectionOneBody</w:t></w:r></w:p><w:tbl><w:tblGrid><w:gridCol w:w="1440"/><w:gridCol w:w="1440"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>CellA</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>CellB</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><wp:docPr id="1" name="Pic" descr="Tiny"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p>{columns}<w:sectPr><w:headerReference w:type="first" r:id="rIdH2"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/><w:cols w:num="2" w:space="720"/><w:titlePg/></w:sectPr></w:body></w:document>"#
    );
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdH2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header2.xml"/><Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/pic.png"/></Relationships>"#;
    let header = |text: &str| {
        format!(
            r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#
        )
    };
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in [
            ("[Content_Types].xml", content_types.as_bytes()),
            ("_rels/.rels", root_rels.as_bytes()),
            ("word/document.xml", document.as_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            (
                "word/header1.xml",
                header("Default Header Page {{PAGE}} of {{NUMPAGES}}").as_bytes(),
            ),
            ("word/header2.xml", header("First Header").as_bytes()),
        ] {
            zip.start_file(name, options).expect("part");
            zip.write_all(content).expect("write part");
        }
        zip.start_file("word/media/pic.png", options)
            .expect("media");
        zip.write_all(TINY_PNG).expect("write media");
    }
    std::fs::write(&input, buf).expect("write input");
    let pdf = dir.join("sections.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf_bytes = std::fs::read(&pdf).expect("read pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_text.contains("/Subtype /Image"), "image missing");
    let mut boxes: Vec<(f64, f64)> = Vec::new();
    let mut rest = pdf_text.as_ref();
    while let Some(pos) = rest.find("/MediaBox [0 0 ") {
        rest = &rest[pos + "/MediaBox [0 0 ".len()..];
        let Some(end) = rest.find(']') else {
            break;
        };
        let values: Vec<f64> = rest[..end]
            .split_whitespace()
            .filter_map(|part| part.parse::<f64>().ok())
            .collect();
        if values.len() == 2 {
            boxes.push((values[0], values[1]));
        }
        rest = &rest[end..];
    }
    assert!(boxes.len() >= 2, "expected two pages, got {boxes:?}");
    assert!(
        (boxes[0].0 - 595.0).abs() <= 1.0 && (boxes[0].1 - 842.0).abs() <= 1.0,
        "portrait section MediaBox: {boxes:?}"
    );
    assert!(
        boxes
            .iter()
            .any(|(w, h)| (*w - 842.0).abs() <= 1.0 && (*h - 595.0).abs() <= 1.0),
        "landscape section MediaBox missing: {boxes:?}"
    );
    let text = pagella(&["text", "--json", pdf.to_str().expect("pdf")]);
    assert_eq!(
        text.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&text.stderr)
    );
    let value: Value = serde_json::from_slice(&text.stdout).expect("text json");
    let pages = value["pages"].as_array().expect("pages");
    assert!(pages.len() >= 2, "pages: {pages:?}");
    let page_text = |page: &Value| -> String {
        page["spans"]
            .as_array()
            .map(|spans| {
                spans
                    .iter()
                    .map(|span| span["text"].as_str().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default()
    };
    let first: String = page_text(&pages[0])
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let second: String = page_text(&pages[1])
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    assert!(
        first.contains("SectionOneBody") && first.contains("CellA") && first.contains("CellB"),
        "table must be on section 1 page: {first}"
    );
    assert!(
        !first.contains("ColumnFlow"),
        "section 2 content leaked into page 1: {first}"
    );
    assert!(
        first.contains("DefaultHeaderPage1of2"),
        "running header on page 1: {first}"
    );
    assert!(
        second.contains("ColumnFlow") && second.contains("FirstHeader"),
        "section 2 page: {second}"
    );
    assert!(
        !first.contains("{{PAGE}}")
            && !first.contains("{{NUMPAGES}}")
            && !second.contains("{{PAGE}}")
            && !second.contains("{{NUMPAGES}}"),
        "placeholder leaked: {first} | {second}"
    );
    let mut left = 0usize;
    let mut right = 0usize;
    for span in pages[1]["spans"].as_array().expect("spans") {
        let span_text = span["text"].as_str().unwrap_or("");
        if !span_text.contains("ColumnFlow") {
            continue;
        }
        let x = span["bbox"]
            .as_array()
            .and_then(|bbox| bbox.first())
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if x < 300.0 {
            left += 1;
        } else {
            right += 1;
        }
    }
    assert!(
        left > 0 && right > 0,
        "two-column layout expected: left={left} right={right}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_page_placeholders_in_pptx_epub_ofd() {
    use std::io::{Read, Write as _};
    let dir = std::env::temp_dir().join(format!("pagella-docx-pages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("pages.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>First section</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:footerReference w:type="default" r:id="rIdF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>Second section</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdF1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/></Relationships>"#;
    let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Page {{PAGE}} of {{NUMPAGES}}</w:t></w:r></w:p></w:hdr>"#;
    let footer = r#"<?xml version="1.0"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Footer {{PAGE}}</w:t></w:r></w:p></w:ftr>"#;
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in [
            ("[Content_Types].xml", content_types),
            ("_rels/.rels", root_rels),
            ("word/document.xml", document),
            ("word/_rels/document.xml.rels", rels),
            ("word/header1.xml", header),
            ("word/footer1.xml", footer),
        ] {
            zip.start_file(name, options).expect("part");
            zip.write_all(content.as_bytes()).expect("write part");
        }
    }
    std::fs::write(&input, buf).expect("write input");
    let out_pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slides = String::new();
    let mut slide_texts = Vec::new();
    for name in ["ppt/slides/slide1.xml", "ppt/slides/slide2.xml"] {
        let mut slide = String::new();
        archive
            .by_name(name)
            .expect("slide part")
            .read_to_string(&mut slide)
            .expect("read slide");
        slides.push_str(&slide);
        slide_texts.push(slide);
    }
    assert!(
        slides.contains("Page 2 of 2"),
        "pptx page placeholders not expanded: {slides}"
    );
    assert!(
        slide_texts[0].contains("Page 1 of 2") && slide_texts[0].contains("Footer 1"),
        "pptx slide1 running header/footer missing: {}",
        slide_texts[0]
    );
    assert!(
        slide_texts[1].contains("Page 2 of 2") && slide_texts[1].contains("Footer 2"),
        "pptx slide2 running header/footer missing: {}",
        slide_texts[1]
    );
    assert!(
        !slides.contains("{{PAGE}}") && !slides.contains("{{NUMPAGES}}"),
        "pptx placeholder literal: {slides}"
    );
    let out_epub = dir.join("out.epub");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_epub.to_str().expect("epub"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_epub).expect("read epub");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open epub");
    let mut chapters = String::new();
    let mut chapter_texts = Vec::new();
    for name in ["OEBPS/chapter1.xhtml", "OEBPS/chapter2.xhtml"] {
        let mut chapter = String::new();
        archive
            .by_name(name)
            .expect("chapter part")
            .read_to_string(&mut chapter)
            .expect("read chapter");
        chapters.push_str(&chapter);
        chapter_texts.push(chapter);
    }
    assert!(
        chapters.contains("Page 2 of 2"),
        "epub page placeholders not expanded: {chapters}"
    );
    assert!(
        chapter_texts[0].contains("Page 1 of 2") && chapter_texts[0].contains("Footer 1"),
        "epub chapter1 running header/footer missing: {}",
        chapter_texts[0]
    );
    assert!(
        chapter_texts[1].contains("Page 2 of 2") && chapter_texts[1].contains("Footer 2"),
        "epub chapter2 running header/footer missing: {}",
        chapter_texts[1]
    );
    assert!(
        !chapters.contains("{{PAGE}}") && !chapters.contains("{{NUMPAGES}}"),
        "epub placeholder literal: {chapters}"
    );
    let out_ofd = dir.join("out.ofd");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_ofd.to_str().expect("ofd"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_ofd).expect("read ofd");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open ofd");
    let mut pages = String::new();
    let mut page_texts = Vec::new();
    for name in [
        "Doc_0/Pages/Page_0/Content.xml",
        "Doc_0/Pages/Page_1/Content.xml",
    ] {
        let mut page = String::new();
        archive
            .by_name(name)
            .expect("ofd page part")
            .read_to_string(&mut page)
            .expect("read ofd page");
        pages.push_str(&page);
        page_texts.push(page);
    }
    assert!(
        pages.contains("Page 2 of 2"),
        "ofd page placeholders not expanded: {pages}"
    );
    assert!(
        page_texts[0].contains("Page 1 of 2") && page_texts[0].contains("Footer 1"),
        "ofd page0 running header/footer missing: {}",
        page_texts[0]
    );
    assert!(
        page_texts[1].contains("Page 2 of 2") && page_texts[1].contains("Footer 2"),
        "ofd page1 running header/footer missing: {}",
        page_texts[1]
    );
    assert!(
        !pages.contains("{{PAGE}}") && !pages.contains("{{NUMPAGES}}"),
        "ofd placeholder literal: {pages}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_seq_date_if_fields_round_trip() {
    use std::io::{Read, Write as _};
    let dir = std::env::temp_dir().join(format!("pagella-docx-fields-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("fields.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Fig </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;yyyy-MM-dd&quot; "><w:r><w:t>2026-12-31</w:t></w:r></w:fldSimple><w:r><w:t> </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> IF 1=1 "Yes" "No" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Yes</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:sectPr/></w:body></w:document>"#;
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in [
            ("[Content_Types].xml", content_types),
            ("_rels/.rels", root_rels),
            ("word/document.xml", document),
        ] {
            zip.start_file(name, options).expect("part");
            zip.write_all(content.as_bytes()).expect("write part");
        }
    }
    std::fs::write(&input, buf).expect("write input");
    let out_docx = dir.join("out.docx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_docx.to_str().expect("docx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_docx).expect("read docx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open docx");
    let mut document = String::new();
    archive
        .by_name("word/document.xml")
        .expect("document")
        .read_to_string(&mut document)
        .expect("read document");
    assert!(
        document.contains(r#"<w:fldSimple w:instr="SEQ Figure \* ARABIC">"#),
        "SEQ field lost: {document}"
    );
    assert!(
        document.contains(r#"<w:fldSimple w:instr="DATE \@ &quot;yyyy-MM-dd&quot;">"#),
        "DATE field lost: {document}"
    );
    assert!(
        document.contains(r#"<w:fldSimple w:instr="IF 1=1 &quot;Yes&quot; &quot;No&quot;">"#),
        "IF field lost: {document}"
    );
    assert!(!document.contains("{{FLD:"), "token leaked: {document}");
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        out_docx.to_str().expect("docx"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let date_marker = "DATE \\@ &quot;yyyy-MM-dd&quot;";
    let date_position = document
        .find(date_marker)
        .unwrap_or_else(|| panic!("DATE instruction missing: {document}"));
    let after_date = &document[date_position..];
    let text_start = after_date
        .find("<w:t")
        .and_then(|position| {
            after_date[position..]
                .find('>')
                .map(|end| position + end + 1)
        })
        .expect("DATE cached text start");
    let text_end = after_date[text_start..]
        .find("</w:t>")
        .map(|offset| text_start + offset)
        .expect("DATE cached text end");
    let date_text: String = after_date[text_start..text_end]
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    assert_eq!(date_text.len(), 10, "DATE display: {date_text}");
    assert!(
        date_text.as_bytes().get(4) == Some(&b'-') && date_text.as_bytes().get(7) == Some(&b'-'),
        "DATE display format: {date_text}"
    );
    assert!(
        plain.contains("Fig1") && plain.contains(&date_text) && plain.contains("Yes"),
        "field display text missing: {plain}"
    );
    assert!(!plain.contains("{{FLD:"), "field token leaked: {plain}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_chart_pivot_vba_and_visual_styles_to_pdf_pptx() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-visual-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("styled.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Styled" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/theme/theme1.xml",
            br#"<?xml version="1.0"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme></a:themeElements></a:theme>"#.as_slice(),
        ),
        (
            "xl/styles.xml",
            br##"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><i/><sz val="14"/><color rgb="FFFF0000"/><name val="Arial"/></font><font><sz val="12"/><color theme="4"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style="thin"><color rgb="FF000000"/></left><right style="thin"/><top style="thin"/><bottom style="thin"/></border></borders><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="1" borderId="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment horizontal="center" vertical="center" wrapText="1"/></xf><xf numFmtId="0" fontId="2" fillId="0" borderId="0" applyFont="1"/></cellXfs><dxfs count="1"><dxf><font><b/><color rgb="FFFF00FF"/></font><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/></patternFill></fill></dxf></dxfs></styleSheet>"##.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Styled</t></is></c><c r="B1" s="2" t="inlineStr"><is><t>Theme</t></is></c><c r="C1" t="inlineStr"><is><t>Plain</t></is></c></row><row r="2"><c r="B2" s="1" t="inlineStr"><is><t>Merged</t></is></c><c r="C2" s="1" t="inlineStr"><is><t></t></is></c></row><row r="1"><c r="D1"><v>5</v></c><c r="E1" t="inlineStr"><is><r><rPr><b/><color rgb="FF00B0F0"/></rPr><t>Rich</t></r><r><t> Text</t></r></is></c></row></sheetData><conditionalFormatting sqref="D1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting><mergeCells count="1"><mergeCell ref="B2:C2"/></mergeCells><drawing r:id="rIdDraw1"/></worksheet>"#.as_slice(),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDraw1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/drawings/drawing1.xml",
            br#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="1828800" cy="914400"/><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rIdChart1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#.as_slice(),
        ),
        (
            "xl/drawings/_rels/drawing1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdChart1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/charts/chart1.xml",
            br#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:pt idx="0"><c:v>10</c:v></c:pt><c:pt idx="1"><c:v>20</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:ser><c:idx val="1"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:tx><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>30</c:v></c:pt><c:pt idx="1"><c:v>40</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#.as_slice(),
        ),
        (
            "xl/pivotTables/pivotTable1.xml",
            br#"<?xml version="1.0"?><pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1"/>"#.as_slice(),
        ),
        ("xl/vbaProject.bin", b"vba-bytes".as_slice()),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let pdf = dir.join("styled.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf_bytes = std::fs::read(&pdf).expect("read pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(
        pdf_text.contains("/Subtype /Image"),
        "chart image XObject missing in PDF"
    );
    assert!(pdf_text.contains("2 Tr"), "bold render mode missing in PDF");
    assert!(
        pdf_text.contains("1.000 0.000 0.000 rg"),
        "red text color missing in PDF"
    );
    assert!(
        pdf_text.contains("1.000 1.000 0.000 rg"),
        "yellow cell fill missing in PDF"
    );
    assert_eq!(
        pdf_text.matches("1.000 1.000 0.000 rg").count(),
        2,
        "merged styled cells must draw one fill rectangle for B2:C2 plus A1"
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for needle in [
        "Chart:Sales(bar,2series)",
        "Categories:Q1,Q2",
        "Series:North:10,20",
        "Series:South:30,40",
        "Styled",
        "Theme",
        "Plain",
        "Merged",
        "RichText",
    ] {
        assert!(plain.contains(needle), "PDF text missing {needle}: {plain}");
    }
    let pptx = dir.join("styled.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slide = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .expect("slide1")
        .read_to_string(&mut slide)
        .expect("read slide");
    assert!(
        slide.contains("<p:pic"),
        "chart picture missing in PPTX: {slide}"
    );
    for needle in [
        "Chart: Sales (bar, 2 series)",
        "Series: North: 10, 20",
        "Series: South: 30, 40",
        "b=\"1\"",
        "i=\"1\"",
        "val=\"FF0000\"",
        "val=\"FFFF00\"",
        "val=\"4472C4\"",
        "algn=\"ctr\"",
        "<a:t>Styled</a:t>",
        "<a:t>Theme</a:t>",
        "<a:t>Rich</a:t>",
        "00FF00",
        "FF00FF",
        "00B0F0",
    ] {
        assert!(slide.contains(needle), "PPTX missing {needle}: {slide}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_formula_text_3d_1904_and_array_to_pdf_and_xlsx() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-f3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("formula3.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><workbookPr date1904="1"/><sheets><sheet name="Sheet1" sheetId="1"/><sheet name="Sheet2" sheetId="2"/><sheet name="Sheet3" sheetId="3"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br###"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>TEXT(DATE(2026,12,31),"yyyy-mm-dd")</f><v>0</v></c><c r="C1"><f>SUM(Sheet1:Sheet3!A1)</f><v>0</v></c><c r="D1"><f>COUNTBLANK(E1:G1)</f><v>0</v></c></row><row r="2"><c r="A2"><f t="array" ref="A2">SUM({1,2,3})</f><v>0</v></c><c r="B2"><f>TEXT(1234.567,"#,##0.00")</f><v>0</v></c><c r="C2"><f>[Book1.xlsx]Sheet1!A1+1</f><v>0</v></c></row></sheetData></worksheet>"###.as_slice(),
        ),
        (
            "xl/worksheets/sheet2.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>2</v></c></row></sheetData></worksheet>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet3.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>3</v></c></row></sheetData></worksheet>"#.as_slice(),
        ),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let out_xlsx = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_xlsx.to_str().expect("xlsx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_xlsx).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
    let mut sheet1 = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet1)
        .expect("read sheet1");
    for needle in [
        "<f>TEXT(DATE(2026,12,31),&quot;yyyy-mm-dd&quot;)</f><v>2026-12-31</v>",
        "<f>SUM(Sheet1:Sheet3!A1)</f><v>6</v>",
        "<f>COUNTBLANK(E1:G1)</f><v>3</v>",
        "<f t=\"array\" ref=\"A2\">SUM({1,2,3})</f><v>6</v>",
        "<f>TEXT(1234.567,&quot;#,##0.00&quot;)</f><v>1,234.57</v>",
        "<f>[Book1.xlsx]Sheet1!A1+1</f><v>#REF!</v>",
    ] {
        assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
    }
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for needle in ["2026-12-31", "1,234.57", "6", "3", "#REF!"] {
        assert!(plain.contains(needle), "PDF text missing {needle}: {plain}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_dynamic_arrays_external_parts_and_text_formats() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-f5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("formula5.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rIdExt1"/></externalReferences></workbook>"#.as_slice(),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rIdExt1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/externalLinks/externalLink1.xml",
            br#"<?xml version="1.0"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"><sheetNames><sheetName val="Data"/></sheetNames><sheetDataSet><sheetData sheetId="0"><row r="1"><cell r="A1"><v>42</v></cell></row></sheetData></sheetDataSet></externalBook></externalLink>"#.as_slice(),
        ),
        (
            "xl/externalLinks/_rels/externalLink1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="Book1.xlsx"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br###"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f>SEQUENCE(3)</f><v>0</v></c><c r="B1"><f>TEXT(0.75,"h:mm AM/PM")</f><v>0</v></c><c r="C1"><f>TIME(12,30,0)</f><v>0</v></c></row><row r="2"><c r="D2"><f>[Book1.xlsx]Data!A1+1</f><v>0</v></c><c r="E2"><f>SEARCH("a*","abc")</f><v>0</v></c></row></sheetData></worksheet>"###.as_slice(),
        ),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let out_xlsx = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_xlsx.to_str().expect("xlsx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_xlsx).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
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
    let mut sheet1 = String::new();
    {
        archive
            .by_name("xl/workbook.xml")
            .expect("workbook")
            .read_to_string(&mut workbook)
            .expect("read workbook");
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .expect("sheet1")
            .read_to_string(&mut sheet1)
            .expect("read sheet1");
    }
    assert!(
        workbook.contains(
            "<externalReferences><externalReference r:id=\"rIdExt1\"/></externalReferences>"
        ),
        "workbook: {workbook}"
    );
    for needle in [
        "<f t=\"array\" ref=\"A1:A3\">SEQUENCE(3)</f><v>1</v>",
        "<c r=\"A2\"><v>2</v></c>",
        "<f>TEXT(0.75,&quot;h:mm AM/PM&quot;)</f><v>6:00 PM</v>",
        "<f>TIME(12,30,0)</f><v>0.5208333333333334</v>",
        "<f>[Book1.xlsx]Data!A1+1</f><v>43</v>",
        "<f>SEARCH(&quot;a*&quot;,&quot;abc&quot;)</f><v>1</v>",
    ] {
        assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
    }
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for needle in ["6:00PM", "43"] {
        assert!(plain.contains(needle), "PDF text missing {needle}: {plain}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_rich_decorations_and_conditional_scale_to_pdf_pptx() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-r70-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("decor.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1"/></sheets></workbook>"#.as_slice(),
        ),
        (
            "xl/styles.xml",
            br#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#.as_slice(),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/doc" TargetMode="External"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><u/><strike/><rFonts ascii="Arial"/><vertAlign val="superscript"/><highlight val="yellow"/></rPr><t>Decor</t></r><r><rPr><shd fill="FF00FF00"/></rPr><t> Shade</t></r></is></c><c r="B1"><v>0</v></c><c r="C1"><v>10</v></c><c r="D1" t="inlineStr"><is><t>Link</t></is></c></row><row r="2"><c r="B2"><v>50</v></c><c r="C2"><v>20</v></c></row><row r="3"><c r="B3"><v>100</v></c></row></sheetData><conditionalFormatting sqref="B1:B3"><cfRule type="colorScale" priority="1"><colorScale><cfvo type="min"/><cfvo type="max"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/></colorScale></cfRule></conditionalFormatting><conditionalFormatting sqref="C1:C2"><cfRule type="dataBar" priority="2"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting><hyperlinks><hyperlink ref="D1" r:id="rId1"/></hyperlinks></worksheet>"#.as_slice(),
        ),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf_bytes = std::fs::read(&pdf).expect("read pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    for needle in [
        "0.600 w",
        "1.000 1.000 0.000 rg",
        "1.000 0.000 0.000 rg",
        "0.502 0.502 0.000 rg",
        "0.000 1.000 0.000 rg",
        "0.388 0.557 0.776 rg",
        "/Subtype /Link",
        "/URI (https://example.com/doc)",
    ] {
        assert!(pdf_text.contains(needle), "PDF missing {needle}");
    }
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    assert!(
        plain.contains("Decor") && plain.contains("Shade"),
        "PDF text: {plain}"
    );
    let pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slide = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .expect("slide1")
        .read_to_string(&mut slide)
        .expect("read slide");
    for needle in [
        "u=\"sng\"",
        "strike=\"sngStrike\"",
        "baseline=\"30000\"",
        "<a:highlight><a:srgbClr val=\"FFFF00\"/></a:highlight>",
        "<a:latin typeface=\"Arial\"/>",
        "val=\"FF0000\"",
        "val=\"00FF00\"",
        "val=\"638EC6\"",
    ] {
        assert!(slide.contains(needle), "PPTX missing {needle}: {slide}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_xlsx_dynamic_array_external_cache_and_text_time() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-xlsx-f4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("formula4.xlsx");
    let xlsx = zip_bytes(&[
        (
            "xl/workbook.xml",
            br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rIdExt1"/></externalReferences></workbook>"#.as_slice(),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rIdExt1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/externalLinks/externalLink1.xml",
            br#"<?xml version="1.0"?><externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><externalBook r:id="rId1"><sheetNames><sheetName val="Data"/></sheetNames><sheetDataSet><sheetData sheetId="0"><row r="1"><cell r="A1"><v>42</v></cell></row><row r="2"><cell r="A2"><v>8</v></cell></row><row r="3"><cell r="A3"><v>9</v></cell></row></sheetData></sheetDataSet></externalBook></externalLink>"#.as_slice(),
        ),
        (
            "xl/externalLinks/_rels/externalLink1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="Book1.xlsx"/></Relationships>"#.as_slice(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            br###"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f t="array" ref="A1:C1">{1,2,3}</f><v>0</v></c></row><row r="2"><c r="A2"><f>[Book1.xlsx]Data!A1</f><v>0</v></c><c r="B2"><f>TEXT(0.5,"hh:mm")</f><v>0</v></c><c r="C2"><f>TRIM("  a  b  ")</f><v>0</v></c></row><row r="3"><c r="A3"><f>SUM([Book1.xlsx]Data!A1:A3)</f><v>0</v></c></row></sheetData></worksheet>"###.as_slice(),
        ),
    ]);
    std::fs::write(&input, xlsx).expect("write input");
    let out_xlsx = dir.join("out.xlsx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_xlsx.to_str().expect("xlsx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_xlsx).expect("read out xlsx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open xlsx");
    let mut sheet1 = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .expect("sheet1")
        .read_to_string(&mut sheet1)
        .expect("read sheet1");
    for needle in [
        "<f t=\"array\" ref=\"A1:C1\">{1,2,3}</f><v>1</v>",
        "<c r=\"B1\"><v>2</v></c>",
        "<c r=\"C1\"><v>3</v></c>",
        "<f>[Book1.xlsx]Data!A1</f><v>42</v>",
        "<f>TEXT(0.5,&quot;hh:mm&quot;)</f><v>12:00</v>",
        "<f>TRIM(&quot;  a  b  &quot;)</f><v>a b</v>",
        "<f>SUM([Book1.xlsx]Data!A1:A3)</f><v>59</v>",
    ] {
        assert!(sheet1.contains(needle), "missing {needle}: {sheet1}");
    }
    let pdf = dir.join("formula4.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    for needle in ["42", "12:00", "ab", "59"] {
        assert!(plain.contains(needle), "PDF text missing {needle}: {plain}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_non_pdf_aux_notes_and_page_numbers() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-docx-auxnotes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("aux.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>SectionOneBody </w:t></w:r><w:r><w:footnoteReference w:id="5"/></w:r><w:r><w:t> end </w:t></w:r><w:r><w:commentReference w:id="2"/></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:footerReference w:type="default" r:id="rIdF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>SectionTwoBody</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdF1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/><Relationship Id="rIdFn" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/><Relationship Id="rIdCm" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/></Relationships>"#;
    let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Page {{PAGE}} of {{NUMPAGES}}</w:t></w:r></w:p></w:hdr>"#;
    let footer = r#"<?xml version="1.0"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Footer {{PAGE}}</w:t></w:r></w:p></w:ftr>"#;
    let footnotes = r#"<?xml version="1.0"?><w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="5"><w:p><w:r><w:t>Footnote body</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let comments = r#"<?xml version="1.0"?><w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="2" w:author="Alice" w:date="2026-01-02T03:04:05Z" w:initials="A"><w:p><w:r><w:t>Comment body</w:t></w:r></w:p></w:comment></w:comments>"#;
    let bytes = zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/footer1.xml", footer.as_bytes()),
        ("word/footnotes.xml", footnotes.as_bytes()),
        ("word/comments.xml", comments.as_bytes()),
    ]);
    std::fs::write(&input, bytes).expect("write input");
    let out_pptx = dir.join("aux.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slide_texts = Vec::new();
    for name in ["ppt/slides/slide1.xml", "ppt/slides/slide2.xml"] {
        let mut slide = String::new();
        archive
            .by_name(name)
            .expect("slide")
            .read_to_string(&mut slide)
            .expect("read slide");
        slide_texts.push(slide);
    }
    let slides = slide_texts.join("\n");
    assert!(
        slide_texts[0].contains("[1] Footnote body") && slide_texts[0].contains("Comment body"),
        "pptx slide1 must render referenced notes at bottom: {}",
        slide_texts[0]
    );
    assert!(
        slide_texts[0].contains("Alice") && slide_texts[0].contains("2026-01-02T03:04:05Z"),
        "pptx comment metadata missing: {}",
        slide_texts[0]
    );
    assert!(
        slide_texts[0].matches("[1]").count() >= 2,
        "pptx sequential footnote number and inline anchor missing: {}",
        slide_texts[0]
    );
    assert!(
        slide_texts[0]
            .matches("[Comment 2 by Alice (2026-01-02T03:04:05Z)]")
            .count()
            >= 2,
        "pptx inline comment anchor missing: {}",
        slide_texts[0]
    );
    assert!(
        !slide_texts[1].contains("Footnote body") && !slide_texts[1].contains("Comment body"),
        "pptx slide2 must not leak note body blocks: {}",
        slide_texts[1]
    );
    assert!(
        slide_texts[0].contains("Page 1 of 2") && slide_texts[1].contains("Page 2 of 2"),
        "pptx page numbers must match slide count: {slides}"
    );
    for literal in ["{{FN:1}}", "{{CM:2}}", "{{PAGE}}", "{{NUMPAGES}}"] {
        assert!(!slides.contains(literal), "pptx leaked {literal}: {slides}");
    }
    let out_epub = dir.join("aux.epub");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_epub.to_str().expect("epub"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_epub).expect("read epub");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open epub");
    let mut chapters = Vec::new();
    for name in ["OEBPS/chapter1.xhtml", "OEBPS/chapter2.xhtml"] {
        let mut chapter = String::new();
        archive
            .by_name(name)
            .expect("chapter")
            .read_to_string(&mut chapter)
            .expect("read chapter");
        chapters.push(chapter);
    }
    let epub_all = chapters.join("\n");
    assert!(
        chapters[0].contains("[1] Footnote body")
            && chapters[0].contains("Comment body")
            && chapters[0].contains("Alice"),
        "epub chapter1 must render referenced notes: {}",
        chapters[0]
    );
    assert!(
        !chapters[1].contains("Footnote body") && !chapters[1].contains("Comment body"),
        "epub chapter2 must not leak note body blocks: {}",
        chapters[1]
    );
    assert!(
        chapters[0].contains("Page 1 of 2") && chapters[1].contains("Page 2 of 2"),
        "epub page numbers must match chapter count: {epub_all}"
    );
    for literal in ["{{FN:1}}", "{{CM:2}}", "{{PAGE}}", "{{NUMPAGES}}"] {
        assert!(
            !epub_all.contains(literal),
            "epub leaked {literal}: {epub_all}"
        );
    }
    let out_ofd = dir.join("aux.ofd");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_ofd.to_str().expect("ofd"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_ofd).expect("read ofd");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open ofd");
    let mut ofd_pages = Vec::new();
    for name in [
        "Doc_0/Pages/Page_0/Content.xml",
        "Doc_0/Pages/Page_1/Content.xml",
    ] {
        let mut page = String::new();
        archive
            .by_name(name)
            .expect("ofd page")
            .read_to_string(&mut page)
            .expect("read ofd page");
        ofd_pages.push(page);
    }
    let ofd_all = ofd_pages.join("\n");
    assert!(
        ofd_pages[0].contains("[1] Footnote body")
            && ofd_pages[0].contains("Comment body")
            && ofd_pages[0].contains("Alice"),
        "ofd page0 must render referenced notes: {}",
        ofd_pages[0]
    );
    assert!(
        !ofd_pages[1].contains("Footnote body") && !ofd_pages[1].contains("Comment body"),
        "ofd page1 must not leak note body blocks: {}",
        ofd_pages[1]
    );
    assert!(
        ofd_pages[0].contains("Page 1 of 2") && ofd_pages[1].contains("Page 2 of 2"),
        "ofd page numbers must match page count: {ofd_all}"
    );
    for literal in ["{{FN:1}}", "{{CM:2}}", "{{PAGE}}", "{{NUMPAGES}}"] {
        assert!(
            !ofd_all.contains(literal),
            "ofd leaked {literal}: {ofd_all}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_continuous_sections_to_non_pdf_matches_pdf_pages() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-docx-cont-nonpdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("continuous.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>SecOneBody</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>SecTwoBody</w:t></w:r></w:p><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/></Relationships>"#;
    let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Page {{PAGE}} of {{NUMPAGES}}</w:t></w:r></w:p></w:hdr>"#;
    let bytes = zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
    ]);
    std::fs::write(&input, bytes).expect("write input");
    let pdf = dir.join("out.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", pdf.to_str().expect("pdf")]);
    let plain: String = stdout(&text)
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    assert!(
        plain.contains("SecOneBody") && plain.contains("SecTwoBody") && plain.contains("Page1of1"),
        "PDF continuous page mapping: {plain}"
    );
    let out_pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    assert!(
        archive.by_name("ppt/slides/slide2.xml").is_err(),
        "continuous sections must share one PPTX slide"
    );
    let mut slide1 = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .expect("slide1")
        .read_to_string(&mut slide1)
        .expect("read slide1");
    assert!(
        slide1.contains("SecOneBody")
            && slide1.contains("SecTwoBody")
            && slide1.contains("Page 1 of 1"),
        "pptx continuous page mapping: {slide1}"
    );
    let out_epub = dir.join("out.epub");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_epub.to_str().expect("epub"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_epub).expect("read epub");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open epub");
    assert!(
        archive.by_name("OEBPS/chapter2.xhtml").is_err(),
        "continuous sections must share one EPUB chapter"
    );
    let mut chapter1 = String::new();
    archive
        .by_name("OEBPS/chapter1.xhtml")
        .expect("chapter1")
        .read_to_string(&mut chapter1)
        .expect("read chapter1");
    assert!(
        chapter1.contains("SecOneBody")
            && chapter1.contains("SecTwoBody")
            && chapter1.contains("Page 1 of 1"),
        "epub continuous page mapping: {chapter1}"
    );
    let out_ofd = dir.join("out.ofd");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_ofd.to_str().expect("ofd"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_ofd).expect("read ofd");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open ofd");
    assert!(
        archive.by_name("Doc_0/Pages/Page_1/Content.xml").is_err(),
        "continuous sections must share one OFD page"
    );
    let mut page0 = String::new();
    archive
        .by_name("Doc_0/Pages/Page_0/Content.xml")
        .expect("page0")
        .read_to_string(&mut page0)
        .expect("read page0");
    assert!(
        page0.contains("SecOneBody")
            && page0.contains("SecTwoBody")
            && page0.contains("Page 1 of 1"),
        "ofd continuous page mapping: {page0}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_odd_page_blank_page_to_non_pdf() {
    use std::io::Read;
    let dir =
        std::env::temp_dir().join(format!("pagella-docx-blank-nonpdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("odd.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/header2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:r><w:t>SecOneBody</w:t></w:r></w:p><w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:headerReference w:type="even" r:id="rIdH2"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>SecTwoBody</w:t></w:r></w:p><w:sectPr><w:type w:val="oddPage"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdH2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header2.xml"/></Relationships>"#;
    let header = |text: &str| {
        format!(
            r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#
        )
    };
    let settings = r#"<?xml version="1.0"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:evenAndOddHeaders/></w:settings>"#;
    let bytes = zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
        (
            "word/header1.xml",
            header("Default {{PAGE}} of {{NUMPAGES}}").as_bytes(),
        ),
        (
            "word/header2.xml",
            header("Even {{PAGE}} of {{NUMPAGES}}").as_bytes(),
        ),
    ]);
    std::fs::write(&input, bytes).expect("write input");
    let out_pptx = dir.join("out.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    let mut slides = Vec::new();
    for name in [
        "ppt/slides/slide1.xml",
        "ppt/slides/slide2.xml",
        "ppt/slides/slide3.xml",
    ] {
        let mut slide = String::new();
        archive
            .by_name(name)
            .unwrap_or_else(|_| panic!("missing {name}"))
            .read_to_string(&mut slide)
            .expect("read slide");
        slides.push(slide);
    }
    assert!(
        slides[0].contains("SecOneBody") && slides[0].contains("Default 1 of 3"),
        "pptx slide1: {}",
        slides[0]
    );
    assert!(
        slides[1].contains("Even 2 of 3")
            && !slides[1].contains("SecOneBody")
            && !slides[1].contains("SecTwoBody"),
        "pptx blank parity slide must carry even header only: {}",
        slides[1]
    );
    assert!(
        slides[2].contains("SecTwoBody") && slides[2].contains("Default 3 of 3"),
        "pptx slide3: {}",
        slides[2]
    );
    let out_epub = dir.join("out.epub");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_epub.to_str().expect("epub"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_epub).expect("read epub");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open epub");
    let mut chapters = Vec::new();
    for name in [
        "OEBPS/chapter1.xhtml",
        "OEBPS/chapter2.xhtml",
        "OEBPS/chapter3.xhtml",
    ] {
        let mut chapter = String::new();
        archive
            .by_name(name)
            .unwrap_or_else(|_| panic!("missing {name}"))
            .read_to_string(&mut chapter)
            .expect("read chapter");
        chapters.push(chapter);
    }
    assert!(
        chapters[0].contains("SecOneBody") && chapters[0].contains("Default 1 of 3"),
        "epub chapter1: {}",
        chapters[0]
    );
    assert!(
        chapters[1].contains("Even 2 of 3")
            && !chapters[1].contains("SecOneBody")
            && !chapters[1].contains("SecTwoBody"),
        "epub blank parity chapter: {}",
        chapters[1]
    );
    assert!(
        chapters[2].contains("SecTwoBody") && chapters[2].contains("Default 3 of 3"),
        "epub chapter3: {}",
        chapters[2]
    );
    let out_ofd = dir.join("out.ofd");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_ofd.to_str().expect("ofd"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&out_ofd).expect("read ofd");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open ofd");
    let mut pages = Vec::new();
    for name in [
        "Doc_0/Pages/Page_0/Content.xml",
        "Doc_0/Pages/Page_1/Content.xml",
        "Doc_0/Pages/Page_2/Content.xml",
    ] {
        let mut page = String::new();
        archive
            .by_name(name)
            .unwrap_or_else(|_| panic!("missing {name}"))
            .read_to_string(&mut page)
            .expect("read ofd page");
        pages.push(page);
    }
    assert!(
        pages[0].contains("SecOneBody") && pages[0].contains("Default 1 of 3"),
        "ofd page0: {}",
        pages[0]
    );
    assert!(
        pages[1].contains("Even 2 of 3")
            && !pages[1].contains("SecOneBody")
            && !pages[1].contains("SecTwoBody"),
        "ofd blank parity page: {}",
        pages[1]
    );
    assert!(
        pages[2].contains("SecTwoBody") && pages[2].contains("Default 3 of 3"),
        "ofd page2: {}",
        pages[2]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_docx_long_section_records_page_mapping_loss() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("pagella-docx-long-loss-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let input = dir.join("long.docx");
    let content_types = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let mut paragraphs = String::new();
    for index in 0..120 {
        paragraphs.push_str(&format!(
            "<w:p><w:r><w:t>LongLine {index:03}</w:t></w:r></w:p>"
        ));
    }
    let document = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{paragraphs}<w:sectPr><w:headerReference w:type="default" r:id="rIdH1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000" w:header="600" w:footer="600" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdH1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/></Relationships>"#;
    let header = r#"<?xml version="1.0"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Page {{PAGE}} of {{NUMPAGES}}</w:t></w:r></w:p></w:hdr>"#;
    let bytes = zip_bytes(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
    ]);
    std::fs::write(&input, bytes).expect("write input");
    let pdf = dir.join("long.pdf");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        pdf.to_str().expect("pdf"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = pagella(&["text", "--json", pdf.to_str().expect("pdf")]);
    let value: Value = serde_json::from_slice(&text.stdout).expect("text json");
    let pdf_pages = value["pages"].as_array().expect("pages").len();
    assert!(
        pdf_pages >= 3,
        "long section must paginate in PDF: {pdf_pages}"
    );
    let out_pptx = dir.join("long.pptx");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_pptx.to_str().expect("pptx"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("docx_page_mapping_approximated"),
        "long section page mapping loss missing in stderr: {stderr}"
    );
    let bytes = std::fs::read(&out_pptx).expect("read pptx");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("open pptx");
    assert!(
        archive.by_name("ppt/slides/slide2.xml").is_err(),
        "non-PDF output keeps one slide per section"
    );
    let mut slide1 = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .expect("slide1")
        .read_to_string(&mut slide1)
        .expect("read slide1");
    assert!(
        slide1.contains("Page 1 of 1"),
        "non-PDF page numbers must match output pages: {slide1}"
    );
    let out_epub = dir.join("long.epub");
    let result = pagella(&[
        "convert",
        input.to_str().expect("input"),
        "-o",
        out_epub.to_str().expect("epub"),
    ]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("docx_page_mapping_approximated"),
        "epub page mapping loss missing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
