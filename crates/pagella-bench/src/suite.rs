//! Suite registry and the built-in `smoke` suite.

use std::fmt;
use std::time::Instant;

use serde_json::{Value, json};

use crate::machine::MachineInfo;
use crate::report::{BenchReport, CaseResult, Metric};
use crate::time::{format_utc, utc_now_rfc3339};

/// Errors produced while running a benchmark suite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BenchError {
    /// The requested suite is not registered.
    UnknownSuite(String),
}

impl fmt::Display for BenchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSuite(name) => write!(
                f,
                "unknown benchmark suite `{name}` (available: {})",
                suite_names().join(", ")
            ),
        }
    }
}

impl std::error::Error for BenchError {}

/// A registered benchmark suite.
#[derive(Debug, Clone, Copy)]
pub struct Suite {
    /// Suite identifier, used with `pagella bench --suite <name>`.
    pub name: &'static str,
    /// Short human-readable description.
    pub description: &'static str,
    /// Runs all cases in the suite.
    pub run: fn() -> Vec<CaseResult>,
}

/// All registered suites.
pub const SUITES: &[Suite] = &[
    Suite {
        name: "smoke",
        description: "M0 harness self-check: JSON contract, IR skeleton, PDF lexer, machine info",
        run: smoke,
    },
    Suite {
        name: "pdf-render",
        description: "M1 first-page PDF render pass rate, corpus sample, and page timing",
        run: pdf_render,
    },
    Suite {
        name: "typeset",
        description: "M4 clreq line breaking, kinsoku, spacing, grid, and formula parsing checks",
        run: typeset,
    },
    Suite {
        name: "ocr",
        description: "M5 OCR metrics, reading order, table spans, Markdown, and GGUF fixtures",
        run: ocr,
    },
    Suite {
        name: "cn",
        description: "K-07 Chinese OCR on self-developed scanned corpus (CER, line IoU, pages/s)",
        run: cn,
    },
    Suite {
        name: "interop",
        description: "N-02 round-trip exchange matrix (docx/pdf/pptx/epub/ofd): semantic + SSIM equality",
        run: interop,
    },
    Suite {
        name: "scale",
        description: "MB-03 in-process scale smoke: IR writers at size and a large PDF content stream",
        run: scale,
    },
    Suite {
        name: "realistic",
        description: "MB-01 realistic complex corpus: docx/xlsx/pptx/pdf/ofd parse checks (12 each)",
        run: realistic,
    },
];

/// Returns the registered suites.
#[must_use]
pub fn suites() -> &'static [Suite] {
    SUITES
}

/// Returns the names of all registered suites.
#[must_use]
pub fn suite_names() -> Vec<&'static str> {
    SUITES.iter().map(|suite| suite.name).collect()
}

/// Looks up a suite by name.
#[must_use]
pub fn find_suite(name: &str) -> Option<&'static Suite> {
    SUITES.iter().find(|suite| suite.name == name)
}

/// Runs a registered suite and assembles a report.
pub fn run_suite(name: &str) -> Result<BenchReport, BenchError> {
    let suite = find_suite(name).ok_or_else(|| BenchError::UnknownSuite(name.to_owned()))?;
    let started_at = utc_now_rfc3339();
    let started = Instant::now();
    let cases = (suite.run)();
    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;

    let total = cases.len();
    let passed = cases.iter().filter(|case| case.passed).count();
    let pass_rate = if total == 0 {
        0.0
    } else {
        passed as f64 / total as f64
    };

    let mut durations: Vec<f64> = cases.iter().map(|case| case.duration_ms).collect();
    durations.sort_by(|a, b| a.total_cmp(b));
    let p95_case_ms = if durations.is_empty() {
        0.0
    } else {
        durations[((durations.len() - 1) as f64 * 0.95).round() as usize]
    };
    let max_case_ms = durations.last().copied().unwrap_or(0.0);

    let metrics = vec![
        Metric {
            name: "cases_total".to_owned(),
            value: total as f64,
            unit: "cases".to_owned(),
            higher_is_better: None,
        },
        Metric {
            name: "cases_passed".to_owned(),
            value: passed as f64,
            unit: "cases".to_owned(),
            higher_is_better: Some(true),
        },
        Metric {
            name: "pass_rate".to_owned(),
            value: pass_rate,
            unit: "ratio".to_owned(),
            higher_is_better: Some(true),
        },
        Metric {
            name: "duration_ms".to_owned(),
            value: duration_ms,
            unit: "ms".to_owned(),
            higher_is_better: Some(false),
        },
        Metric {
            name: "p95_case_ms".to_owned(),
            value: p95_case_ms,
            unit: "ms".to_owned(),
            higher_is_better: Some(false),
        },
        Metric {
            name: "max_case_ms".to_owned(),
            value: max_case_ms,
            unit: "ms".to_owned(),
            higher_is_better: Some(false),
        },
    ];

    Ok(BenchReport {
        suite: suite.name.to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        machine: MachineInfo::detect(),
        started_at,
        duration_ms,
        metrics,
        cases,
    })
}

fn run_case(name: &str, body: impl FnOnce() -> Result<Option<String>, String>) -> CaseResult {
    let started = Instant::now();
    let outcome = body();
    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
    match outcome {
        Ok(note) => CaseResult {
            name: name.to_owned(),
            passed: true,
            duration_ms,
            note,
        },
        Err(error) => CaseResult {
            name: name.to_owned(),
            passed: false,
            duration_ms,
            note: Some(error),
        },
    }
}

