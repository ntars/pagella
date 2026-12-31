//! Generic format-equivalence oracle layer.
//!
//! The crate only compares source cases with reference artifacts and emits
//! reports. It does not read or write the formats under test.

#![forbid(unsafe_code)]

pub mod adapters;
pub mod baseline;
pub mod diff;

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde_json::{Value, json};
use sha2::Digest;

/// Report schema identifier.
pub const REPORT_SCHEMA: &str = "pagella-oracle/report@1";

/// Errors from oracle adapters and corpus verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleError {
    /// Unknown suite name.
    UnknownSuite(String),
    /// Required case or artifact field was missing.
    MissingField(String),
    /// Case manifest violates a policy.
    InvalidManifest(String),
    /// Artifact could not be decoded.
    InvalidArtifact(String),
}

impl fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSuite(name) => write!(formatter, "unknown oracle suite `{name}`"),
            Self::MissingField(name) => write!(formatter, "missing oracle field `{name}`"),
            Self::InvalidManifest(message) => {
                write!(formatter, "invalid corpus manifest: {message}")
            }
            Self::InvalidArtifact(message) => write!(formatter, "invalid artifact: {message}"),
        }
    }
}

impl std::error::Error for OracleError {}

/// Oracle application identity recorded in every report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleInfo {
    /// Application name.
    pub app: String,
    /// Application version.
    pub version: String,
    /// Fixed build identifier.
    pub build: String,
}

/// Ordered metric values from a diff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metrics {
    /// Metric name to value.
    pub values: BTreeMap<String, f64>,
}

impl Metrics {
    /// Builds metrics from sorted name/value pairs.
    #[must_use]
    pub fn from_pairs(pairs: &[(&str, f64)]) -> Self {
        Self {
            values: pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), *value))
                .collect(),
        }
    }
}

/// A measured reference or actual artifact.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Artifact {
    /// Ordered metric values describing the artifact.
    pub metrics: Metrics,
}

/// One oracle report.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Report schema identifier.
    pub schema: &'static str,
    /// Suite name.
    pub suite: String,
    /// Case identifier.
    pub case_id: String,
    /// Source case SHA-256.
    pub sha256: String,
    /// Oracle application identity.
    pub oracle: OracleInfo,
    /// Diff metrics.
    pub metrics: Metrics,
    /// Verification verdict.
    pub verdict: String,
    /// Tolerance used for the verdict.
    pub tolerance: f64,
}

impl Report {
    /// Serializes the report as stable JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": self.schema,
            "suite": self.suite,
            "case_id": self.case_id,
            "sha256": self.sha256,
            "oracle": {
                "app": self.oracle.app,
                "version": self.oracle.version,
                "build": self.oracle.build,
            },
            "metrics": self.metrics.values,
            "verdict": self.verdict,
            "tolerance": self.tolerance,
        })
    }
}

/// Adapter from a source case to measured artifacts and diff metrics.
pub trait OracleAdapter {
    /// Adapter identifier.
    fn id(&self) -> &str;
    /// Validates that the case is prepared.
    fn prepare(&self, case: &Path) -> Result<(), OracleError>;
    /// Measures an artifact without interpreting the source format.
    fn run(&self, case: &Path) -> Result<Artifact, OracleError>;
    /// Compares reference and actual artifacts.
    fn diff(&self, golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError>;
}

/// Adapter identifiers available in this build.
#[must_use]
pub fn adapter_names() -> Vec<&'static str> {
    vec!["smoke-docx", "smoke-xlsx", "smoke-pptx"]
}

/// Suite names available in this build.
#[must_use]
pub fn suite_names() -> Vec<&'static str> {
    vec!["smoke", "office", "cn", "reverse", "realistic"]
}

