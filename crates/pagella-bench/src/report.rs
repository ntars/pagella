//! Report types and JSON serialization for benchmark runs.

use crate::machine::MachineInfo;
use serde_json::{Value, json};

/// Schema identifier for every emitted benchmark report.
pub const REPORT_SCHEMA: &str = "pagella.bench/v1";

/// Tool name recorded in reports.
pub const TOOL_NAME: &str = "pagella";

/// A single numeric metric.
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    /// Metric name, e.g. `pass_rate`.
    pub name: String,
    /// Metric value.
    pub value: f64,
    /// Unit, e.g. `ratio`, `ms`, `cases`.
    pub unit: String,
    /// Whether larger values are better; `None` when not applicable.
    pub higher_is_better: Option<bool>,
}

impl Metric {
    /// Serializes the metric as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "value": self.value,
            "unit": self.unit,
            "higher_is_better": self.higher_is_better,
        })
    }
}

/// Result of a single benchmark case.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseResult {
    /// Case name.
    pub name: String,
    /// Whether the case passed.
    pub passed: bool,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: f64,
    /// Optional human-readable note.
    pub note: Option<String>,
}

impl CaseResult {
    /// Serializes the case as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "passed": self.passed,
            "duration_ms": self.duration_ms,
            "note": self.note,
        })
    }
}

/// A complete benchmark report.
#[derive(Debug, Clone)]
pub struct BenchReport {
    /// Suite name.
    pub suite: String,
    /// Version of the tool that produced the report.
    pub tool_version: String,
    /// Machine that produced the report.
    pub machine: MachineInfo,
    /// UTC start time, RFC 3339.
    pub started_at: String,
    /// Total wall-clock duration in milliseconds.
    pub duration_ms: f64,
    /// Aggregate metrics.
    pub metrics: Vec<Metric>,
    /// Individual case results.
    pub cases: Vec<CaseResult>,
}

impl BenchReport {
    /// Builds the JSON value for the report.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": REPORT_SCHEMA,
            "tool": {
                "name": TOOL_NAME,
                "version": self.tool_version,
            },
            "suite": self.suite,
            "machine": self.machine.to_json(),
            "started_at": self.started_at,
            "duration_ms": self.duration_ms,
            "metrics": self.metrics.iter().map(Metric::to_json).collect::<Vec<_>>(),
            "cases": self.cases.iter().map(CaseResult::to_json).collect::<Vec<_>>(),
        })
    }

    /// Serializes the report as compact single-line JSON.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(&self.to_json()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Serializes the report as pretty JSON.
    #[must_use]
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Renders a compact human-readable summary.
    #[must_use]
    pub fn to_human(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::new();
        let _ = writeln!(out, "pagella bench — suite {}", self.suite);
        let _ = writeln!(
            out,
            "machine: {} {} ({} cpus, cpu: {})",
            self.machine.os, self.machine.arch, self.machine.logical_cpus, self.machine.cpu_model
        );
        let _ = writeln!(out, "started: {}", self.started_at);
        let _ = writeln!(out, "cases:");
        for case in &self.cases {
            let status = if case.passed { "ok" } else { "FAIL" };
            let _ = writeln!(
                out,
                "  [{status}] {} ({:.3} ms)",
                case.name, case.duration_ms
            );
            if let Some(note) = &case.note {
                let _ = writeln!(out, "         {note}");
            }
        }
        let _ = writeln!(out, "metrics:");
        for metric in &self.metrics {
            let _ = writeln!(out, "  {} = {} {}", metric.name, metric.value, metric.unit);
        }
        out
    }
}