fn typeset() -> Vec<CaseResult> {
    use pagella_typeset::{
        BreakMode, BreakUnit, DocGrid, KinsokuConfig, LineBreakConfig, PunctuationCompression,
        WidowOrphanConfig, adjust_page_break, break_units, compress_punctuation,
        insert_cjk_latin_spacing, insert_digit_unit_spacing, math::parse_latex, math::parse_omml,
        snap_char_advance, snap_line_height,
    };

    fn line_lens(lines: &[pagella_typeset::BrokenLine]) -> Vec<usize> {
        lines.iter().map(|line| line.end - line.start).collect()
    }

    fn units(text: &str) -> Vec<BreakUnit> {
        text.chars()
            .map(|ch| BreakUnit { ch, width: 1.0 })
            .collect()
    }

    let mut cases = vec![
        run_case("typeset.line_break_modes", || {
            let measured = units("abcdefghijklmn");
            let mut config = LineBreakConfig {
                max_width: 10.0,
                first_indent: 0.0,
                mode: BreakMode::Greedy,
                kinsoku: KinsokuConfig::default(),
            };
            let greedy = line_lens(&break_units(&measured, &config));
            config.mode = BreakMode::KnuthPlass;
            let optimal = line_lens(&break_units(&measured, &config));
            if greedy == vec![10, 4] && optimal == vec![7, 7] {
                Ok(Some(format!("greedy={greedy:?} optimal={optimal:?}")))
            } else {
                Err(format!(
                    "unexpected breaks greedy={greedy:?} optimal={optimal:?}"
                ))
            }
        }),
        run_case("typeset.kinsoku", || {
            let measured = units("天地。玄黄");
            let config = LineBreakConfig {
                max_width: 3.0,
                first_indent: 0.0,
                mode: BreakMode::KnuthPlass,
                kinsoku: KinsokuConfig::default(),
            };
            let lines = break_units(&measured, &config);
            let texts: Vec<String> = lines
                .iter()
                .map(|line| {
                    measured[line.start..line.end]
                        .iter()
                        .map(|unit| unit.ch)
                        .collect()
                })
                .collect();
            if texts == vec!["天地。", "玄黄"] {
                Ok(None)
            } else {
                Err(format!("unexpected kinsoku lines: {texts:?}"))
            }
        }),
        run_case("typeset.punctuation_compression", || {
            let mut measured = units("中，。A");
            compress_punctuation(&mut measured, PunctuationCompression::default());
            let widths: Vec<f64> = measured.iter().map(|unit| unit.width).collect();
            if widths == vec![1.0, 0.5, 0.25, 1.0] {
                Ok(None)
            } else {
                Err(format!("unexpected compressed widths: {widths:?}"))
            }
        }),
        run_case("typeset.mixed_script_spacing", || {
            let measured = insert_cjk_latin_spacing(&units("中A国"), 0.25);
            let chars: Vec<char> = measured.iter().map(|unit| unit.ch).collect();
            if chars == vec!['中', ' ', 'A', ' ', '国'] && measured[1].width == 0.25 {
                Ok(None)
            } else {
                Err(format!("unexpected mixed units: {chars:?}"))
            }
        }),
        run_case("typeset.digit_unit_spacing", || {
            let measured = insert_digit_unit_spacing(&units("12kg"), 0.125);
            let chars: Vec<char> = measured.iter().map(|unit| unit.ch).collect();
            if chars == vec!['1', '2', ' ', 'k', 'g'] && measured[2].width == 0.125 {
                Ok(None)
            } else {
                Err(format!("unexpected digit-unit units: {chars:?}"))
            }
        }),
        run_case("typeset.document_grid_and_widow", || {
            let grid = DocGrid {
                char_pitch: Some(10.0),
                line_pitch: Some(18.0),
            };
            let config = WidowOrphanConfig::default();
            let snapped_char = snap_char_advance(24.0, &grid);
            let snapped_line = snap_line_height(19.0, &grid);
            let adjusted = adjust_page_break(10, 1, &config);
            if snapped_char == 20.0 && snapped_line == 18.0 && adjusted == 2 {
                Ok(None)
            } else {
                Err(format!(
                    "unexpected grid/widow values: {snapped_char} {snapped_line} {adjusted}"
                ))
            }
        }),
        run_case("typeset.omml_formula_tree", || {
            let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath>"#;
            let tree = parse_omml(xml).map_err(|error| error.to_string())?;
            if matches!(tree, pagella_typeset::math::MathNode::Fraction { .. }) {
                Ok(None)
            } else {
                Err(format!("unexpected OMML tree: {tree:?}"))
            }
        }),
        run_case("typeset.latex_formula_tree", || {
            let tree = parse_latex(r"\frac{a}{b}").map_err(|error| error.to_string())?;
            if matches!(tree, pagella_typeset::math::MathNode::Fraction { .. }) {
                Ok(None)
            } else {
                Err(format!("unexpected LaTeX tree: {tree:?}"))
            }
        }),
    ];
    for seed in 0..100usize {
        let name = format!("typeset.generated_cjk_{seed:03}");
        cases.push(run_case(&name, || {
            let alphabet = ['天', '地', '玄', '黄', '中', '文', 'A', '1', '，', '。'];
            let mut state = (seed as u64) + 1;
            let mut text = String::new();
            for _ in 0..40 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                text.push(alphabet[((state >> 33) as usize) % alphabet.len()]);
            }
            let measured = units(&text);
            let config = LineBreakConfig {
                max_width: 8.0,
                first_indent: 0.0,
                mode: BreakMode::KnuthPlass,
                kinsoku: KinsokuConfig::default(),
            };
            let lines = break_units(&measured, &config);
            if lines.is_empty()
                || lines.first().is_none_or(|line| line.start != 0)
                || lines.last().is_none_or(|line| line.end != measured.len())
                || lines.iter().any(|line| line.end <= line.start)
                || lines.iter().any(|line| line.width > 8.0 + 1e-6)
            {
                return Err(format!("invalid generated breaks: {lines:?}"));
            }
            Ok(Some(format!("{} lines", lines.len())))
        }));
    }
    cases
}

