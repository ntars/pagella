//! Generic adapters driven by measured JSON artifacts.
//!
//! Adapters never read the format under test. They consume a JSON artifact
//! produced by an external oracle and compare it with a stored golden artifact.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::Digest;

use crate::{Artifact, Metrics, OracleAdapter, OracleError, OracleInfo, REPORT_SCHEMA, Report};

/// Adapter that compares structural, geometric, and pixel metrics from JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonArtifactAdapter {
    id: &'static str,
    case_id: &'static str,
}

impl JsonArtifactAdapter {
    /// Creates an adapter for one suite case.
    #[must_use]
    pub const fn new(id: &'static str, case_id: &'static str) -> Self {
        Self { id, case_id }
    }

    /// Case identifier handled by this adapter.
    #[must_use]
    pub const fn case_id(&self) -> &'static str {
        self.case_id
    }
}

fn read_artifact(path: &Path) -> Result<Artifact, OracleError> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| OracleError::MissingField(path.display().to_string()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| OracleError::InvalidArtifact(error.to_string()))?;
    let metrics = value
        .get("metrics")
        .and_then(Value::as_object)
        .ok_or_else(|| OracleError::InvalidArtifact("metrics object".to_owned()))?;
    let mut values = BTreeMap::new();
    for (name, value) in metrics {
        let number = value
            .as_f64()
            .ok_or_else(|| OracleError::InvalidArtifact(format!("metric {name}")))?;
        values.insert(name.clone(), number);
    }
    Ok(Artifact {
        metrics: Metrics { values },
    })
}

impl OracleAdapter for JsonArtifactAdapter {
    fn id(&self) -> &str {
        self.id
    }

    fn prepare(&self, case: &Path) -> Result<(), OracleError> {
        if case.is_dir() {
            Ok(())
        } else {
            Err(OracleError::MissingField(format!(
                "case directory {}",
                case.display()
            )))
        }
    }

    fn run(&self, case: &Path) -> Result<Artifact, OracleError> {
        read_artifact(&case.join("actual.json"))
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

/// Adapter that runs an external oracle script and parses JSON metrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptAdapter {
    id: &'static str,
    program: PathBuf,
}

impl ScriptAdapter {
    /// Creates a script-backed adapter.
    #[must_use]
    pub fn new(id: &'static str, program: &Path) -> Self {
        Self {
            id,
            program: program.to_path_buf(),
        }
    }
}

impl OracleAdapter for ScriptAdapter {
    fn id(&self) -> &str {
        self.id
    }
    fn prepare(&self, case: &Path) -> Result<(), OracleError> {
        if !self.program.exists() {
            return Err(OracleError::MissingField(format!(
                "oracle script {}",
                self.program.display()
            )));
        }
        if case.exists() {
            Ok(())
        } else {
            Err(OracleError::MissingField(format!(
                "case path {}",
                case.display()
            )))
        }
    }
    fn run(&self, case: &Path) -> Result<Artifact, OracleError> {
        run_script(&self.program, case)
    }
    fn diff(&self, golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
        JsonArtifactAdapter::new(self.id, "").diff(golden, actual)
    }
}

/// Parses a metrics artifact JSON object `{"metrics": {name: number, ...}}`.
fn parse_metrics_artifact(value: &Value) -> Result<Artifact, OracleError> {
    let metrics = value
        .get("metrics")
        .and_then(Value::as_object)
        .ok_or_else(|| OracleError::InvalidArtifact("missing `metrics` object".to_owned()))?;
    if metrics.is_empty() {
        return Err(OracleError::InvalidArtifact(
            "`metrics` object is empty".to_owned(),
        ));
    }
    let mut values = BTreeMap::new();
    for (name, value) in metrics {
        let number = value.as_f64().ok_or_else(|| {
            OracleError::InvalidArtifact(format!("metric `{name}` is not a number"))
        })?;
        if !number.is_finite() {
            return Err(OracleError::InvalidArtifact(format!(
                "metric `{name}` is not finite"
            )));
        }
        values.insert(name.clone(), number);
    }
    Ok(Artifact {
        metrics: Metrics { values },
    })
}

/// Runs an external adapter script with one case path and parses its JSON
/// metrics from stdout.
fn run_script(program: &Path, case: &Path) -> Result<Artifact, OracleError> {
    let output = Command::new(program)
        .arg(case)
        .output()
        .map_err(|error| OracleError::InvalidArtifact(error.to_string()))?;
    if !output.status.success() {
        return Err(OracleError::InvalidArtifact(format!(
            "oracle script exited with {:?}",
            output.status.code()
        )));
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|error| OracleError::InvalidArtifact(error.to_string()))?;
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|error| OracleError::InvalidArtifact(error.to_string()))?;
    parse_metrics_artifact(&value)
}

