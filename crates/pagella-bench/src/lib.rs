//! Pagella benchmark harness, corpus management, and score output.
//!
//! The harness is the "asset #0" of the project: every layer ships with an
//! executable benchmark, and every score is emitted as machine-readable JSON
//! so CI can consume it.

#![forbid(unsafe_code)]

pub mod corpus;
pub mod machine;
pub mod report;
pub mod suite;
pub mod time;

pub use report::{BenchReport, CaseResult, Metric, REPORT_SCHEMA};
pub use suite::{BenchError, Suite, find_suite, run_suite, suite_names, suites};