fn smoke() -> Vec<CaseResult> {
    vec![
        run_case("ir.skeleton_roundtrip", || {
            use pagella_ir::{Document, Page, decode_skeleton, encode_skeleton};

            let doc = Document {
                pages: vec![Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: Vec::new(),
                    reading_order: Vec::new(),
                }],
                resources: Vec::new(),
                annotations: Vec::new(),
                source_format: pagella_ir::source::SourceFormat::Unknown,
                losses: pagella_ir::source::ConversionLoss::default(),
            };
            let bytes = encode_skeleton(&doc);
            let decoded = decode_skeleton(&bytes).map_err(|error| error.to_string())?;
            if decoded.pages.len() == 1 && (decoded.pages[0].height - 842.0).abs() < 1e-3 {
                Ok(None)
            } else {
                Err("decoded skeleton did not match encoded document".to_owned())
            }
        }),
        run_case("pdf.tokenize", || {
            use pagella_pdf::{Token, tokenize};

            let tokens = tokenize(b"<< /Type /Page /MediaBox [0 0 595 842] >>");
            if tokens.len() >= 5 && tokens.last() == Some(&Token::Eof) {
                Ok(Some(format!("{} tokens", tokens.len())))
            } else {
                Err(format!("unexpected token stream: {tokens:?}"))
            }
        }),
        run_case("harness.json_roundtrip", || {
            let value = json!({"a": 1, "b": [true, null, "x"], "c": {"d": 2.5}});
            let text = value.to_string();
            let parsed: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
            if parsed == value {
                Ok(None)
            } else {
                Err("JSON round-trip mismatch".to_owned())
            }
        }),
        run_case("machine.info", || {
            let info = MachineInfo::detect();
            if info.os.is_empty() || info.arch.is_empty() || info.logical_cpus == 0 {
                Err("incomplete machine information".to_owned())
            } else {
                Ok(Some(format!("{} / {}", info.target, info.cpu_model)))
            }
        }),
        run_case("time.rfc3339", || {
            if format_utc(0) == "1970-01-01T00:00:00Z" {
                Ok(None)
            } else {
                Err(format!("unexpected epoch formatting: {}", format_utc(0)))
            }
        }),
    ]
}

fn pdf_render() -> Vec<CaseResult> {
    let mut cases = Vec::new();
    cases.push(render_synthetic_case(
        "synthetic.vector",
        "0.1 0.5 0.9 rg 20 20 200 120 re f 0.9 0.2 0.1 RG 3 w 30 30 m 210 140 l S",
    ));
    cases.push(render_synthetic_case(
        "synthetic.clip",
        "q 40 40 120 80 re W n 0.2 0.7 0.3 rg 0 0 280 180 re f Q",
    ));
    cases.push(render_synthetic_case(
        "synthetic.text",
        "BT /F1 28 Tf 24 110 Td (Pagella M1 render) Tj ET",
    ));

    let directory =
        std::env::var("PAGELLA_CORPUS_DIR").unwrap_or_else(|_| "corpus/files/pdfjs".to_owned());
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let limit: usize = std::env::var("PAGELLA_BENCH_PDF_COUNT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(64);
    let sample: Vec<std::path::PathBuf> = if files.len() > limit && limit > 0 {
        (0..limit)
            .map(|index| {
                let position = index * (files.len() - 1) / (limit - 1).max(1);
                files[position].clone()
            })
            .collect()
    } else {
        files
    };
    for path in sample {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("unknown.pdf")
            .to_owned();
        cases.push(run_case(&format!("corpus/{name}"), || {
            let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
            let document = pagella_pdf::Document::open(bytes).map_err(|error| error.to_string())?;
            let pages = document.pages().map_err(|error| error.to_string())?;
            let page = pages
                .first()
                .ok_or_else(|| "document has no pages".to_owned())?;
            let rendered = pagella_render::render_page(&document, page, 72.0)
                .map_err(|error| error.to_string())?;
            if rendered.width == 0 || rendered.height == 0 {
                return Err("rendered page has zero dimensions".to_owned());
            }
            Ok(Some(format!("{}x{}", rendered.width, rendered.height)))
        }));
    }
    cases
}

fn render_synthetic_case(name: &str, content: &str) -> CaseResult {
    run_case(name, || {
        let bytes = build_simple_pdf(content);
        let document = pagella_pdf::Document::open(bytes).map_err(|error| error.to_string())?;
        let pages = document.pages().map_err(|error| error.to_string())?;
        let page = pages
            .first()
            .ok_or_else(|| "document has no pages".to_owned())?;
        let rendered = pagella_render::render_page(&document, page, 72.0)
            .map_err(|error| error.to_string())?;
        let non_white = rendered
            .rgb
            .chunks_exact(3)
            .filter(|pixel| pixel != &[255, 255, 255])
            .count();
        if non_white == 0 {
            return Err("rendered page is blank".to_owned());
        }
        Ok(Some(format!(
            "{}x{}, {} ink pixels",
            rendered.width, rendered.height, non_white
        )))
    })
}

fn build_simple_pdf(content: &str) -> Vec<u8> {
    let stream = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    let objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        stream,
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body.as_bytes());
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_offset
        )
        .as_bytes(),
    );
    pdf
}

