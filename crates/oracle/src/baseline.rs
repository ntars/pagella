//! Renders oracle reports as reproducible baseline tables.

use std::fmt::Write;

use serde_json::Value;

use crate::OracleError;

/// One baseline row from an oracle report.
#[derive(Debug, Clone, PartialEq)]
pub struct BaselineRow {
    /// Reference application name.
    pub app: String,
    /// Suite name.
    pub suite: String,
    /// Case identifier.
    pub case_id: String,
    /// Metric name to value.
    pub metrics: Vec<(String, f64)>,
}

fn sorted_metrics(value: &Value) -> Result<Vec<(String, f64)>, OracleError> {
    let Some(metrics) = value.get("metrics").and_then(Value::as_object) else {
        return Err(OracleError::MissingField("metrics".to_owned()));
    };
    let mut rows: Vec<(String, f64)> = metrics
        .iter()
        .map(|(name, value)| {
            value
                .as_f64()
                .map(|number| (name.clone(), number))
                .ok_or_else(|| OracleError::InvalidArtifact(format!("metric {name}")))
        })
        .collect::<Result<_, _>>()?;
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(rows)
}

/// Reads baseline rows from a JSON array of report-like objects.
pub fn read_baseline(text: &str) -> Result<Vec<BaselineRow>, OracleError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| OracleError::InvalidArtifact(error.to_string()))?;
    let entries = value
        .as_array()
        .ok_or_else(|| OracleError::InvalidArtifact("baseline array".to_owned()))?;
    entries
        .iter()
        .map(|entry| {
            let app = entry
                .get("oracle")
                .and_then(|oracle| oracle.get("app"))
                .and_then(Value::as_str)
                .ok_or_else(|| OracleError::MissingField("oracle.app".to_owned()))?
                .to_owned();
            let suite = entry
                .get("suite")
                .and_then(Value::as_str)
                .ok_or_else(|| OracleError::MissingField("suite".to_owned()))?
                .to_owned();
            let case_id = entry
                .get("case_id")
                .and_then(Value::as_str)
                .ok_or_else(|| OracleError::MissingField("case_id".to_owned()))?
                .to_owned();
            Ok(BaselineRow {
                app,
                suite,
                case_id,
                metrics: sorted_metrics(entry)?,
            })
        })
        .collect()
}

/// Renders baseline rows as Markdown.
#[must_use]
pub fn render_baseline_markdown(rows: &[BaselineRow]) -> String {
    let mut metric_names: Vec<String> = Vec::new();
    for row in rows {
        for (name, _) in &row.metrics {
            if !metric_names.contains(name) {
                metric_names.push(name.clone());
            }
        }
    }
    metric_names.sort();
    let mut output = String::new();
    let _ = writeln!(
        output,
        "| App | Suite | Case | {} |",
        metric_names.join(" | ")
    );
    let _ = writeln!(
        output,
        "| --- | --- | --- | {} |",
        vec!["---"; metric_names.len()].join(" | ")
    );
    for row in rows {
        let values: Vec<String> = metric_names
            .iter()
            .map(|name| {
                row.metrics
                    .iter()
                    .find(|(metric, _)| metric == name)
                    .map(|(_, value)| format!("{value:.6}"))
                    .unwrap_or_else(|| "—".to_owned())
            })
            .collect();
        let _ = writeln!(
            output,
            "| {} | {} | {} | {} |",
            row.app,
            row.suite,
            row.case_id,
            values.join(" | ")
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_sorted_baseline_table() {
        let text = r#"[{"oracle":{"app":"LibreOffice"},"suite":"smoke","case_id":"docx","metrics":{"pixel_ssim":0.98,"structural_pages":2}},{"oracle":{"app":"WPS"},"suite":"smoke","case_id":"docx","metrics":{"pixel_ssim":0.97,"structural_pages":2}}]"#;
        let rows = read_baseline(text).expect("baseline");
        let markdown = render_baseline_markdown(&rows);
        assert!(markdown.starts_with("| App | Suite | Case | pixel_ssim | structural_pages |"));
        assert!(markdown.contains("| LibreOffice | smoke | docx | 0.980000 | 2.000000 |"));
        assert!(markdown.contains("| WPS | smoke | docx |"));
    }
}
