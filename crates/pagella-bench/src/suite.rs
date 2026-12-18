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

fn smoke() -> Vec<CaseResult> {
    vec![
        run_case("ir.skeleton_roundtrip", || {
            use pagella_ir::{Document, Page, decode_skeleton, encode_skeleton};

            let doc = Document {
                pages: vec![Page {
                    width: 595.0,
                    height: 842.0,
                    blocks: Vec::new(),
                }],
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
    fn unknown_suite_is_an_error() {
        let error = run_suite("nope").expect_err("unknown suite must fail");
        assert_eq!(error, BenchError::UnknownSuite("nope".to_owned()));
    }
}