/// Hashes one case file or directory tree deterministically for report@1.
fn case_sha256(path: &Path) -> Result<String, OracleError> {
    let mut hasher = sha2::Sha256::new();
    hash_case_path(&mut hasher, path, path)?;
    use sha2::Digest;
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn hash_case_path(hasher: &mut sha2::Sha256, root: &Path, path: &Path) -> Result<(), OracleError> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| OracleError::MissingField(format!("case {}: {error}", path.display())))?;
    if metadata.is_dir() {
        let mut children: Vec<PathBuf> = std::fs::read_dir(path)
            .map_err(|error| {
                OracleError::InvalidArtifact(format!("case directory {}: {error}", path.display()))
            })?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        children.sort();
        for child in children {
            let relative = child.strip_prefix(root).unwrap_or(&child);
            hasher.update(relative.to_string_lossy().as_bytes());
            hasher.update([0u8]);
            hash_case_path(hasher, root, &child)?;
        }
    } else {
        let bytes = std::fs::read(path).map_err(|error| {
            OracleError::MissingField(format!("case {}: {error}", path.display()))
        })?;
        hasher.update(&bytes);
    }
    Ok(())
}

/// Runs an external script adapter over every case in `cases_dir` and compares
/// the produced metrics against `<golden_dir>/<case_id>.json`.
pub fn run_external_suite(
    suite: &str,
    cases_dir: &Path,
    adapter_script: &Path,
    golden_dir: &Path,
) -> Result<Vec<Report>, OracleError> {
    if !cases_dir.is_dir() {
        return Err(OracleError::MissingField(format!(
            "cases directory {}",
            cases_dir.display()
        )));
    }
    if !golden_dir.is_dir() {
        return Err(OracleError::MissingField(format!(
            "golden directory {}",
            golden_dir.display()
        )));
    }
    if !adapter_script.is_file() {
        return Err(OracleError::MissingField(format!(
            "adapter script {}",
            adapter_script.display()
        )));
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(cases_dir)
        .map_err(|error| {
            OracleError::MissingField(format!("cases directory {}: {error}", cases_dir.display()))
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| !name.starts_with('.'))
        })
        .collect();
    entries.sort();
    if entries.is_empty() {
        return Err(OracleError::InvalidArtifact(format!(
            "no cases found in {}",
            cases_dir.display()
        )));
    }
    let oracle = OracleInfo {
        app: "pagella-oracle".to_owned(),
        version: "1".to_owned(),
        build: format!("script:{}", adapter_script.display()),
    };
    let differ = JsonArtifactAdapter::new("external", "");
    let mut reports = Vec::with_capacity(entries.len());
    for case in entries {
        let case_id = if case.is_dir() {
            case.file_name()
        } else {
            case.file_stem()
        }
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            OracleError::InvalidArtifact(format!("non-UTF-8 case path {}", case.display()))
        })?;
        let actual = run_script(adapter_script, &case)?;
        let golden = read_artifact(&golden_dir.join(format!("{case_id}.json")))?;
        let metrics = differ.diff(&golden, &actual)?;
        let sha256 = case_sha256(&case)?;
        let passed = metrics
            .values
            .values()
            .all(|value| value.is_finite() && *value <= 1e-6);
        reports.push(Report {
            schema: REPORT_SCHEMA,
            suite: suite.to_owned(),
            case_id,
            sha256,
            oracle: oracle.clone(),
            metrics,
            verdict: if passed {
                "pass".to_owned()
            } else {
                "fail".to_owned()
            },
            tolerance: 1e-6,
        });
    }
    Ok(reports)
}

/// Office adapters migrated into the oracle layer.
#[must_use]
pub fn office_adapters() -> Vec<JsonArtifactAdapter> {
    vec![
        JsonArtifactAdapter::new("docx", "docx-smoke"),
        JsonArtifactAdapter::new("xlsx", "xlsx-smoke"),
        JsonArtifactAdapter::new("pptx", "pptx-smoke"),
    ]
}

