//! Structured comparators for the Office truth-machine experiment (E0-9).
//!
//! Each comparator consumes two JSON artifacts with the same shape and emits
//! ordered metrics. [`diff_report`] wraps those metrics in a unified JSON
//! object, and [`score_row`] renders one Markdown score-table row.

use serde_json::Value;

use crate::{Metrics, OracleError};

fn object<'a>(value: &'a Value, field: &str) -> Result<&'a Value, OracleError> {
    value
        .get(field)
        .ok_or_else(|| OracleError::MissingField(field.to_owned()))
}

fn array<'a>(value: &'a Value, field: &str) -> Result<&'a Vec<Value>, OracleError> {
    object(value, field)?
        .as_array()
        .ok_or_else(|| OracleError::InvalidArtifact(format!("`{field}` must be an array")))
}

fn number(value: &Value, field: &str) -> Result<f64, OracleError> {
    value
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| OracleError::MissingField(format!("{field} must be a number")))
}

fn ratio(mismatches: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        mismatches as f64 / total as f64
    }
}

fn max_delta<I>(pairs: I) -> f64
where
    I: IntoIterator<Item = (f64, f64)>,
{
    pairs
        .into_iter()
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

fn lines(page: &Value) -> Result<&Vec<Value>, OracleError> {
    array(page, "lines")
}

/// Compares Word page boundaries and line geometry.
pub fn diff_docx(golden: &Value, actual: &Value) -> Result<Metrics, OracleError> {
    let golden_pages = array(golden, "pages")?;
    let actual_pages = array(actual, "pages")?;
    let mut golden_lines = Vec::new();
    let mut actual_lines = Vec::new();
    let mut y_deltas = Vec::new();
    for (g, a) in golden_pages.iter().zip(actual_pages) {
        let gl = lines(g)?;
        let al = lines(a)?;
        for (gline, aline) in gl.iter().zip(al) {
            y_deltas.push((number(gline, "y")?, number(aline, "y")?));
        }
        golden_lines.extend(gl.iter());
        actual_lines.extend(al.iter());
    }
    let text_mismatches = golden_lines
        .iter()
        .zip(&actual_lines)
        .filter(|(g, a)| g.get("text") != a.get("text"))
        .count();
    Ok(Metrics::from_pairs(&[
        (
            "page_count_delta",
            (golden_pages.len() as f64 - actual_pages.len() as f64).abs(),
        ),
        (
            "line_count_delta",
            (golden_lines.len() as f64 - actual_lines.len() as f64).abs(),
        ),
        ("line_y_max_delta", max_delta(y_deltas)),
        (
            "line_text_mismatch_ratio",
            ratio(text_mismatches, golden_lines.len().max(actual_lines.len())),
        ),
    ]))
}

fn cell_key(cell: &Value) -> Result<String, OracleError> {
    Ok(format!(
        "{}:{}",
        object(cell, "sheet")?.as_str().unwrap_or(""),
        object(cell, "ref")?.as_str().unwrap_or("")
    ))
}

fn numeric_array(value: &Value, field: &str) -> Result<Vec<f64>, OracleError> {
    array(value, field)?
        .iter()
        .map(|item| {
            item.as_f64().ok_or_else(|| {
                OracleError::InvalidArtifact(format!("`{field}` entries must be numbers"))
            })
        })
        .collect()
}

/// Compares Excel cell values, formulas, page breaks and column widths.
pub fn diff_xlsx(golden: &Value, actual: &Value) -> Result<Metrics, OracleError> {
    let golden_cells = array(golden, "cells")?;
    let actual_cells = array(actual, "cells")?;
    let mut golden_by_key = std::collections::BTreeMap::new();
    let mut actual_by_key = std::collections::BTreeMap::new();
    for cell in golden_cells {
        golden_by_key.insert(cell_key(cell)?, cell);
    }
    for cell in actual_cells {
        actual_by_key.insert(cell_key(cell)?, cell);
    }
    let mut value_mismatches = 0usize;
    let mut formula_mismatches = 0usize;
    let mut format_mismatches = 0usize;
    for (key, g) in &golden_by_key {
        let Some(a) = actual_by_key.get(key) else {
            value_mismatches += 1;
            formula_mismatches += 1;
            format_mismatches += 1;
            continue;
        };
        if g.get("value") != a.get("value") {
            value_mismatches += 1;
        }
        if g.get("formula") != a.get("formula") {
            formula_mismatches += 1;
        }
        if g.get("number_format") != a.get("number_format") {
            format_mismatches += 1;
        }
    }
    let total_cells = golden_by_key.len().max(actual_by_key.len());
    let golden_breaks = numeric_array(golden, "page_breaks")?;
    let actual_breaks = numeric_array(actual, "page_breaks")?;
    let golden_widths = numeric_array(golden, "column_widths")?;
    let actual_widths = numeric_array(actual, "column_widths")?;
    let break_mismatches = golden_breaks.len().max(actual_breaks.len()).saturating_sub(
        golden_breaks
            .iter()
            .zip(&actual_breaks)
            .filter(|(g, a)| (**g - **a).abs() < 1e-6)
            .count(),
    );
    Ok(Metrics::from_pairs(&[
        (
            "cell_count_delta",
            (golden_cells.len() as f64 - actual_cells.len() as f64).abs(),
        ),
        (
            "cell_value_mismatch_ratio",
            ratio(value_mismatches, total_cells),
        ),
        (
            "formula_mismatch_ratio",
            ratio(formula_mismatches, total_cells),
        ),
        (
            "number_format_mismatch_ratio",
            ratio(format_mismatches, total_cells),
        ),
        (
            "page_break_mismatch_ratio",
            ratio(
                break_mismatches,
                golden_breaks.len().max(actual_breaks.len()),
            ),
        ),
        (
            "column_width_max_delta",
            max_delta(golden_widths.into_iter().zip(actual_widths)),
        ),
    ]))
}

fn shapes(page: &Value) -> Result<&Vec<Value>, OracleError> {
    array(page, "shapes")
}

/// Compares PowerPoint page count, shape geometry and line wrapping.
pub fn diff_pptx(golden: &Value, actual: &Value) -> Result<Metrics, OracleError> {
    let golden_pages = array(golden, "pages")?;
    let actual_pages = array(actual, "pages")?;
    let mut golden_shapes = Vec::new();
    let mut actual_shapes = Vec::new();
    let mut bbox_deltas = Vec::new();
    let mut wrap_deltas = Vec::new();
    for (g, a) in golden_pages.iter().zip(actual_pages) {
        let gs = shapes(g)?;
        let as_ = shapes(a)?;
        for (gshape, ashape) in gs.iter().zip(as_) {
            for field in ["left", "top", "width", "height"] {
                bbox_deltas.push((number(gshape, field)?, number(ashape, field)?));
            }
            wrap_deltas.push((lines(gshape)?.len() as f64, lines(ashape)?.len() as f64));
        }
        golden_shapes.extend(gs.iter());
        actual_shapes.extend(as_.iter());
    }
    Ok(Metrics::from_pairs(&[
        (
            "page_count_delta",
            (golden_pages.len() as f64 - actual_pages.len() as f64).abs(),
        ),
        (
            "shape_count_delta",
            (golden_shapes.len() as f64 - actual_shapes.len() as f64).abs(),
        ),
        ("bbox_max_delta", max_delta(bbox_deltas)),
        ("wrap_line_count_delta", max_delta(wrap_deltas)),
    ]))
}

/// Runs a named comparator and returns a unified JSON object.
pub fn diff_report(kind: &str, golden: &Value, actual: &Value) -> Result<Value, OracleError> {
    let metrics = match kind {
        "docx" => diff_docx(golden, actual)?,
        "xlsx" => diff_xlsx(golden, actual)?,
        "pptx" => diff_pptx(golden, actual)?,
        other => return Err(OracleError::UnknownSuite(other.to_owned())),
    };
    Ok(serde_json::json!({
        "schema": "pagella-oracle/diff@1",
        "kind": kind,
        "metrics": metrics.values,
    }))
}

/// Renders a Markdown score-table row from a unified diff report.
pub fn score_row(report: &Value) -> Result<String, OracleError> {
    let kind = report
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| OracleError::MissingField("kind".to_owned()))?;
    let metrics = report
        .get("metrics")
        .and_then(Value::as_object)
        .ok_or_else(|| OracleError::MissingField("metrics".to_owned()))?;
    let mut pairs: Vec<String> = metrics
        .iter()
        .map(|(name, value)| format!("{name}={}", value.as_f64().unwrap_or(0.0)))
        .collect();
    pairs.sort();
    Ok(format!("| {kind} | {} |", pairs.join(" · ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_docx_pages_and_lines() {
        let golden = json!({"pages":[
            {"lines":[{"y":10.0,"text":"a"},{"y":24.0,"text":"b"}]},
            {"lines":[{"y":10.0,"text":"c"}]}
        ]});
        let actual = json!({"pages":[
            {"lines":[{"y":10.5,"text":"a"},{"y":24.0,"text":"X"}]},
            {"lines":[{"y":10.0,"text":"c"}]}
        ]});
        let metrics = diff_docx(&golden, &actual).expect("diff");
        assert_eq!(metrics.values["page_count_delta"], 0.0);
        assert!((metrics.values["line_y_max_delta"] - 0.5).abs() < 1e-9);
        assert!((metrics.values["line_text_mismatch_ratio"] - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn compares_xlsx_cells_breaks_and_widths() {
        let golden = json!({
            "cells":[
                {"sheet":"S","ref":"A1","value":1,"formula":"=1+1","number_format":"0"},
                {"sheet":"S","ref":"B1","value":2,"formula":"","number_format":"0.00"}
            ],
            "page_breaks":[20.0, 40.0],
            "column_widths":[8.0, 12.0]
        });
        let actual = json!({
            "cells":[
                {"sheet":"S","ref":"A1","value":2,"formula":"=1+1","number_format":"0"},
                {"sheet":"S","ref":"B1","value":2,"formula":"","number_format":"0"}
            ],
            "page_breaks":[20.0],
            "column_widths":[8.5, 12.0]
        });
        let metrics = diff_xlsx(&golden, &actual).expect("diff");
        assert!((metrics.values["cell_value_mismatch_ratio"] - 0.5).abs() < 1e-9);
        assert!((metrics.values["number_format_mismatch_ratio"] - 0.5).abs() < 1e-9);
        assert!((metrics.values["page_break_mismatch_ratio"] - 0.5).abs() < 1e-9);
        assert!((metrics.values["column_width_max_delta"] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn compares_pptx_bboxes_and_wrapping() {
        let golden = json!({"pages":[{"shapes":[
            {"left":10.0,"top":20.0,"width":30.0,"height":40.0,"lines":[{"text":"a"}]}
        ]}]});
        let actual = json!({"pages":[{"shapes":[
            {"left":11.0,"top":20.0,"width":30.0,"height":40.0,"lines":[{"text":"a"},{"text":"b"}]}
        ]}]});
        let metrics = diff_pptx(&golden, &actual).expect("diff");
        assert_eq!(metrics.values["page_count_delta"], 0.0);
        assert!((metrics.values["bbox_max_delta"] - 1.0).abs() < 1e-9);
        assert!((metrics.values["wrap_line_count_delta"] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn unified_report_and_score_row() {
        let golden = json!({"pages":[{"lines":[{"y":1.0,"text":"a"}]}]});
        let actual = json!({"pages":[{"lines":[{"y":2.0,"text":"a"}]}]});
        let report = diff_report("docx", &golden, &actual).expect("report");
        assert_eq!(report["schema"], "pagella-oracle/diff@1");
        let row = score_row(&report).expect("row");
        assert!(row.starts_with("| docx |"));
        assert!(row.contains("line_y_max_delta=1"));
        assert!(diff_report("unknown", &golden, &actual).is_err());
    }
}
