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
pub const SUITES: &[Suite] = &[Suite {
    name: "smoke",
    description: "M0 harness self-check: JSON contract, IR skeleton, PDF lexer, machine info",
    run: smoke,
}];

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