/// Runs the generic office suite from a corpus root.
pub fn run_office_suite(root: &Path) -> Result<Vec<Report>, OracleError> {
    let oracle = OracleInfo {
        app: "pagella-oracle".to_owned(),
        version: "1".to_owned(),
        build: "json-artifacts".to_owned(),
    };
    let mut reports = Vec::new();
    for adapter in office_adapters() {
        let case = root.join("office").join(adapter.case_id());
        adapter.prepare(&case)?;
        let golden = read_artifact(
            &root
                .join("oracle")
                .join(format!("{}.json", adapter.case_id())),
        )?;
        let actual = adapter.run(&case)?;
        let metrics = adapter.diff(&golden, &actual)?;
        let actual_bytes = std::fs::read(case.join("actual.json"))
            .map_err(|_| OracleError::MissingField("actual.json".to_owned()))?;
        let sha256 = sha2::Sha256::digest(&actual_bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let passed = metrics
            .values
            .values()
            .all(|value| value.is_finite() && *value <= 1e-6);
        reports.push(Report {
            schema: REPORT_SCHEMA,
            suite: "office".to_owned(),
            case_id: adapter.case_id().to_owned(),
            sha256,
            oracle: oracle.clone(),
            metrics,
            verdict: if passed {
                "pass".to_owned()
            } else {
                "fail".to_owned()
            },
            tolerance: 1e-6,
        });
    }
    Ok(reports)
}

/// Resolves a corpus path relative to a root.
#[must_use]
pub fn corpus_path(root: &Path, relative: &str) -> PathBuf {
    root.join(relative)
}

/// Runs the office suite using an external oracle script.
pub fn run_office_suite_with_script(
    root: &Path,
    script: &Path,
) -> Result<Vec<Report>, OracleError> {
    let oracle = OracleInfo {
        app: "pagella-oracle".to_owned(),
        version: "1".to_owned(),
        build: format!("script:{}", script.display()),
    };
    let mut reports = Vec::new();
    for id in ["docx", "xlsx", "pptx"] {
        let case_id = format!("{id}-smoke");
        let adapter = ScriptAdapter::new(id, script);
        let case = root.join("office").join(&case_id);
        adapter.prepare(&case)?;
        let golden = read_artifact(&root.join("oracle").join(format!("{case_id}.json")))?;
        let actual = adapter.run(&case)?;
        let metrics = adapter.diff(&golden, &actual)?;
        let passed = metrics
            .values
            .values()
            .all(|value| value.is_finite() && *value <= 1e-6);
        reports.push(Report {
            schema: REPORT_SCHEMA,
            suite: "office".to_owned(),
            case_id,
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
        });
    }
    Ok(reports)
}

/// Chinese-customisation suite adapters (U3): corpus counts per cn domain.
#[must_use]
pub fn cn_adapters() -> Vec<JsonArtifactAdapter> {
    vec![
        JsonArtifactAdapter::new("caj", "cn-caj"),
        JsonArtifactAdapter::new("invoice", "cn-invoice"),
        JsonArtifactAdapter::new("license", "cn-license"),
        JsonArtifactAdapter::new("ocr", "cn-ocr"),
        JsonArtifactAdapter::new("x06", "cn-x06"),
        JsonArtifactAdapter::new("encoding", "cn-encoding"),
        JsonArtifactAdapter::new("clreq", "cn-clreq"),
    ]
}

/// Reverse-engineering suite adapters (U4): self-authored reverse corpora.
#[must_use]
pub fn reverse_adapters() -> Vec<JsonArtifactAdapter> {
    vec![
        JsonArtifactAdapter::new("caj", "reverse-caj"),
        JsonArtifactAdapter::new("x06", "reverse-x06"),
        JsonArtifactAdapter::new("encoding", "reverse-encoding"),
        JsonArtifactAdapter::new("ofd-roundtrip", "reverse-ofd-roundtrip"),
        JsonArtifactAdapter::new("office", "reverse-office"),
        JsonArtifactAdapter::new("pdf-crypto", "reverse-pdf-crypto"),
        JsonArtifactAdapter::new("cn-proprietary", "reverse-cn-proprietary"),
    ]
}

fn run_artifact_suite(
    root: &Path,
    suite: &str,
    adapters: Vec<JsonArtifactAdapter>,
) -> Result<Vec<Report>, OracleError> {
    let oracle = OracleInfo {
        app: "pagella-oracle".to_owned(),
        version: "1".to_owned(),
        build: format!("{suite}-artifacts"),
    };
    let mut reports = Vec::new();
    for adapter in adapters {
        let case = root.join(suite).join("suite").join(adapter.case_id());
        let case = if case.is_dir() {
            case
        } else {
            root.join("cn").join("suite").join(adapter.case_id())
        };
        adapter.prepare(&case)?;
        let golden = read_artifact(
            &root
                .join("oracle")
                .join(format!("{}.json", adapter.case_id())),
        )?;
        let actual = adapter.run(&case)?;
        let metrics = adapter.diff(&golden, &actual)?;
        let actual_bytes = std::fs::read(case.join("actual.json"))
            .map_err(|_| OracleError::MissingField("actual.json".to_owned()))?;
        let sha256 = sha2::Sha256::digest(&actual_bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let passed = metrics
            .values
            .values()
            .all(|value| value.is_finite() && *value <= 1e-6);
        reports.push(Report {
            schema: REPORT_SCHEMA,
            suite: suite.to_owned(),
            case_id: adapter.case_id().to_owned(),
            sha256,
            oracle: oracle.clone(),
            metrics,
            verdict: if passed {
                "pass".to_owned()
            } else {
                "fail".to_owned()
            },
            tolerance: 1e-6,
        });
    }
    Ok(reports)
}

/// Runs the cn customisation suite over a corpus root.
pub fn run_cn_suite(root: &Path) -> Result<Vec<Report>, OracleError> {
    run_artifact_suite(root, "cn", cn_adapters())
}

/// Runs the reverse-engineering suite over a corpus root.
pub fn run_reverse_suite(root: &Path) -> Result<Vec<Report>, OracleError> {
    run_artifact_suite(root, "reverse", reverse_adapters())
}

/// Realistic-corpus suite adapters (MB-01): 60 per-file cases
/// (`<fmt>-real-NN`, 12 per format: docx/xlsx/pptx/pdf/ofd).
#[must_use]
pub fn realistic_adapters() -> Vec<JsonArtifactAdapter> {
    let mut adapters = Vec::with_capacity(60);
    for format in ["docx", "xlsx", "pptx", "pdf", "ofd"] {
        for index in 1..=12u32 {
            let id: &'static str = Box::leak(format!("{format}-real-{index:02}").into_boxed_str());
            adapters.push(JsonArtifactAdapter::new(id, id));
        }
    }
    adapters
}

/// Runs the realistic-corpus suite over a corpus root.
pub fn run_realistic_suite(root: &Path) -> Result<Vec<Report>, OracleError> {
    run_artifact_suite(root, "realistic", realistic_adapters())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn write_script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, body).expect("write script");
        let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).expect("chmod");
    }

    #[cfg(unix)]
    #[test]
    fn external_script_suite_compares_golden_artifacts() {
        let dir =
            std::env::temp_dir().join(format!("pagella-external-suite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cases = dir.join("cases");
        let golden = dir.join("golden");
        std::fs::create_dir_all(&cases).expect("cases");
        std::fs::create_dir_all(&golden).expect("golden");
        std::fs::write(cases.join("case01.toykv"), "a=1\n").expect("case");
        std::fs::write(
            golden.join("case01.json"),
            r#"{"metrics":{"rows":2.0,"checksum":1.0}}"#,
        )
        .expect("golden");
        let script = dir.join("adapter.sh");
        write_script(
            &script,
            "#!/bin/sh\nprintf '%s\\n' '{\"metrics\":{\"rows\":2,\"checksum\":1.0}}'\n",
        );
        let reports = run_external_suite("toy", &cases, &script, &golden).expect("reports");
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].suite, "toy");
        assert_eq!(reports[0].case_id, "case01");
        assert_eq!(reports[0].verdict, "pass");
        assert_eq!(reports[0].tolerance, 1e-6);
        let expected_sha: String = sha2::Sha256::digest(b"a=1\n")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(reports[0].sha256, expected_sha);
        assert_eq!(
            reports[0].oracle.build,
            format!("script:{}", script.display())
        );
        assert_eq!(reports[0].metrics.values["rows"], 0.0);

        std::fs::write(
            golden.join("case01.json"),
            r#"{"metrics":{"rows":3.0,"checksum":1.0}}"#,
        )
        .expect("golden");
        let reports = run_external_suite("toy", &cases, &script, &golden).expect("reports");
        assert_eq!(reports[0].verdict, "fail");
        assert_eq!(reports[0].metrics.values["rows"], 1.0);

        write_script(
            &script,
            "#!/bin/sh\nprintf '%s\\n' '{\"case_id\":\"case01\"}'\n",
        );
        assert!(matches!(
            run_external_suite("toy", &cases, &script, &golden),
            Err(OracleError::InvalidArtifact(_))
        ));
        write_script(
            &script,
            "#!/bin/sh\nprintf '%s\\n' '{\"metrics\":{\"rows\":\"many\"}}'\n",
        );
        assert!(matches!(
            run_external_suite("toy", &cases, &script, &golden),
            Err(OracleError::InvalidArtifact(_))
        ));
        write_script(
            &script,
            "#!/bin/sh\nprintf '%s\\n' '{\"metrics\":{\"rows\":2,\"checksum\":1.0}}'\n",
        );
        std::fs::remove_file(golden.join("case01.json")).expect("remove golden");
        assert!(matches!(
            run_external_suite("toy", &cases, &script, &golden),
            Err(OracleError::MissingField(_))
        ));
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).expect("empty");
        assert!(matches!(
            run_external_suite("toy", &empty, &script, &golden),
            Err(OracleError::InvalidArtifact(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