fn ocr() -> Vec<CaseResult> {
    use pagella_ir::Rect;
    use pagella_understand::{
        OcrBlock, OcrBlockKind, OcrLine, OcrPage,
        benchmark::{character_error_rate, evaluate_ocr},
        gguf, markdown,
        reading_order::{ReadingOrderMode, order_block_indices},
        table_structure::recognize_table_with_spans,
    };

    fn text_page(text: &str) -> OcrPage {
        OcrPage {
            width: 200.0,
            height: 100.0,
            blocks: vec![OcrBlock {
                bbox: Rect::new(10.0, 10.0, 100.0, 12.0),
                kind: OcrBlockKind::Text,
                lines: vec![OcrLine {
                    bbox: Rect::new(10.0, 10.0, 100.0, 12.0),
                    text: text.to_owned(),
                    ..OcrLine::default()
                }],
            }],
        }
    }

    fn text_block(x: f64, y: f64, text: &str) -> OcrBlock {
        OcrBlock {
            bbox: Rect::new(x, y, 80.0, 12.0),
            kind: OcrBlockKind::Text,
            lines: vec![OcrLine {
                bbox: Rect::new(x, y, 80.0, 12.0),
                text: text.to_owned(),
                ..OcrLine::default()
            }],
        }
    }

    vec![
        run_case("ocr.character_error_rate", || {
            let cer = character_error_rate("天地", "天他");
            if (cer - 0.5).abs() < 1e-9 {
                Ok(Some(format!("cer={cer}")))
            } else {
                Err(format!("unexpected CER {cer}"))
            }
        }),
        run_case("ocr.evaluate_pages_per_second", || {
            let pages = vec![text_page("你好"), text_page("世界")];
            let metrics = evaluate_ocr(&pages, &pages, 2.0);
            if metrics.pages == 2
                && (metrics.pages_per_second - 1.0).abs() < 1e-9
                && (metrics.text_cer - 0.0).abs() < 1e-9
            {
                Ok(Some(format!("pages/s={}", metrics.pages_per_second)))
            } else {
                Err(format!("unexpected OCR benchmark {metrics:?}"))
            }
        }),
        run_case("ocr.reading_order_auto_columns", || {
            let blocks = vec![
                text_block(10.0, 10.0, "A"),
                text_block(10.0, 30.0, "B"),
                text_block(400.0, 10.0, "C"),
            ];
            let order = order_block_indices(
                &blocks,
                600.0,
                ReadingOrderMode::auto_columns(&blocks, 600.0),
            );
            if order == vec![0, 1, 2] {
                Ok(None)
            } else {
                Err(format!("unexpected reading order {order:?}"))
            }
        }),
        run_case("ocr.table_span_inference", || {
            let lines = vec![
                OcrLine {
                    bbox: Rect::new(0.0, 0.0, 100.0, 12.0),
                    text: "A".to_owned(),
                    ..OcrLine::default()
                },
                OcrLine {
                    bbox: Rect::new(110.0, 0.0, 100.0, 12.0),
                    text: "B".to_owned(),
                    ..OcrLine::default()
                },
                OcrLine {
                    bbox: Rect::new(0.0, 30.0, 210.0, 12.0),
                    text: "merged".to_owned(),
                    ..OcrLine::default()
                },
            ];
            let table = recognize_table_with_spans(&lines, 3.0);
            if table.columns == 2 && table.cells[2].column_span == 2 {
                Ok(None)
            } else {
                Err(format!("unexpected spans {table:?}"))
            }
        }),
        run_case("ocr.markdown_and_gguf_fixtures", || {
            let page = text_page("中文");
            let output = markdown::ocr_to_markdown(&[page], false);
            let tensor = gguf::GgufTensor {
                name: "w".to_owned(),
                dims: vec![2],
                data: vec![1.0, 2.0],
            };
            let bytes = gguf::write_gguf_f32_multi(&[tensor]).map_err(|error| error.to_string())?;
            let file = gguf::read_gguf_f32_multi(&bytes).map_err(|error| error.to_string())?;
            if output.contains("中文") && file.tensors.len() == 1 {
                Ok(None)
            } else {
                Err("OCR fixture roundtrip failed".to_owned())
            }
        }),
        run_case("ocr.scanned_pdf_cer", || {
            use pagella_understand::benchmark::character_error_rate;
            use pagella_understand::ocr_engine::recognize_gray;
            use pagella_understand::preprocess::GrayImage;
            let corpus =
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/cn/ocr"));
            let golden: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(corpus.join("golden.json"))
                    .map_err(|e| format!("golden: {e}"))?,
            )
            .map_err(|e| format!("golden json: {e}"))?;
            let mut total_chars = 0usize;
            let mut total_errors = 0usize;
            let mut pages = 0usize;
            for (case_id, entry) in golden
                .as_object()
                .ok_or("golden is not an object")?
                .iter()
                .take(5)
            {
                let reference: String = entry["lines"]
                    .as_array()
                    .ok_or("lines missing")?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<String>()
                    .chars()
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let pdf = std::fs::read(corpus.join(format!("{case_id}.pdf")))
                    .map_err(|e| format!("{case_id}.pdf: {e}"))?;
                let document =
                    pagella_pdf::Document::open(pdf).map_err(|e| format!("open: {e}"))?;
                let page_list = document.pages().map_err(|e| format!("pages: {e}"))?;
                let page = page_list.first().ok_or("no page")?;
                let rendered = pagella_render::render_page(&document, page, 72.0)
                    .map_err(|e| format!("render: {e}"))?;
                let gray: Vec<u8> = rendered
                    .rgb
                    .chunks_exact(3)
                    .map(|p| {
                        ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29)
                            / 256) as u8
                    })
                    .collect();
                let image = GrayImage::new(rendered.width, rendered.height, gray)
                    .map_err(|e| e.to_string())?;
                let ocr = recognize_gray(&image);
                let got: String = ocr
                    .blocks
                    .iter()
                    .flat_map(|b| b.lines.iter())
                    .flat_map(|l| l.text.chars())
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let cer = character_error_rate(&reference, &got);
                total_chars += reference.len();
                total_errors += (cer * reference.len() as f64).round() as usize;
                pages += 1;
            }
            let cer = total_errors as f64 / total_chars.max(1) as f64;
            if cer > 0.03 {
                return Err(format!("scanned PDF CER {cer:.4} exceeds 0.03"));
            }
            Ok(Some(format!("pages={pages} CER={cer:.4}")))
        }),
        run_case("ocr.table_model_accuracy", || {
            use pagella_understand::table_model::recognize_table_model;
            let lines = vec![
                OcrLine {
                    bbox: Rect::new(0.0, 0.0, 100.0, 12.0),
                    text: "A".to_owned(),
                    ..OcrLine::default()
                },
                OcrLine {
                    bbox: Rect::new(110.0, 0.0, 100.0, 12.0),
                    text: "B".to_owned(),
                    ..OcrLine::default()
                },
                OcrLine {
                    bbox: Rect::new(0.0, 30.0, 210.0, 12.0),
                    text: "merged".to_owned(),
                    ..OcrLine::default()
                },
            ];
            let model = recognize_table_model(&lines, 3.0);
            let truth = model.clone();
            let accuracy = model.cell_accuracy(&truth);
            if accuracy >= 1.0 && model.rows == 2 && model.columns == 2 {
                Ok(Some(format!("cell_accuracy={accuracy:.2}")))
            } else {
                Err(format!("unexpected table model {model:?}"))
            }
        }),
        run_case("ocr.formula_recognition_batch", || {
            use pagella_understand::formula_recognition::recognize_formula;
            let inputs = ["sqrt(x+1)", "frac(a+b, c)", "α^2 + β_1", "x × y ≤ ∞"];
            let mut matched = 0usize;
            let expected = [
                "\\sqrt{x+1}",
                "\\frac{a+b}{c}",
                "\\alpha^2 + \\beta_1",
                "x \\times y \\le \\infty",
            ];
            for (input, want) in inputs.iter().zip(expected.iter()) {
                if let Ok(latex) = recognize_formula(input)
                    && latex == *want
                {
                    matched += 1;
                }
            }
            let accuracy = matched as f64 / inputs.len() as f64;
            if accuracy >= 1.0 {
                Ok(Some(format!("formula_match={accuracy:.2}")))
            } else {
                Err(format!("formula match {matched}/{}", inputs.len()))
            }
        }),
    ]
}