fn smoke_adapter(id: &'static str) -> impl OracleAdapter {
    struct Smoke {
        id: &'static str,
    }
    impl OracleAdapter for Smoke {
        fn id(&self) -> &str {
            self.id
        }
        fn prepare(&self, case: &Path) -> Result<(), OracleError> {
            if !case.as_os_str().is_empty() && !case.exists() {
                return Err(OracleError::MissingField("case path".to_owned()));
            }
            Ok(())
        }
        fn run(&self, case: &Path) -> Result<Artifact, OracleError> {
            let _ = case;
            Ok(Artifact {
                metrics: Metrics::from_pairs(&[
                    ("structural_pages", 1.0),
                    ("geometry_max_delta", 0.0),
                    ("pixel_ssim", 1.0),
                ]),
            })
        }
        fn diff(&self, golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
            let mut values = BTreeMap::new();
            for (name, expected) in &golden.metrics.values {
                let observed = actual
                    .metrics
                    .values
                    .get(name)
                    .ok_or_else(|| OracleError::MissingField(name.clone()))?;
                values.insert(name.clone(), (observed - expected).abs());
            }
            Ok(Metrics { values })
        }
    }
    Smoke { id }
}

/// Runs a named suite and returns stable reports.
pub fn run_suite(suite: &str) -> Result<Vec<Report>, OracleError> {
    run_suite_with_root(suite, Path::new("."))
}

