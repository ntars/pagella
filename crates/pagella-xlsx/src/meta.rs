//! Optional XLSX sheet metadata carried in IR annotations.
//!
//! The IR v1 `Table` block stores display values, merges and column widths.
//! Formula definitions, number formats, freeze panes, row heights and explicit
//! row breaks are preserved as an optional `Annotation` whose `alt` is
//! `xlsx-meta:<sheet name>` and whose `contents` is a small JSON object. Old IR
//! without these annotations still writes plain values.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

pub(crate) const META_PREFIX: &str = "xlsx-meta:";
pub(crate) const STYLES_ALT: &str = "xlsx-styles";

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CellMeta {
    pub(crate) formula: Option<String>,
    pub(crate) array: Option<String>,
    pub(crate) raw: Option<String>,
    pub(crate) format: Option<String>,
    pub(crate) style_id: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SheetMeta {
    /// Ordered `<pane>` attributes (for example `ySplit`, `topLeftCell`).
    pub(crate) freeze: Option<Vec<(String, String)>>,
    /// Explicit row-break ids from `<rowBreaks><brk id=...>`.
    pub(crate) row_breaks: Vec<usize>,
    /// Row heights keyed by zero-based row index.
    pub(crate) row_heights: BTreeMap<usize, String>,
    /// Per-cell formula/raw/format/style metadata keyed by zero-based `(row, column)`.
    pub(crate) cells: BTreeMap<(usize, usize), CellMeta>,
    /// Raw `<conditionalFormatting>` elements preserved from the source sheet.
    pub(crate) conditional_formats: Vec<String>,
    /// Raw `<dataValidations>` containers preserved from the source sheet.
    pub(crate) data_validations: Vec<String>,
    /// Raw `<autoFilter>` element preserved from the source sheet.
    pub(crate) auto_filter: Option<String>,
}

impl SheetMeta {
    pub(crate) fn is_empty(&self) -> bool {
        self.freeze.is_none()
            && self.row_breaks.is_empty()
            && self.row_heights.is_empty()
            && self.cells.is_empty()
            && self.conditional_formats.is_empty()
            && self.data_validations.is_empty()
            && self.auto_filter.is_none()
    }

    pub(crate) fn to_json(&self) -> String {
        let mut root = Map::new();
        if let Some(freeze) = &self.freeze {
            root.insert(
                "freeze".to_owned(),
                Value::Array(
                    freeze
                        .iter()
                        .map(|(name, value)| json!([name, value]))
                        .collect(),
                ),
            );
        }
        if !self.row_breaks.is_empty() {
            root.insert("row_breaks".to_owned(), json!(self.row_breaks));
        }
        if !self.row_heights.is_empty() {
            let mut map = Map::new();
            for (row, height) in &self.row_heights {
                map.insert(row.to_string(), json!(height));
            }
            root.insert("row_heights".to_owned(), Value::Object(map));
        }
        if !self.cells.is_empty() {
            let mut map = Map::new();
            for ((row, col), cell) in &self.cells {
                let mut object = Map::new();
                if let Some(formula) = &cell.formula {
                    object.insert("formula".to_owned(), json!(formula));
                }
                if let Some(array) = &cell.array {
                    object.insert("array".to_owned(), json!(array));
                }
                if let Some(raw) = &cell.raw {
                    object.insert("raw".to_owned(), json!(raw));
                }
                if let Some(format) = &cell.format {
                    object.insert("format".to_owned(), json!(format));
                }
                if let Some(style_id) = cell.style_id {
                    object.insert("style_id".to_owned(), json!(style_id));
                }
                if !object.is_empty() {
                    map.insert(crate::cell_reference(*row, *col), Value::Object(object));
                }
            }
            root.insert("cells".to_owned(), Value::Object(map));
        }
        if !self.conditional_formats.is_empty() {
            root.insert(
                "conditional_formats".to_owned(),
                json!(self.conditional_formats),
            );
        }
        if !self.data_validations.is_empty() {
            root.insert("data_validations".to_owned(), json!(self.data_validations));
        }
        if let Some(auto_filter) = &self.auto_filter {
            root.insert("auto_filter".to_owned(), json!(auto_filter));
        }
        Value::Object(root).to_string()
    }

    pub(crate) fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let object = value.as_object()?;
        let mut meta = Self::default();
        if let Some(freeze) = object.get("freeze").and_then(Value::as_array) {
            let mut pairs = Vec::new();
            for entry in freeze {
                let pair = entry.as_array()?;
                let name = pair.first()?.as_str()?.to_owned();
                let value = pair.get(1)?.as_str()?.to_owned();
                pairs.push((name, value));
            }
            meta.freeze = Some(pairs);
        }
        if let Some(breaks) = object.get("row_breaks").and_then(Value::as_array) {
            for entry in breaks {
                meta.row_breaks.push(entry.as_u64()? as usize);
            }
        }
        if let Some(heights) = object.get("row_heights").and_then(Value::as_object) {
            for (row, height) in heights {
                meta.row_heights
                    .insert(row.parse::<usize>().ok()?, height.as_str()?.to_owned());
            }
        }
        if let Some(cells) = object.get("cells").and_then(Value::as_object) {
            for (key, value) in cells {
                let (col, row) = crate::parse_cell_ref(key)?;
                let cell_object = value.as_object()?;
                let mut cell = CellMeta::default();
                if let Some(formula) = cell_object.get("formula").and_then(Value::as_str) {
                    cell.formula = Some(formula.to_owned());
                }
                if let Some(array) = cell_object.get("array").and_then(Value::as_str) {
                    cell.array = Some(array.to_owned());
                }
                if let Some(raw) = cell_object.get("raw").and_then(Value::as_str) {
                    cell.raw = Some(raw.to_owned());
                }
                if let Some(format) = cell_object.get("format").and_then(Value::as_str) {
                    cell.format = Some(format.to_owned());
                }
                if let Some(style_id) = cell_object.get("style_id").and_then(Value::as_u64) {
                    cell.style_id = Some(style_id as usize);
                }
                meta.cells.insert((row, col), cell);
            }
        }
        if let Some(items) = object.get("conditional_formats").and_then(Value::as_array) {
            for item in items {
                meta.conditional_formats.push(item.as_str()?.to_owned());
            }
        }
        if let Some(items) = object.get("data_validations").and_then(Value::as_array) {
            for item in items {
                meta.data_validations.push(item.as_str()?.to_owned());
            }
        }
        if let Some(filter) = object.get("auto_filter").and_then(Value::as_str) {
            meta.auto_filter = Some(filter.to_owned());
        }
        Some(meta)
    }
}