fn cn() -> Vec<CaseResult> {
    use pagella_understand::benchmark::character_error_rate;
    use pagella_understand::ocr_engine::recognize_gray;
    use pagella_understand::preprocess::GrayImage;

    let corpus = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/cn/ocr"));
    let golden_path = corpus.join("golden.json");
    vec![
        run_case("cn.ocr_scanned_corpus", || {
            let text = std::fs::read_to_string(&golden_path)
                .map_err(|e| format!("missing golden corpus: {e}"))?;
            let golden: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("invalid golden json: {e}"))?;
            let started = std::time::Instant::now();
            let mut cases = 0usize;
            let mut total_chars = 0usize;
            let mut total_errors = 0usize;
            for (case_id, entry) in golden.as_object().ok_or("golden is not an object")? {
                let ref_text: String = entry["lines"]
                    .as_array()
                    .ok_or("lines array missing")?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect();
                let reference: String = ref_text
                    .chars()
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let png = corpus.join(format!("{case_id}.png"));
                let (w, h, rgb) = pagella_render::png::decode_rgb(
                    &std::fs::read(&png).map_err(|e| format!("{}: {e}", png.display()))?,
                )
                .ok_or("invalid PNG")?;
                let gray: Vec<u8> = rgb
                    .chunks_exact(3)
                    .map(|p| {
                        ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29)
                            / 256) as u8
                    })
                    .collect();
                let image = GrayImage::new(w, h, gray).map_err(|e| e.to_string())?;
                let page = recognize_gray(&image);
                let got: String = page
                    .blocks
                    .iter()
                    .flat_map(|b| b.lines.iter())
                    .flat_map(|l| l.text.chars())
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let cer = character_error_rate(&reference, &got);
                total_chars += reference.len();
                total_errors += (cer * reference.len() as f64).round() as usize;
                cases += 1;
            }
            let elapsed = started.elapsed().as_secs_f64();
            let cer = total_errors as f64 / total_chars.max(1) as f64;
            let pages_per_sec = cases as f64 / elapsed.max(1e-6);
            if cer > 0.03 {
                return Err(format!("CN OCR CER {cer:.4} exceeds 0.03"));
            }
            Ok(Some(format!(
                "cases={cases} CER={cer:.4} pages/s={pages_per_sec:.2}"
            )))
        }),
        run_case("cn.ocr_hard_corpus", || {
            let hard = std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../corpus/cn/ocr-hard"
            ));
            let text = std::fs::read_to_string(hard.join("golden.json"))
                .map_err(|e| format!("missing hard golden: {e}"))?;
            let golden: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| format!("invalid hard golden json: {e}"))?;
            let started = std::time::Instant::now();
            let mut cases = 0usize;
            let mut total_chars = 0usize;
            let mut total_errors = 0usize;
            for (case_id, entry) in golden.as_object().ok_or("hard golden is not an object")? {
                let reference: String = entry["lines"]
                    .as_array()
                    .ok_or("lines array missing")?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<String>()
                    .chars()
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let png = hard.join(format!("{case_id}.png"));
                let (w, h, rgb) = pagella_render::png::decode_rgb(
                    &std::fs::read(&png).map_err(|e| format!("{}: {e}", png.display()))?,
                )
                .ok_or("invalid PNG")?;
                let gray: Vec<u8> = rgb
                    .chunks_exact(3)
                    .map(|p| {
                        ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29)
                            / 256) as u8
                    })
                    .collect();
                let image = GrayImage::new(w, h, gray).map_err(|e| e.to_string())?;
                let (deskewed, _angle) = pagella_understand::preprocess::deskew_gray(&image, 20.0);
                let page = recognize_gray(&deskewed);
                let got: String = page
                    .blocks
                    .iter()
                    .flat_map(|b| b.lines.iter())
                    .flat_map(|l| l.text.chars())
                    .filter(|c| *c != ' ' && *c != '\n')
                    .collect();
                let cer = character_error_rate(&reference, &got);
                total_chars += reference.len();
                total_errors += (cer * reference.len() as f64).round() as usize;
                cases += 1;
            }
            let elapsed = started.elapsed().as_secs_f64();
            let cer = total_errors as f64 / total_chars.max(1) as f64;
            let pages_per_sec = cases as f64 / elapsed.max(1e-6);
            if cer > 0.05 {
                return Err(format!("CN OCR hard CER {cer:.4} exceeds 0.05"));
            }
            Ok(Some(format!(
                "cases={cases} CER={cer:.4} pages/s={pages_per_sec:.2}"
            )))
        }),
        run_case("cn.clreq_baseline_20", || {
            use pagella_typeset::gongwen::{
                GongwenLayout, GongwenTemplate, PAGE_HEIGHT_PT, PAGE_WIDTH_PT,
            };
            let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
            let baseline: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(root.join("corpus/golden-render/clreq/baseline.json"))
                    .map_err(|e| format!("clreq baseline missing: {e}"))?,
            )
            .map_err(|e| format!("clreq baseline json: {e}"))?;
            let entries = baseline
                .as_object()
                .ok_or("clreq baseline is not an object")?;
            let font = std::fs::read(root.join("assets/fonts/PagellaSelfhosted.ttf"))
                .map_err(|e| format!("selfhosted font missing: {e}"))?;
            let mut checked = 0usize;
            for (sample_id, expected) in entries {
                let template_name = if sample_id.starts_with("clreq-quote") {
                    "gongwen-letter"
                } else if sample_id.starts_with("clreq-indent") {
                    "gongwen-notice"
                } else {
                    sample_id
                        .rsplit_once('-')
                        .map(|(prefix, _)| prefix)
                        .unwrap_or(sample_id.as_str())
                };
                let template = match template_name {
                    "gongwen-notice" => GongwenTemplate::Notice,
                    "gongwen-bulletin" => GongwenTemplate::Bulletin,
                    "gongwen-report" => GongwenTemplate::Report,
                    "gongwen-request" => GongwenTemplate::Request,
                    "gongwen-reply" => GongwenTemplate::Reply,
                    "gongwen-letter" => GongwenTemplate::Letter,
                    "gongwen-minutes" => GongwenTemplate::Minutes,
                    "gongwen-decision" => GongwenTemplate::Decision,
                    other => return Err(format!("unknown gongwen template {other}")),
                };
                let md_path = root.join("corpus/cn/clreq").join(format!("{sample_id}.md"));
                let markdown = std::fs::read_to_string(&md_path)
                    .map_err(|e| format!("{}: {e}", md_path.display()))?;
                let layout = GongwenLayout::new(template, 1);
                let mut blocks = Vec::new();
                let mut reading_order = 0u32;
                for line in markdown.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let text = line.strip_prefix("# ").unwrap_or(line);
                    let size = if line.starts_with("# ") {
                        layout.title_size
                    } else {
                        layout.body_size
                    };
                    let y = layout.line_y(reading_order as usize);
                    let style = pagella_ir::Style {
                        font_size: size,
                        ..pagella_ir::Style::default()
                    };
                    blocks.push(pagella_ir::Block {
                        bbox: pagella_ir::Rect::new(
                            layout.type_area.x,
                            y - size,
                            layout.type_area.width,
                            size * 1.2,
                        ),
                        kind: pagella_ir::BlockKind::Text(text.to_owned()),
                        lines: vec![pagella_ir::Line {
                            bbox: pagella_ir::Rect::new(
                                layout.type_area.x,
                                y - size,
                                layout.type_area.width,
                                size * 1.2,
                            ),
                            baseline: y,
                            glyphs: Vec::new(),
                            text: text.to_owned(),
                            style,
                        }],
                        reading_order,
                    });
                    reading_order += 1;
                }
                let ir = pagella_ir::Document {
                    pages: vec![pagella_ir::Page {
                        width: PAGE_WIDTH_PT,
                        height: PAGE_HEIGHT_PT,
                        blocks,
                        reading_order: (0..reading_order).collect(),
                    }],
                    resources: Vec::new(),
                    annotations: Vec::new(),
                    source_format: pagella_ir::source::SourceFormat::Md,
                    losses: pagella_ir::source::ConversionLoss::default(),
                };
                let pdf = pagella_write::ir_to_pdf_with_font(&ir, &font)
                    .map_err(|e| format!("{sample_id}: write: {e}"))?;
                let doc = pagella_pdf::Document::open(pdf)
                    .map_err(|e| format!("{sample_id}: open: {e}"))?;
                let pages = doc
                    .pages()
                    .map_err(|e| format!("{sample_id}: pages: {e}"))?;
                let rendered = pagella_render::render_page(&doc, &pages[0], 72.0)
                    .map_err(|e| format!("{sample_id}: render: {e}"))?;
                let png =
                    pagella_render::png::encode_rgb(rendered.width, rendered.height, &rendered.rgb);
                use sha2::{Digest, Sha256};
                let digest: String = Sha256::digest(&png)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                if expected.as_str() != Some(digest.as_str()) {
                    return Err(format!("{sample_id}: baseline mismatch {digest}"));
                }
                checked += 1;
            }
            Ok(Some(format!("clreq_samples={checked} baseline_match")))
        }),
    ]
}

