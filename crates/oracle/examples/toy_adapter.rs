//! Minimal non-document external adapter example for the oracle kit.

use pagella_oracle::{Artifact, Metrics, OracleAdapter, OracleError};
use std::path::Path;

struct ToyAdapter;

impl OracleAdapter for ToyAdapter {
    fn id(&self) -> &str {
        "toy"
    }

    fn prepare(&self, _case: &Path) -> Result<(), OracleError> {
        Ok(())
    }

    fn run(&self, _case: &Path) -> Result<Artifact, OracleError> {
        Ok(Artifact {
            metrics: Metrics::from_pairs(&[("size_delta", 0.0)]),
        })
    }

    fn diff(&self, _golden: &Artifact, actual: &Artifact) -> Result<Metrics, OracleError> {
        Ok(actual.metrics.clone())
    }
}

fn main() {
    let adapter = ToyAdapter;
    let artifact = adapter.run(Path::new(".")).expect("run toy adapter");
    assert_eq!(adapter.id(), "toy");
    assert_eq!(artifact.metrics.values.get("size_delta"), Some(&0.0));
    println!("toy adapter report: {}", adapter.id());
}
