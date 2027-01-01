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
pub(crate) const EXTERNAL_LINKS_ALT: &str = "xlsx-external-links";

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RichRun {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) color: Option<[u8; 3]>,
    pub(crate) font_size: Option<f64>,
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) vert_align: Option<String>,
    pub(crate) font_family: Option<String>,
    pub(crate) highlight: Option<[u8; 3]>,
    pub(crate) shading: Option<[u8; 3]>,
}

impl RichRun {
    pub(crate) fn to_json(&self) -> serde_json::Value {
        let mut object = Map::new();
        object.insert("text".to_owned(), json!(self.text));
        if self.bold {
            object.insert("bold".to_owned(), json!(true));
        }
        if self.italic {
            object.insert("italic".to_owned(), json!(true));
        }
        if let Some([red, green, blue]) = self.color {
            object.insert("color".to_owned(), json!([red, green, blue]));
        }
        if let Some(size) = self.font_size {
            object.insert("font_size".to_owned(), json!(size));
        }
        if self.underline {
            object.insert("underline".to_owned(), json!(true));
        }
        if self.strike {
            object.insert("strike".to_owned(), json!(true));
        }
        if let Some(vert_align) = &self.vert_align {
            object.insert("vert_align".to_owned(), json!(vert_align));
        }
        if let Some(font_family) = &self.font_family {
            object.insert("font_family".to_owned(), json!(font_family));
        }
        if let Some([red, green, blue]) = self.highlight {
            object.insert("highlight".to_owned(), json!([red, green, blue]));
        }
        if let Some([red, green, blue]) = self.shading {
            object.insert("shading".to_owned(), json!([red, green, blue]));
        }
        Value::Object(object)
    }

    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = object.get("text")?.as_str()?.to_owned();
        let color = object.get("color").and_then(|value| {
            let array = value.as_array()?;
            Some([
                u8::try_from(array.first()?.as_u64()?).ok()?,
                u8::try_from(array.get(1)?.as_u64()?).ok()?,
                u8::try_from(array.get(2)?.as_u64()?).ok()?,
            ])
        });
        let parse_rgb = |value: &Value| -> Option<[u8; 3]> {
            let array = value.as_array()?;
            Some([
                u8::try_from(array.first()?.as_u64()?).ok()?,
                u8::try_from(array.get(1)?.as_u64()?).ok()?,
                u8::try_from(array.get(2)?.as_u64()?).ok()?,
            ])
        };
        Some(Self {
            text,
            bold: object.get("bold").and_then(Value::as_bool).unwrap_or(false),
            italic: object
                .get("italic")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            color,
            font_size: object.get("font_size").and_then(Value::as_f64),
            underline: object
                .get("underline")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            strike: object
                .get("strike")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            vert_align: object
                .get("vert_align")
                .and_then(Value::as_str)
                .map(str::to_owned),
            font_family: object
                .get("font_family")
                .and_then(Value::as_str)
                .map(str::to_owned),
            highlight: object.get("highlight").and_then(parse_rgb),
            shading: object.get("shading").and_then(parse_rgb),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ExternalLinkPart {
    pub(crate) path: String,
    pub(crate) xml: String,
    pub(crate) rels_path: Option<String>,
    pub(crate) rels_xml: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ExternalLinks {
    pub(crate) parts: Vec<ExternalLinkPart>,
}

impl ExternalLinks {
    pub(crate) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub(crate) fn to_json(&self) -> String {
        let parts: Vec<serde_json::Value> = self
            .parts
            .iter()
            .map(|part| {
                let mut object = Map::new();
                object.insert("path".to_owned(), json!(part.path));
                object.insert("xml".to_owned(), json!(part.xml));
                if let Some(rels_path) = &part.rels_path {
                    object.insert("rels_path".to_owned(), json!(rels_path));
                }
                if let Some(rels_xml) = &part.rels_xml {
                    object.insert("rels_xml".to_owned(), json!(rels_xml));
                }
                Value::Object(object)
            })
            .collect();
        json!({"parts": parts}).to_string()
    }

    pub(crate) fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let parts = value.get("parts")?.as_array()?;
        let mut out = Vec::new();
        for part in parts {
            let object = part.as_object()?;
            let path = object.get("path")?.as_str()?.to_owned();
            let xml = object.get("xml")?.as_str()?.to_owned();
            let rels_path = object
                .get("rels_path")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let rels_xml = object
                .get("rels_xml")
                .and_then(Value::as_str)
                .map(str::to_owned);
            out.push(ExternalLinkPart {
                path,
                xml,
                rels_path,
                rels_xml,
            });
        }
        Some(Self { parts: out })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CellMeta {
    pub(crate) formula: Option<String>,
    pub(crate) array: Option<String>,
    pub(crate) raw: Option<String>,
    pub(crate) format: Option<String>,
    pub(crate) style_id: Option<usize>,
    pub(crate) rich: Option<Value>,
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
                if let Some(rich) = &cell.rich {
                    object.insert("rich".to_owned(), rich.clone());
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
                if let Some(rich) = cell_object.get("rich") {
                    cell.rich = Some(rich.clone());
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