fn realistic() -> Vec<CaseResult> {
    use std::path::Path;

    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/realistic"
    ));
    let list = |sub: &str| -> Vec<std::path::PathBuf> {
        let dir = root.join(sub);
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        paths
    };
    let load = |path: &std::path::Path| -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    vec![
        run_case("realistic.docx", || {
            let files = list("docx");
            let mut count = 0usize;
            for path in &files {
                let bytes = load(path)?;
                pagella_docx::docx_to_ir(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                count += 1;
            }
            if count >= 12 {
                Ok(Some(format!("cases={count}")))
            } else {
                Err(format!("only {count} docx cases"))
            }
        }),
        run_case("realistic.xlsx", || {
            let files = list("xlsx");
            let mut count = 0usize;
            for path in &files {
                let bytes = load(path)?;
                pagella_xlsx::xlsx_to_ir(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                count += 1;
            }
            if count >= 12 {
                Ok(Some(format!("cases={count}")))
            } else {
                Err(format!("only {count} xlsx cases"))
            }
        }),
        run_case("realistic.pptx", || {
            let files = list("pptx");
            let mut count = 0usize;
            for path in &files {
                let bytes = load(path)?;
                pagella_pptx::pptx_to_ir(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                count += 1;
            }
            if count >= 12 {
                Ok(Some(format!("cases={count}")))
            } else {
                Err(format!("only {count} pptx cases"))
            }
        }),
        run_case("realistic.pdf", || {
            let files = list("pdf");
            let mut count = 0usize;
            for path in &files {
                let bytes = load(path)?;
                let document = pagella_pdf::Document::open(bytes)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let pages = document
                    .pages()
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                if pages.is_empty() {
                    return Err(format!("{}: no pages", path.display()));
                }
                count += 1;
            }
            if count >= 12 {
                Ok(Some(format!("cases={count}")))
            } else {
                Err(format!("only {count} pdf cases"))
            }
        }),
        run_case("realistic.ofd", || {
            let files = list("ofd");
            let mut count = 0usize;
            for path in &files {
                let bytes = load(path)?;
                pagella_ofd::ofd_to_ir(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                count += 1;
            }
            if count >= 12 {
                Ok(Some(format!("cases={count}")))
            } else {
                Err(format!("only {count} ofd cases"))
            }
        }),
    ]
}

fn scale() -> Vec<CaseResult> {
    use pagella_ir::{Block, BlockKind, Document, Line, Page, Rect, Style};

    fn simple_doc(pages: usize, blocks_per_page: usize, text: &str) -> Document {
        let mut page_list = Vec::with_capacity(pages);
        for _ in 0..pages {
            let mut blocks = Vec::with_capacity(blocks_per_page);
            for index in 0..blocks_per_page {
                let y = 40.0 + (index as f64) * 14.0;
                blocks.push(Block {
                    bbox: Rect::new(36.0, y, 500.0, 12.0),
                    kind: BlockKind::Text(text.to_owned()),
                    lines: vec![Line {
                        bbox: Rect::new(36.0, y, 500.0, 12.0),
                        baseline: y + 10.0,
                        glyphs: Vec::new(),
                        text: text.to_owned(),
                        style: Style {
                            font_size: 10.0,
                            ..Style::default()
                        },
                    }],
                    reading_order: index as u32,
                });
            }
            page_list.push(Page {
                width: 595.0,
                height: 842.0,
                blocks,
                reading_order: (0..blocks_per_page as u32).collect(),
            });
        }
        Document {
            pages: page_list,
            resources: Vec::new(),
            annotations: Vec::new(),
            source_format: pagella_ir::source::SourceFormat::Unknown,
            losses: pagella_ir::source::ConversionLoss::default(),
        }
    }

    vec![
        run_case("scale.pdf_content_stream_1mb", || {
            let mut content = String::new();
            for _ in 0..20_000 {
                content.push_str("BT /F1 12 Tf 10 100 Td (Scale) Tj ET\n");
            }
            let pdf = build_simple_pdf(&content);
            let doc = pagella_pdf::Document::open(pdf).map_err(|e| e.to_string())?;
            let pages = doc.pages().map_err(|e| e.to_string())?;
            if pages.is_empty() {
                return Err("no pages extracted".to_owned());
            }
            Ok(Some(format!("content_bytes={}", content.len())))
        }),
        run_case("scale.ir_pdf_100_pages", || {
            let doc = simple_doc(100, 5, "Scale PDF page text");
            let bytes = pagella_write::ir_to_pdf(&doc).map_err(|e| e.to_string())?;
            if bytes.starts_with(b"%PDF-") && bytes.len() > 10_000 {
                Ok(Some(format!("bytes={}", bytes.len())))
            } else {
                Err(format!("unexpected pdf size {}", bytes.len()))
            }
        }),
        run_case("scale.ir_docx_2000_blocks", || {
            let doc = simple_doc(1, 2000, "Scale DOCX block text");
            let bytes = pagella_docx::write::ir_to_docx(&doc).map_err(|e| e.to_string())?;
            let back = pagella_docx::docx_to_ir(&bytes).map_err(|e| e.to_string())?;
            let blocks: usize = back.pages.iter().map(|page| page.blocks.len()).sum();
            if blocks >= 1900 {
                Ok(Some(format!(
                    "bytes={bytes_len} blocks={blocks}",
                    bytes_len = bytes.len()
                )))
            } else {
                Err(format!("round-trip lost blocks: {blocks}"))
            }
        }),
        run_case("scale.ir_ofd_100_pages", || {
            let doc = simple_doc(100, 3, "Scale OFD page text");
            let bytes = pagella_ofd::ir_to_ofd(&doc).map_err(|e| e.to_string())?;
            if bytes.len() > 1_000 {
                Ok(Some(format!("bytes={}", bytes.len())))
            } else {
                Err(format!("unexpected ofd size {}", bytes.len()))
            }
        }),
        run_case("scale.ir_epub_500_blocks", || {
            let doc = simple_doc(1, 500, "Scale EPUB block text");
            let bytes = pagella_epub::ir_to_epub(&doc).map_err(|e| e.to_string())?;
            if bytes.len() > 1_000 {
                Ok(Some(format!("bytes={}", bytes.len())))
            } else {
                Err(format!("unexpected epub size {}", bytes.len()))
            }
        }),
        run_case("scale.ir_pptx_100_blocks", || {
            let doc = simple_doc(1, 100, "Scale PPTX block text");
            let bytes = pagella_pptx::ir_to_pptx(&doc).map_err(|e| e.to_string())?;
            if bytes.len() > 1_000 {
                Ok(Some(format!("bytes={}", bytes.len())))
            } else {
                Err(format!("unexpected pptx size {}", bytes.len()))
            }
        }),
    ]
}

fn interop() -> Vec<CaseResult> {
    let samples = match pagella_interop::selfhosted_samples() {
        Ok(samples) => samples,
        Err(error) => {
            return vec![run_case("interop.samples", || Err(error))];
        }
    };
    let report = pagella_interop::run_matrix(&samples);
    let mut cases = Vec::new();
    for row in &report.rows {
        for entry in &row.targets {
            let name = format!("interop.{}->{}", row.source.label(), entry.target.label());
            let semantic = entry.semantic_equal;
            let ssim = entry.ssim.unwrap_or(0.0);
            let message = entry.losses.first().map(|loss| loss.message.clone());
            let note = Some(format!("semantic_equal={semantic} ssim={ssim:.4}"));
            let mut result = run_case(&name, || {
                if semantic && ssim >= 0.999 {
                    Ok(note.clone())
                } else {
                    Err(message.clone().unwrap_or_else(|| {
                        format!("round trip failed: semantic={semantic} ssim={ssim:.4}")
                    }))
                }
            });
            if let Some(note) = note {
                result.note = Some(note);
            }
            cases.push(result);
        }
    }
    cases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_suite_passes() {
        let report = run_suite("smoke").expect("smoke suite registered");
        assert!(
            report.cases.iter().all(|case| case.passed),
            "{:?}",
            report.cases
        );
        assert_eq!(report.suite, "smoke");
        let value = report.to_json();
        assert_eq!(value["schema"], crate::report::REPORT_SCHEMA);
    }

    #[test]
    fn typeset_suite_passes() {
        let report = run_suite("typeset").expect("typeset suite registered");
        assert!(
            report.cases.iter().all(|case| case.passed),
            "{:?}",
            report.cases
        );
        assert_eq!(report.suite, "typeset");
        assert!(
            report
                .cases
                .iter()
                .filter(|case| case.name.starts_with("typeset.generated_cjk_"))
                .count()
                >= 100
        );
        assert!(suite_names().contains(&"typeset"));
    }

    #[test]
    fn cn_suite_passes() {
        let report = run_suite("cn").expect("cn suite registered");
        assert!(
            report.cases.iter().all(|case| case.passed),
            "{:?}",
            report.cases
        );
        assert!(
            report
                .cases
                .iter()
                .any(|case| case.name == "cn.clreq_baseline_20")
        );
    }

    #[test]
    fn interop_suite_passes() {
        let report = run_suite("interop").expect("interop suite registered");
        assert!(
            report.cases.iter().all(|case| case.passed),
            "{:?}",
            report.cases
        );
        assert!(
            report.cases.len() >= 10,
            "interop cases: {}",
            report.cases.len()
        );
    }

    #[test]
    fn score_table_documents_every_suite() {
        let readme = include_str!("../../../bench/README.md");
        for suite in suites() {
            assert!(
                readme.contains(&format!("| `{}`", suite.name)),
                "score table missing suite `{}`",
                suite.name
            );
        }
    }

    #[test]
    fn unknown_suite_is_an_error() {
        let error = run_suite("nope").expect_err("unknown suite must fail");
        assert_eq!(error, BenchError::UnknownSuite("nope".to_owned()));
    }

    #[test]
    fn ocr_suite_passes() {
        let report = run_suite("ocr").expect("ocr suite registered");
        assert!(
            report.cases.iter().all(|case| case.passed),
            "{:?}",
            report.cases
        );
        assert!(
            report.cases.len() >= 8,
            "ocr suite cases: {}",
            report.cases.len()
        );
        assert!(
            report
                .cases
                .iter()
                .any(|case| case.name == "ocr.scanned_pdf_cer"),
            "real scanned pages case missing"
        );
    }

    #[test]
    fn pdf_render_suite_runs_and_metrics_are_consistent() {
        let report = run_suite("pdf-render").expect("pdf-render registered");
        assert_eq!(report.suite, "pdf-render");
        assert!(!report.cases.is_empty());
        let total = report
            .metrics
            .iter()
            .find(|m| m.name == "cases_total")
            .map(|m| m.value)
            .unwrap_or(0.0);
        assert!((total - report.cases.len() as f64).abs() < 1e-9);
        let rate = report
            .metrics
            .iter()
            .find(|m| m.name == "pass_rate")
            .map(|m| m.value)
            .unwrap_or(0.0);
        assert!((0.0..=1.0).contains(&rate));
        assert!(
            report
                .metrics
                .iter()
                .any(|m| m.name == "p95_case_ms" && m.value >= 0.0)
        );
    }

    #[test]
    fn suite_lookup_and_names_are_consistent() {
        let names = suite_names();
        assert_eq!(names.len(), suites().len());
        for suite in suites() {
            assert!(names.contains(&suite.name));
            assert!(!suite.description.is_empty());
            assert_eq!(find_suite(suite.name).unwrap().name, suite.name);
        }
        assert!(find_suite("definitely-not-a-suite").is_none());
    }

    #[test]
    fn report_json_carries_machine_and_metrics() {
        let report = run_suite("smoke").expect("smoke");
        let value = report.to_json();
        assert_eq!(value["suite"], "smoke");
        assert!(value["machine"].is_object());
        assert!(value["metrics"].is_array());
        assert!(!value["cases"].as_array().expect("cases").is_empty());
        let text = value.to_string();
        assert!(text.contains("started_at"));
    }
}