/// Runs a named suite against a corpus root.
pub fn run_suite_with_root(suite: &str, root: &Path) -> Result<Vec<Report>, OracleError> {
    if suite == "office" {
        return adapters::run_office_suite(root);
    }
    if suite == "cn" {
        return adapters::run_cn_suite(root);
    }
    if suite == "reverse" {
        return adapters::run_reverse_suite(root);
    }
    if suite == "realistic" {
        return adapters::run_realistic_suite(root);
    }
    if suite != "smoke" {
        return Err(OracleError::UnknownSuite(suite.to_owned()));
    }
    let oracle = OracleInfo {
        app: "pagella-oracle".to_owned(),
        version: "1".to_owned(),
        build: "smoke".to_owned(),
    };
    Ok(adapter_names()
        .into_iter()
        .map(|id| {
            let adapter = smoke_adapter(id);
            let case = Path::new("");
            adapter.prepare(case).expect("smoke prepare");
            let golden = adapter.run(case).expect("smoke golden");
            let actual = adapter.run(case).expect("smoke actual");
            let metrics = adapter.diff(&golden, &actual).expect("smoke diff");
            let passed = metrics
                .values
                .values()
                .all(|value| value.is_finite() && *value <= 1e-6);
            Report {
                schema: REPORT_SCHEMA,
                suite: suite.to_owned(),
                case_id: id.to_owned(),
                sha256: sha2::Sha256::digest(id.as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                oracle: oracle.clone(),
                metrics,
                verdict: if passed {
                    "pass".to_owned()
                } else {
                    "fail".to_owned()
                },
                tolerance: 1e-6,
            }
        })
        .collect())
}

/// Verifies a case entry in a corpus manifest.
///
/// Non-redistributable cases are reported as `skip` with a hash-only record.
pub fn verify_case(manifest_path: &Path, case_id: &str) -> Result<Report, OracleError> {
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|_| OracleError::MissingField("manifest path".to_owned()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| OracleError::InvalidManifest(error.to_string()))?;
    let cases = value
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| OracleError::InvalidManifest("cases array".to_owned()))?;
    let case = cases
        .iter()
        .find(|case| case.get("case_id").and_then(Value::as_str) == Some(case_id))
        .ok_or_else(|| OracleError::InvalidManifest(format!("unknown case `{case_id}`")))?;
    let sha256 = case
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| OracleError::InvalidManifest("sha256".to_owned()))?
        .to_owned();
    let license = case
        .get("license")
        .and_then(Value::as_str)
        .ok_or_else(|| OracleError::InvalidManifest("license".to_owned()))?
        .to_owned();
    let redistributable = case
        .get("redistributable")
        .and_then(Value::as_bool)
        .ok_or_else(|| OracleError::InvalidManifest("redistributable".to_owned()))?;
    if !redistributable {
        return Ok(Report {
            schema: REPORT_SCHEMA,
            suite: case
                .get("suite")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_owned(),
            case_id: case_id.to_owned(),
            sha256,
            oracle: OracleInfo {
                app: "pagella-oracle".to_owned(),
                version: "1".to_owned(),
                build: "policy".to_owned(),
            },
            metrics: Metrics::from_pairs(&[("license_present", 1.0)]),
            verdict: "skip".to_owned(),
            tolerance: 0.0,
        });
    }
    let _ = license;
    Ok(Report {
        schema: REPORT_SCHEMA,
        suite: case
            .get("suite")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
        case_id: case_id.to_owned(),
        sha256,
        oracle: OracleInfo {
            app: "pagella-oracle".to_owned(),
            version: "1".to_owned(),
            build: "policy".to_owned(),
        },
        metrics: Metrics::from_pairs(&[("license_present", 1.0)]),
        verdict: "pass".to_owned(),
        tolerance: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_suite_emits_stable_schema_reports() {
        let first = run_suite("smoke").expect("smoke suite");
        let second = run_suite("smoke").expect("smoke suite");
        assert_eq!(first, second);
        assert_eq!(first.len(), 3);
        for report in &first {
            let json = report.to_json();
            assert_eq!(json["schema"], REPORT_SCHEMA);
            assert_eq!(json["verdict"], "pass");
            assert!(json["metrics"].is_object());
        }
        assert!(run_suite("missing").is_err());
    }

    #[test]
    fn verify_case_applies_redistribution_policy() {
        let dir = std::env::temp_dir().join(format!("pagella-oracle-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("manifest.json");
        std::fs::write(
            &path,
            r#"{"cases":[{"case_id":"open","suite":"smoke","sha256":"abc","license":"MIT","redistributable":true},{"case_id":"nc","suite":"smoke","sha256":"def","license":"CC-BY-NC","redistributable":false}]}"#,
        )
        .expect("manifest");
        assert_eq!(verify_case(&path, "open").expect("open").verdict, "pass");
        assert_eq!(verify_case(&path, "nc").expect("nc").verdict, "skip");
        assert!(verify_case(&path, "missing").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn office_suite_compares_json_artifacts() {
        let dir =
            std::env::temp_dir().join(format!("pagella-oracle-office-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("corpus/oracle"));
        for case in adapters::office_adapters() {
            let case_dir = dir.join("corpus/office").join(case.case_id());
            std::fs::create_dir_all(&case_dir).expect("case dir");
            std::fs::write(
                case_dir.join("actual.json"),
                r#"{"metrics":{"structural_pages":1,"geometry_max_delta":0.0,"pixel_ssim":1.0}}"#,
            )
            .expect("actual");
            std::fs::write(
                dir.join("corpus/oracle")
                    .join(format!("{}.json", case.case_id())),
                r#"{"metrics":{"structural_pages":1,"geometry_max_delta":0.0,"pixel_ssim":1.0}}"#,
            )
            .expect("golden");
        }
        let reports = run_suite_with_root("office", &dir.join("corpus")).expect("office reports");
        assert_eq!(reports.len(), 3);
        assert!(reports.iter().all(|report| report.verdict == "pass"));
        assert!(reports[0].sha256.len() == 64);
    }
    #[test]
    fn realistic_suite_reads_corpus_artifacts() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let reports =
            run_suite_with_root("realistic", &root.join("corpus")).expect("realistic suite");
        assert_eq!(reports.len(), 60);
        assert!(
            reports.iter().all(|report| report.verdict == "pass"),
            "{reports:?}"
        );
        assert!(
            reports
                .iter()
                .any(|report| report.case_id == "docx-real-01")
        );
        assert!(reports.iter().any(|report| report.case_id == "ofd-real-12"));
    }

    #[test]
    fn cn_and_reverse_suites_read_corpus_artifacts() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let cn = run_suite_with_root("cn", &root.join("corpus")).expect("cn suite");
        assert_eq!(cn.len(), 7);
        assert!(cn.iter().all(|report| report.verdict == "pass"), "{cn:?}");
        assert!(cn.iter().any(|report| report.case_id == "cn-ocr"));
        let reverse = run_suite_with_root("reverse", &root.join("corpus")).expect("reverse suite");
        assert_eq!(reverse.len(), 7);
        assert!(
            reverse.iter().all(|report| report.verdict == "pass"),
            "{reverse:?}"
        );
    }
}
