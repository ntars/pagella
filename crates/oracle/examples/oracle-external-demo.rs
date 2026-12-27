//! U7 external integration demo: a non-document kernel (toy) plugged into the
//! generic oracle kit, producing a `pagella-oracle/report@1` report.

use pagella_oracle::{
    Artifact, Metrics, OracleAdapter, OracleError, OracleInfo, REPORT_SCHEMA, Report,
};
use std::path::Path;

struct ToyKernelAdapter;

impl OracleAdapter for ToyKernelAdapter {
    fn id(&self) -> &str {
        "toy-kernel"
    }

    fn prepare(&self, _case: &Path) -> Result<(), OracleError> {
        Ok(())
    }

    fn run(&self, _case: &Path) -> Result<Artifact, OracleError> {
        Ok(Artifact {
            metrics: Metrics::from_pairs(&[("size_delta", 0.0), ("roundtrip_ssim", 1.0)]),
        })
    }

    fn diff(&self, golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
        let mut values = std::collections::BTreeMap::new();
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

fn main() {
    let adapter = ToyKernelAdapter;
    let case = Path::new("examples/toy-kernel/cases/case01.toykv");
    adapter.prepare(case).expect("prepare");
    let golden = adapter.run(case).expect("golden");
    let actual = adapter.run(case).expect("actual");
    let metrics = adapter.diff(&golden, &actual).expect("diff");
    let passed = metrics
        .values
        .values()
        .all(|value| value.is_finite() && *value <= 1e-6);
    let report = Report {
        schema: REPORT_SCHEMA,
        suite: "external-demo".to_owned(),
        case_id: "toy-case01".to_owned(),
        sha256: "0".repeat(64),
        oracle: OracleInfo {
            app: "pagella-oracle".to_owned(),
            version: "1".to_owned(),
            build: "oracle-external-demo".to_owned(),
        },
        metrics,
        verdict: if passed {
            "pass".to_owned()
        } else {
            "fail".to_owned()
        },
        tolerance: 1e-6,
    };
    println!("{}", report.to_json());
}
