//! AcroForm field reading and filling with generated appearances.

use std::collections::HashMap;

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, ObjRef, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number};

/// One terminal AcroForm field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    /// Fully qualified field name (`parent.child`).
    pub name: String,
    /// Inherited `/FT` field type (`Tx`, `Btn`, `Ch`, `Sig`, ...).
    pub field_type: String,
    /// Current `/V` value as text (`""` when absent).
    pub value: String,
}

struct FieldNode {
    reference: ObjRef,
    dict: Dict,
    name: String,
    field_type: String,
    flags: i64,
    option_object: Option<Object>,
    effective_da: Option<String>,
    quadding: i64,
    fonts: Option<Dict>,
    widgets: Vec<(ObjRef, Dict)>,
}

struct FormContext {
    fonts: Option<Dict>,
    default_da: String,
}

struct AppearanceFont {
    name: String,
    object: Object,
    size: f64,
    widths: Option<HashMap<u32, f64>>,
    default_width: f64,
}

/// Reads all terminal fields from the document `/AcroForm /Fields` tree.
pub fn read_form_fields(document: &Document) -> Result<Vec<FormField>, WriteError> {
    let nodes = collect_field_nodes(document)?;
    Ok(nodes
        .into_iter()
        .map(|node| FormField {
            name: node.name,
            field_type: node.field_type,
            value: value_text(node.dict.get("V")),
        })
        .collect())
}

/// Fills matching AcroForm fields and regenerates widget appearances.
///
/// Supported field types are text (`/Tx`), checkboxes and radio buttons
/// (`/Btn`), and choice fields (`/Ch`). Appearance resources reuse `/DR`
/// fonts when the field `/DA` names one; otherwise Helvetica 12 is created.
pub fn fill_form(
    document: &Document,
    values: &[(String, String)],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let expanded: Vec<(String, Vec<String>)> = values
        .iter()
        .map(|(name, value)| (name.clone(), vec![value.clone()]))
        .collect();
    fill_form_multi(document, &expanded)
}

/// Fills AcroForm fields, allowing multi-select choice fields to receive lists.
///
/// Text and button fields accept at most one value; multi-select choice fields
/// (`/Ff` bit 21) accept zero or more values, written as a `/V` string array
/// with matching `/I` option indices.
pub fn fill_form_multi(
    document: &Document,
    values: &[(String, Vec<String>)],
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let (nodes, context) = collect_form(document)?;
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        by_name.insert(node.name.clone(), index);
    }
    for (name, _) in values {
        if !by_name.contains_key(name) {
            return Err(WriteError::Invalid(format!(
                "form field `{name}` was not found"
            )));
        }
    }
    let mut updates = Vec::new();
    let mut next_number = next_object_number(document);
    for (name, values_for_field) in values {
        let Some(&index) = by_name.get(name) else {
            continue;
        };
        let node = &nodes[index];
        match node.field_type.as_str() {
            "Tx" => {
                if values_for_field.len() > 1 {
                    return Err(WriteError::Invalid(format!(
                        "text field `{name}` accepts one value"
                    )));
                }
                let value = values_for_field.first().map_or("", String::as_str);
                fill_text_field(
                    document,
                    node,
                    value,
                    &context,
                    &mut updates,
                    &mut next_number,
                )?;
            }
            "Btn" => {
                if values_for_field.len() > 1 {
                    return Err(WriteError::Invalid(format!(
                        "button field `{name}` accepts one value"
                    )));
                }
                let value = values_for_field.first().map_or("", String::as_str);
                fill_button_field(document, node, value, &mut updates)?;
            }
            "Ch" => fill_choice_field(
                document,
                node,
                values_for_field,
                &context,
                &mut updates,
                &mut next_number,
            )?,
            other => {
                return Err(WriteError::Unsupported(format!(
                    "filling /{other} field `{name}` is not supported yet"
                )));
            }
        }
    }
    Ok((updates, Dict::new()))
}

fn fill_text_field(
    document: &Document,
    node: &FieldNode,
    value: &str,
    context: &FormContext,
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> Result<(), WriteError> {
    let rich_text = node.flags & (1 << 25) != 0;
    let rich_value = rich_text.then(|| Object::String(pdf_text_bytes(&rich_text_xhtml(value))));
    let widgets = widget_entries(node);
    for (widget_ref, widget_dict) in &widgets {
        let (ap_ref, _) = write_text_appearance(
            document,
            node,
            widget_dict,
            value,
            context,
            updates,
            next_number,
        )?;
        let mut updated = widget_dict.clone();
        set_normal_appearance(&mut updated, ap_ref);
        if widget_ref == &node.reference {
            updated.insert("V", Object::String(pdf_text_bytes(value)));
            if let Some(rich) = &rich_value {
                updated.insert("RV", rich.clone());
            }
        }
        updates.push(ObjectUpdate {
            number: widget_ref.0,
            generation: widget_ref.1,
            object: Object::Dict(updated),
        });
    }
    if widgets
        .iter()
        .all(|(reference, _)| reference != &node.reference)
    {
        let mut field_update = node.dict.clone();
        field_update.insert("V", Object::String(pdf_text_bytes(value)));
        if let Some(rich) = rich_value {
            field_update.insert("RV", rich);
        }
        updates.push(ObjectUpdate {
            number: node.reference.0,
            generation: node.reference.1,
            object: Object::Dict(field_update),
        });
    }
    Ok(())
}

fn fill_button_field(
    document: &Document,
    node: &FieldNode,
    value: &str,
    updates: &mut Vec<ObjectUpdate>,
) -> Result<(), WriteError> {
    let flags = node.flags;
    let pushbutton = flags & (1 << 16) != 0;
    if pushbutton {
        return Err(WriteError::Unsupported(
            "pushbutton fields cannot be filled".to_owned(),
        ));
    }
    let widgets = widget_entries(node);
    let mut states = Vec::with_capacity(widgets.len());
    for (_, widget_dict) in &widgets {
        states.push(widget_states(document, widget_dict)?);
    }
    let off = matches!(
        value.to_ascii_lowercase().as_str(),
        "" | "off" | "false" | "no" | "0"
    );
    let truthy = matches!(
        value.to_ascii_lowercase().as_str(),
        "on" | "true" | "yes" | "1"
    );
    let mut selected: Vec<String> = vec!["Off".to_owned(); widgets.len()];
    let mut field_value = "Off".to_owned();
    if !off {
        let mut matches = Vec::new();
        for (index, names) in states.iter().enumerate() {
            for state in names {
                if state != "Off" && (state == value || state.eq_ignore_ascii_case(value)) {
                    matches.push((index, state.clone()));
                }
            }
        }
        if matches.len() > 1 {
            return Err(WriteError::Invalid(format!(
                "button field `{}` value `{value}` is ambiguous",
                node.name
            )));
        }
        if let Some((index, state)) = matches.pop() {
            field_value = state.clone();
            selected[index] = state;
        } else if truthy && widgets.len() == 1 {
            let state = states
                .first()
                .and_then(|names| names.iter().find(|name| name.as_str() != "Off").cloned())
                .ok_or_else(|| {
                    WriteError::Unsupported(format!(
                        "button field `{}` has no on-state appearance",
                        node.name
                    ))
                })?;
            field_value = state.clone();
            selected[0] = state;
        } else {
            return Err(WriteError::Invalid(format!(
                "button field `{}` has no state `{value}`",
                node.name
            )));
        }
    }
    for ((widget_ref, widget_dict), state) in widgets.iter().zip(selected) {
        let mut updated = widget_dict.clone();
        updated.insert("AS", Object::Name(state));
        if widget_ref == &node.reference {
            updated.insert("V", Object::Name(field_value.clone()));
        }
        updates.push(ObjectUpdate {
            number: widget_ref.0,
            generation: widget_ref.1,
            object: Object::Dict(updated),
        });
    }
    if widgets
        .iter()
        .all(|(reference, _)| reference != &node.reference)
    {
        let mut field_update = node.dict.clone();
        field_update.insert("V", Object::Name(field_value));
        updates.push(ObjectUpdate {
            number: node.reference.0,
            generation: node.reference.1,
            object: Object::Dict(field_update),
        });
    }
    Ok(())
}

fn fill_choice_field(
    document: &Document,
    node: &FieldNode,
    values: &[String],
    context: &FormContext,
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> Result<(), WriteError> {
    let options = field_options(document, node.option_object.as_ref());
    let flags = node.flags;
    let editable = flags & (1 << 18) != 0;
    let multi_select = flags & (1 << 20) != 0;
    if values.len() > 1 && !multi_select {
        return Err(WriteError::Invalid(format!(
            "choice field `{}` is not multi-select",
            node.name
        )));
    }
    let mut exports = Vec::with_capacity(values.len());
    let mut displays = Vec::with_capacity(values.len());
    let mut selected_indices = Vec::with_capacity(values.len());
    for value in values {
        if !options.is_empty() {
            if let Some((index, (export, display))) = options
                .iter()
                .enumerate()
                .find(|(_, (export, display))| export == value || display == value)
            {
                exports.push(export.clone());
                displays.push(display.clone());
                selected_indices.push(index);
            } else if editable {
                exports.push(value.clone());
                displays.push(value.clone());
            } else {
                return Err(WriteError::Invalid(format!(
                    "choice field `{}` has no option `{value}`",
                    node.name
                )));
            }
        } else {
            exports.push(value.clone());
            displays.push(value.clone());
        }
    }
    let display_value = displays.join("\n");
    let value_object = if multi_select {
        Object::Array(
            exports
                .iter()
                .map(|value| Object::String(pdf_text_bytes(value)))
                .collect(),
        )
    } else {
        Object::String(pdf_text_bytes(exports.first().map_or("", String::as_str)))
    };
    let widgets = widget_entries(node);
    for (widget_ref, widget_dict) in &widgets {
        let (ap_ref, _) = write_text_appearance(
            document,
            node,
            widget_dict,
            &display_value,
            context,
            updates,
            next_number,
        )?;
        let mut updated = widget_dict.clone();
        set_normal_appearance(&mut updated, ap_ref);
        if widget_ref == &node.reference {
            updated.insert("V", value_object.clone());
            if multi_select {
                updated.insert(
                    "I",
                    Object::Array(
                        selected_indices
                            .iter()
                            .map(|index| Object::Integer(*index as i64))
                            .collect(),
                    ),
                );
            }
        }
        updates.push(ObjectUpdate {
            number: widget_ref.0,
            generation: widget_ref.1,
            object: Object::Dict(updated),
        });
    }
    if widgets
        .iter()
        .all(|(reference, _)| reference != &node.reference)
    {
        let mut field_update = node.dict.clone();
        field_update.insert("V", value_object);
        if multi_select {
            field_update.insert(
                "I",
                Object::Array(
                    selected_indices
                        .iter()
                        .map(|index| Object::Integer(*index as i64))
                        .collect(),
                ),
            );
        }
        updates.push(ObjectUpdate {
            number: node.reference.0,
            generation: node.reference.1,
            object: Object::Dict(field_update),
        });
    }
    Ok(())
}

fn widget_entries(node: &FieldNode) -> Vec<(ObjRef, Dict)> {
    if node.widgets.is_empty() {
        vec![(node.reference, node.dict.clone())]
    } else {
        node.widgets.clone()
    }
}

fn set_normal_appearance(widget: &mut Dict, appearance: ObjRef) {
    let mut ap = widget
        .get("AP")
        .and_then(Object::as_dict)
        .cloned()
        .unwrap_or_default();
    ap.insert("N", Object::Reference(appearance));
    widget.insert("AP", Object::Dict(ap));
}

#[allow(clippy::too_many_arguments)]
fn write_text_appearance(
    document: &Document,
    node: &FieldNode,
    widget_dict: &Dict,
    value: &str,
    context: &FormContext,
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> Result<(ObjRef, usize), WriteError> {
    let rect = widget_dict
        .get("Rect")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .map(|items| {
            items
                .iter()
                .filter_map(|item| document.resolve(item).as_f64())
                .collect::<Vec<f64>>()
        })
        .filter(|values| values.len() >= 4)
        .unwrap_or_else(|| vec![0.0, 0.0, 100.0, 20.0]);
    let width = (rect[2] - rect[0]).abs().max(1.0);
    let height = (rect[3] - rect[1]).abs().max(1.0);
    let rotation = widget_rotation(document, widget_dict);
    let (bbox_width, bbox_height, matrix): (f64, f64, Option<[f64; 6]>) = match rotation {
        90 => (height, width, Some([0.0, 1.0, -1.0, 0.0, width, 0.0])),
        180 => (width, height, Some([-1.0, 0.0, 0.0, -1.0, width, height])),
        270 => (height, width, Some([0.0, -1.0, 1.0, 0.0, 0.0, height])),
        _ => (width, height, None),
    };
    let font = resolve_appearance_font(document, node, context, updates, next_number);
    let rich = node.flags & (1 << 25) != 0;
    let rich_fonts = if rich {
        let runs = parse_rich_text_runs(value);
        let needs_bold = runs.iter().any(|run| run.bold);
        let needs_italic = runs.iter().any(|run| run.italic);
        let mut names = RichFontNames {
            regular: font.name.clone(),
            bold: font.name.clone(),
            italic: font.name.clone(),
            bold_italic: font.name.clone(),
        };
        let mut extra = Vec::new();
        if needs_bold {
            let (name, variant) =
                allocate_standard_font(updates, next_number, "HB", "Helvetica-Bold", font.size);
            names.bold = name.clone();
            extra.push((name, variant));
        }
        if needs_italic {
            let (name, variant) =
                allocate_standard_font(updates, next_number, "HI", "Helvetica-Oblique", font.size);
            names.italic = name.clone();
            extra.push((name, variant));
        }
        if needs_bold && needs_italic {
            let (name, variant) = allocate_standard_font(
                updates,
                next_number,
                "HBI",
                "Helvetica-BoldOblique",
                font.size,
            );
            names.bold_italic = name.clone();
            extra.push((name, variant));
        }
        Some((names, extra))
    } else {
        None
    };
    let stream_data = if let Some((names, _)) = &rich_fonts {
        appearance_content_rich(&font, names, value, bbox_height, bbox_width, node.quadding)
    } else {
        appearance_content(&font, value, bbox_height, bbox_width, node.quadding)
    };
    let appearance_number = allocate(next_number);
    let mut resources = Dict::new();
    let mut font_resources = Dict::new();
    font_resources.insert(font.name.clone(), font.object);
    if let Some((_, extra)) = &rich_fonts {
        for (name, variant) in extra {
            font_resources.insert(name.clone(), variant.object.clone());
        }
    }
    resources.insert("Font", Object::Dict(font_resources));
    let mut stream_dict = Dict::new();
    stream_dict.insert("Type", Object::Name("XObject".to_owned()));
    stream_dict.insert("Subtype", Object::Name("Form".to_owned()));
    stream_dict.insert(
        "BBox",
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(0),
            Object::Real(bbox_width),
            Object::Real(bbox_height),
        ]),
    );
    if let Some(matrix) = matrix {
        stream_dict.insert(
            "Matrix",
            Object::Array(matrix.iter().map(|value| Object::Real(*value)).collect()),
        );
    }
    stream_dict.insert("Resources", Object::Dict(resources));
    updates.push(ObjectUpdate {
        number: appearance_number,
        generation: 0,
        object: Object::Stream(Stream {
            dict: stream_dict,
            data: stream_data,
        }),
    });
    Ok(((appearance_number, 0), 1))
}

fn resolve_appearance_font(
    document: &Document,
    node: &FieldNode,
    context: &FormContext,
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
) -> AppearanceFont {
    let da = node
        .effective_da
        .clone()
        .unwrap_or_else(|| context.default_da.clone());
    let (wanted, size) = parse_da(&da);
    let mut name = wanted.clone().unwrap_or_else(|| "Helv".to_owned());
    let size = if size > 0.0 { size } else { 12.0 };
    let fonts = node.fonts.as_ref().or(context.fonts.as_ref());
    if let Some(fonts) = fonts {
        if let Some(object) = fonts.get(&name) {
            return make_appearance_font(document, name, object.clone(), size);
        }
        if wanted.is_none() {
            for candidate in ["Helv", "F1", "Helvetica"] {
                if let Some(object) = fonts.get(candidate) {
                    name = candidate.to_owned();
                    return make_appearance_font(document, name, object.clone(), size);
                }
            }
        }
    }
    let font_number = allocate(next_number);
    let mut font_dict = Dict::new();
    font_dict.insert("Type", Object::Name("Font".to_owned()));
    font_dict.insert("Subtype", Object::Name("Type1".to_owned()));
    font_dict.insert("BaseFont", Object::Name("Helvetica".to_owned()));
    updates.push(ObjectUpdate {
        number: font_number,
        generation: 0,
        object: Object::Dict(font_dict),
    });
    make_appearance_font(document, name, Object::Reference((font_number, 0)), size)
}

fn make_appearance_font(
    document: &Document,
    name: String,
    object: Object,
    size: f64,
) -> AppearanceFont {
    let resolved = document.resolve(&object);
    let Some(dict) = resolved.as_dict_like() else {
        return AppearanceFont {
            name,
            object,
            size,
            widths: None,
            default_width: 556.0,
        };
    };
    let mut default_width = dict
        .get("FontDescriptor")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
        .and_then(|descriptor| descriptor.get_int("MissingWidth"))
        .map_or(556.0, |value| value as f64);
    let widths = dict
        .get("Widths")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        .map(|items| {
            let first = dict
                .get("FirstChar")
                .map(|value| document.resolve(value))
                .and_then(|value| value.as_int())
                .unwrap_or(0);
            let mut widths = HashMap::new();
            for (index, item) in items.iter().enumerate() {
                if let Some(width) = document.resolve(item).as_f64() {
                    widths.insert(first as u32 + index as u32, width);
                }
            }
            widths
        })
        .filter(|widths| !widths.is_empty());
    if widths.is_some() && default_width == 556.0 {
        default_width = 500.0;
    }
    AppearanceFont {
        name,
        object,
        size,
        widths,
        default_width,
    }
}

impl AppearanceFont {
    fn text_width(&self, line: &str) -> f64 {
        let units = line
            .chars()
            .map(|ch| {
                let code = ch as u32;
                if let Some(widths) = &self.widths {
                    widths.get(&code).copied().unwrap_or(self.default_width)
                } else if code < 128 {
                    helvetica_width(code)
                } else {
                    self.default_width
                }
            })
            .sum::<f64>();
        units / 1000.0 * self.size
    }
}

fn helvetica_width(code: u32) -> f64 {
    match code {
        32 => 278.0,
        33..=35 => 278.0,
        36..=38 => 556.0,
        39 => 191.0,
        40..=41 => 333.0,
        42 => 389.0,
        43..=44 => 584.0,
        45 => 333.0,
        46..=47 => 278.0,
        48..=57 => 556.0,
        58..=59 => 278.0,
        60..=62 => 584.0,
        63 => 556.0,
        64 => 1015.0,
        65 => 667.0,
        66 => 667.0,
        67..=68 => 722.0,
        69 => 667.0,
        70 => 611.0,
        71 => 778.0,
        72 => 722.0,
        73 => 278.0,
        74 => 500.0,
        75 => 667.0,
        76 => 556.0,
        77 => 833.0,
        78 => 722.0,
        79 => 778.0,
        80 => 667.0,
        81 => 778.0,
        82 => 722.0,
        83 => 667.0,
        84 => 611.0,
        85 => 722.0,
        86 => 667.0,
        87 => 944.0,
        88..=89 => 667.0,
        90 => 611.0,
        91..=93 => 278.0,
        94 => 469.0,
        95 => 556.0,
        96 => 333.0,
        97 => 556.0,
        98 => 556.0,
        99 => 500.0,
        100..=101 => 556.0,
        102 => 278.0,
        103 => 556.0,
        104 => 556.0,
        105..=106 => 222.0,
        107 => 500.0,
        108 => 222.0,
        109 => 833.0,
        110 => 556.0,
        111 => 556.0,
        112 => 556.0,
        113 => 556.0,
        114 => 333.0,
        115 => 500.0,
        116 => 278.0,
        117 => 556.0,
        118 => 500.0,
        119 => 722.0,
        120..=122 => 500.0,
        123 => 334.0,
        124 => 260.0,
        125 => 334.0,
        126 => 584.0,
        _ => 556.0,
    }
}

fn parse_da(da: &str) -> (Option<String>, f64) {
    let tokens: Vec<&str> = da.split_whitespace().collect();
    let mut name = None;
    let mut size = 0.0;
    for window in tokens.windows(3) {
        if window[2] == "Tf" {
            if let Some(stripped) = window[0].strip_prefix('/') {
                name = Some(stripped.to_owned());
            }
            size = window[1].parse::<f64>().unwrap_or(0.0);
        }
    }
    (name, size)
}

fn allocate(next_number: &mut u32) -> u32 {
    let number = *next_number;
    *next_number = next_number.saturating_add(1);
    number
}

fn widget_states(document: &Document, widget: &Dict) -> Result<Vec<String>, WriteError> {
    let normal = widget
        .get("AP")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .and_then(|ap| ap.get("N").map(|value| document.resolve(value)))
        .and_then(|object| object.as_dict_like().cloned());
    let Some(normal) = normal else {
        return Err(WriteError::Unsupported(
            "button widget has no /AP /N appearance dictionary".to_owned(),
        ));
    };
    Ok(normal
        .entries()
        .iter()
        .map(|(key, _)| key.clone())
        .collect())
}

fn field_options(document: &Document, option_object: Option<&Object>) -> Vec<(String, String)> {
    let Some(options) = option_object
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for option in options {
        let resolved = document.resolve(&option);
        if let Some(text) = decode_text(&resolved) {
            out.push((text.clone(), text));
        } else if let Some(pair) = resolved.as_array() {
            let export = pair
                .first()
                .map(|value| document.resolve(value))
                .and_then(|value| decode_text(&value))
                .unwrap_or_default();
            let display = pair
                .get(1)
                .map(|value| document.resolve(value))
                .and_then(|value| decode_text(&value))
                .unwrap_or_else(|| export.clone());
            out.push((export, display));
        }
    }
    out
}

fn field_dr_fonts(document: &Document, field: &Dict) -> Option<Dict> {
    let dr = field
        .get("DR")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())?;
    let font = dr.get("Font")?;
    document.resolve(font).as_dict_like().cloned()
}

fn merge_font_dicts(base: Option<Dict>, overlay: Option<Dict>) -> Option<Dict> {
    match (base, overlay) {
        (None, None) => None,
        (Some(base), None) => Some(base),
        (None, Some(overlay)) => Some(overlay),
        (Some(mut base), Some(overlay)) => {
            for (name, value) in overlay.entries() {
                base.insert(name.clone(), value.clone());
            }
            Some(base)
        }
    }
}

fn collect_field_nodes(document: &Document) -> Result<Vec<FieldNode>, WriteError> {
    let (nodes, _) = collect_form(document)?;
    Ok(nodes)
}

fn collect_form(document: &Document) -> Result<(Vec<FieldNode>, FormContext), WriteError> {
    let catalog = document.catalog()?;
    let Some(acroform) = catalog
        .get("AcroForm")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        return Ok((
            Vec::new(),
            FormContext {
                fonts: None,
                default_da: String::new(),
            },
        ));
    };
    let fonts = acroform
        .get("DR")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .and_then(|dr| dr.get("Font").cloned())
        .map(|value| document.resolve(&value))
        .and_then(|object| object.as_dict_like().cloned());
    let default_da = acroform.get("DA").and_then(decode_text).unwrap_or_default();
    let fields = acroform
        .get("Fields")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    let mut out = Vec::new();
    walk_fields(
        document,
        &fields,
        "",
        None,
        0,
        None,
        None,
        0,
        fonts.clone(),
        &mut out,
    )?;
    Ok((out, FormContext { fonts, default_da }))
}

#[allow(clippy::too_many_arguments)]
fn walk_fields(
    document: &Document,
    fields: &[Object],
    prefix: &str,
    inherited_type: Option<&str>,
    inherited_flags: i64,
    inherited_options: Option<Object>,
    inherited_da: Option<String>,
    inherited_quadding: i64,
    inherited_fonts: Option<Dict>,
    out: &mut Vec<FieldNode>,
) -> Result<(), WriteError> {
    for field in fields {
        let Some(reference) = field.as_ref() else {
            continue;
        };
        let object = document.get_object(reference.0)?;
        let Some(dict) = object.as_dict_like().cloned() else {
            continue;
        };
        let partial = dict.get("T").and_then(decode_text).unwrap_or_default();
        let name = if partial.is_empty() {
            prefix.to_owned()
        } else if prefix.is_empty() {
            partial
        } else {
            format!("{prefix}.{partial}")
        };
        let field_type = dict
            .get_name("FT")
            .or(inherited_type)
            .unwrap_or("")
            .to_owned();
        let flags = dict
            .get("Ff")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_int())
            .unwrap_or(inherited_flags);
        let effective_options = dict
            .get("Opt")
            .cloned()
            .or_else(|| inherited_options.clone());
        let effective_da = dict
            .get("DA")
            .and_then(decode_text)
            .or_else(|| inherited_da.clone());
        let quadding = dict
            .get("Q")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_int())
            .unwrap_or(inherited_quadding)
            .clamp(0, 2);
        let effective_fonts =
            merge_font_dicts(inherited_fonts.clone(), field_dr_fonts(document, &dict));
        let kids = dict
            .get("Kids")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default();
        let has_named_kids = kids.iter().any(|kid| {
            document
                .resolve(kid)
                .as_dict_like()
                .is_some_and(|kid_dict| kid_dict.get("T").is_some())
        });
        if has_named_kids {
            walk_fields(
                document,
                &kids,
                &name,
                Some(&field_type),
                flags,
                effective_options,
                effective_da,
                quadding,
                effective_fonts,
                out,
            )?;
            continue;
        }
        let mut widgets = Vec::new();
        for kid in &kids {
            if let Some(kid_ref) = kid.as_ref() {
                let kid_object = document.get_object(kid_ref.0)?;
                if let Some(kid_dict) = kid_object.as_dict_like().cloned() {
                    widgets.push((kid_ref, kid_dict));
                }
            }
        }
        if dict.get_name("Subtype") == Some("Widget") || widgets.is_empty() {
            widgets.clear();
        }
        out.push(FieldNode {
            reference,
            dict,
            name,
            field_type,
            flags,
            option_object: effective_options,
            effective_da,
            quadding,
            fonts: effective_fonts,
            widgets,
        });
    }
    Ok(())
}

fn value_text(value: Option<&Object>) -> String {
    match value {
        Some(Object::String(bytes)) => decode_text_bytes(bytes),
        Some(Object::Name(name)) => name.clone(),
        Some(Object::Bool(value)) => value.to_string(),
        Some(Object::Array(items)) => items
            .iter()
            .filter_map(decode_text)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn decode_text(object: &Object) -> Option<String> {
    match object {
        Object::String(bytes) => Some(decode_text_bytes(bytes)),
        Object::Name(name) => Some(name.clone()),
        _ => None,
    }
}

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let mut units = Vec::new();
        for chunk in bytes[2..].chunks_exact(2) {
            units.push(u16::from_be_bytes([chunk[0], chunk[1]]));
        }
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn rich_text_xhtml(value: &str) -> String {
    let escaped = value
        .split('\n')
        .map(|line| {
            let mut out = String::new();
            for ch in line.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&apos;"),
                    _ => out.push(ch),
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("</p><p>");
    format!("<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>{escaped}</p></body>")
}

fn pdf_text_bytes(value: &str) -> Vec<u8> {
    if value.bytes().all(|byte| (32..=126).contains(&byte)) {
        value.as_bytes().to_vec()
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in value.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes
    }
}

fn escape_pdf_string(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            32..=126 => out.push(char::from(byte)),
            _ => out.push_str(&format!("\\{byte:03o}")),
        }
    }
    out
}

fn widget_rotation(document: &Document, widget: &Dict) -> i32 {
    let Some(mk) = widget
        .get("MK")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        return 0;
    };
    let rotation = mk.get_int("R").unwrap_or(0).rem_euclid(360);
    if rotation % 90 == 0 {
        rotation as i32
    } else {
        0
    }
}

/// One styled text run parsed from a simple inline color markup value.
#[derive(Debug, Clone, PartialEq)]
pub struct RichTextRun {
    /// Run text without markup.
    pub text: String,
    /// RGB color in 0..=1.
    pub color: [f64; 3],
    /// Whether the run is bold.
    pub bold: bool,
    /// Whether the run is italic.
    pub italic: bool,
}

fn hex_color(color: &str) -> Option<[f64; 3]> {
    if color.len() != 6 || !color.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&color[0..2], 16).ok()? as f64 / 255.0;
    let green = u8::from_str_radix(&color[2..4], 16).ok()? as f64 / 255.0;
    let blue = u8::from_str_radix(&color[4..6], 16).ok()? as f64 / 255.0;
    Some([red, green, blue])
}

/// Parses simple `<color=#RRGGBB>...</color>` markup into styled runs.
///
/// Bold/italic tags are stripped; they are not yet reflected in the
/// appearance font. Invalid color tags leave the color unchanged.
pub fn parse_rich_text_runs(raw: &str) -> Vec<RichTextRun> {
    let mut runs: Vec<RichTextRun> = Vec::new();
    let mut color = [0.0, 0.0, 0.0];
    let mut bold = false;
    let mut italic = false;
    let mut position = 0usize;
    while position < raw.len() {
        let rest = &raw[position..];
        if let Some(end) = rest.find('>') {
            let tag = &rest[..=end];
            match tag {
                "</color>" => color = [0.0, 0.0, 0.0],
                "<b>" => bold = true,
                "</b>" => bold = false,
                "<i>" => italic = true,
                "</i>" => italic = false,
                _ if rest.starts_with("<color=#") => {
                    let hex = &tag[8..tag.len() - 1];
                    if let Some(parsed) = hex_color(hex) {
                        color = parsed;
                    }
                }
                _ => {}
            }
            if tag.starts_with('<') {
                position += end + 1;
                continue;
            }
        }
        let ch = rest.chars().next().expect("non-empty remainder");
        match runs.last_mut() {
            Some(run) if run.color == color && run.bold == bold && run.italic == italic => {
                run.text.push(ch)
            }
            _ => runs.push(RichTextRun {
                text: ch.to_string(),
                color,
                bold,
                italic,
            }),
        }
        position += ch.len_utf8();
    }
    runs
}

struct RichFontNames {
    regular: String,
    bold: String,
    italic: String,
    bold_italic: String,
}

fn appearance_content_rich(
    font: &AppearanceFont,
    fonts: &RichFontNames,
    raw: &str,
    height: f64,
    width: f64,
    quadding: i64,
) -> Vec<u8> {
    let runs = parse_rich_text_runs(raw);
    let plain: String = runs.iter().map(|run| run.text.as_str()).collect();
    let leading = font.size * 1.15;
    let baseline = (height - leading).max(2.0);
    let mut content = format!("BT /{} {:.2} Tf", fonts.regular, font.size);
    let mut previous_x = 0.0;
    let mut offset = 0usize;
    for (line_index, line) in plain.split('\n').enumerate() {
        let line_width = font.text_width(line);
        let x = match quadding {
            1 => ((width - line_width) / 2.0).max(2.0),
            2 => (width - line_width - 2.0).max(2.0),
            _ => 2.0,
        };
        let delta_x = x - previous_x;
        let delta_y = if line_index == 0 { baseline } else { -leading };
        content.push_str(&format!(" {delta_x:.2} {delta_y:.2} Td"));
        previous_x = x;
        let line_end = offset + line.len();
        for run in &runs {
            let run_start = offset;
            let run_end = (run_start + run.text.len()).min(line_end);
            if run_end > run_start {
                let font_name = match (run.bold, run.italic) {
                    (true, true) => &fonts.bold_italic,
                    (true, false) => &fonts.bold,
                    (false, true) => &fonts.italic,
                    (false, false) => &fonts.regular,
                };
                let [red, green, blue] = run.color;
                content.push_str(&format!(
                    " /{} {:.2} Tf {red:.2} {green:.2} {blue:.2} rg",
                    font_name, font.size
                ));
                let bytes = pdf_text_bytes(&run.text[run_start - offset..run_end - offset]);
                content.push_str(&format!(" ({}) Tj", escape_pdf_string(&bytes)));
            }
            offset = run_end;
            if offset >= line_end {
                break;
            }
        }
        offset += 1;
    }
    content.push_str(" ET");
    content.into_bytes()
}

fn allocate_standard_font(
    updates: &mut Vec<ObjectUpdate>,
    next_number: &mut u32,
    name: &str,
    base_font: &str,
    size: f64,
) -> (String, AppearanceFont) {
    let number = allocate(next_number);
    let mut dict = Dict::new();
    dict.insert("Type", Object::Name("Font".to_owned()));
    dict.insert("Subtype", Object::Name("Type1".to_owned()));
    dict.insert("BaseFont", Object::Name(base_font.to_owned()));
    dict.insert("Encoding", Object::Name("WinAnsiEncoding".to_owned()));
    let object = Object::Dict(dict);
    updates.push(ObjectUpdate {
        number,
        generation: 0,
        object: object.clone(),
    });
    (
        name.to_owned(),
        AppearanceFont {
            name: name.to_owned(),
            object,
            size,
            widths: None,
            default_width: 556.0,
        },
    )
}

fn appearance_content(
    font: &AppearanceFont,
    value: &str,
    height: f64,
    width: f64,
    quadding: i64,
) -> Vec<u8> {
    let leading = font.size * 1.15;
    let baseline = (height - leading).max(2.0);
    let mut content = format!("BT /{} {:.2} Tf", font.name, font.size);
    let mut previous_x = 0.0;
    for (line_index, line) in value.split('\n').enumerate() {
        let line_width = font.text_width(line);
        let x = match quadding {
            1 => ((width - line_width) / 2.0).max(2.0),
            2 => (width - line_width - 2.0).max(2.0),
            _ => 2.0,
        };
        let delta_x = x - previous_x;
        let delta_y = if line_index == 0 { baseline } else { -leading };
        content.push_str(&format!(" {delta_x:.2} {delta_y:.2} Td"));
        previous_x = x;
        let bytes = pdf_text_bytes(line);
        content.push_str(&format!(" ({}) Tj", escape_pdf_string(&bytes)));
    }
    content.push_str(" ET");
    content.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>".to_owned(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 110 30] /V () >>"
                .to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn reads_and_fills_text_form_field() {
        let document = Document::open(form_pdf()).expect("open form pdf");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "name");
        assert_eq!(fields[0].field_type, "Tx");
        assert_eq!(fields[0].value, "");

        let (updates, trailer) =
            fill_form(&document, &[("name".to_owned(), "Alice".to_owned())]).expect("fill form");
        assert!(updates.len() >= 3);
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save form");
        let reopened = Document::open(saved).expect("reopen filled form");
        let fields = read_form_fields(&reopened).expect("read filled fields");
        assert_eq!(fields[0].value, "Alice");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let appearance = widget
            .get("AP")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|ap| ap.get("N").cloned())
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(&appearance) else {
            panic!("appearance should be a stream");
        };
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("(Alice)"));
    }

    fn mixed_form_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 6 0 R 7 0 R] /DR << /Font << /F1 8 0 R >> >> /DA (0 g /F1 10 Tf) >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R 6 0 R 7 0 R] >>".to_owned(),
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 110 30] /DA (/F1 10 Tf 0 g) /V () >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let stream = b"BT ET";
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length {} >>\nstream\n{}\nendstream\nendobj\n",
                stream.len(),
                String::from_utf8_lossy(stream)
            )
            .as_bytes(),
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"6 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /Rect [10 40 30 60] /AP << /N << /Off 5 0 R /Yes 5 0 R >> >> /AS /Off /V /Off >>\nendobj\n",
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"7 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /Opt [(one) (two)] /T (choice) /Rect [10 70 110 90] /V (one) >>\nendobj\n",
        );
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"8 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n",
        );
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn fills_text_checkbox_and_choice_reusing_dr_font() {
        let document = Document::open(mixed_form_pdf()).expect("open mixed form");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(
            fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            ["name", "agree", "choice"]
        );
        let values = vec![
            ("name".to_owned(), "Alice".to_owned()),
            ("agree".to_owned(), "Yes".to_owned()),
            ("choice".to_owned(), "two".to_owned()),
        ];
        let (updates, trailer) = fill_form(&document, &values).expect("fill mixed form");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        assert!(
            !String::from_utf8_lossy(&saved).contains("BaseFont /Helvetica"),
            "DR Courier font should be reused instead of creating Helvetica"
        );
        let reopened = Document::open(saved).expect("reopen");
        let fields = read_form_fields(&reopened).expect("read filled fields");
        let by_name: HashMap<_, _> = fields
            .iter()
            .map(|field| (field.name.as_str(), field.value.as_str()))
            .collect();
        assert_eq!(by_name.get("name"), Some(&"Alice"));
        assert_eq!(by_name.get("agree"), Some(&"Yes"));
        assert_eq!(by_name.get("choice"), Some(&"two"));
        let checkbox = reopened
            .get_object(6)
            .expect("checkbox")
            .as_dict_like()
            .cloned()
            .expect("dict");
        assert_eq!(checkbox.get_name("AS"), Some("Yes"));
        assert_eq!(checkbox.get_name("V"), Some("Yes"));
        let name_field = reopened
            .get_object(4)
            .expect("name field")
            .as_dict_like()
            .cloned()
            .expect("dict");
        let ap_n = name_field
            .get("AP")
            .and_then(|value| reopened.resolve(value).as_dict_like().cloned())
            .and_then(|ap| ap.get("N").cloned())
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(&ap_n) else {
            panic!("appearance stream");
        };
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("/F1 10.00 Tf"));
        assert!(content.contains("(Alice)"));
    }

    fn radio_form_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [5 0 R 6 0 R] >>".to_owned(),
            "<< /FT /Btn /Ff 32768 /T (color) /Kids [5 0 R 6 0 R] /V /Red >>".to_owned(),
            "<< /Type /Annot /Subtype /Widget /Parent 4 0 R /Rect [10 10 30 30] /AP << /N << /Off 7 0 R /Red 7 0 R >> >> /AS /Red >>".to_owned(),
            "<< /Type /Annot /Subtype /Widget /Parent 4 0 R /Rect [40 10 60 30] /AP << /N << /Off 7 0 R /Blue 7 0 R >> >> /AS /Off >>".to_owned(),
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 5 >>\nstream\nBT ET\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn fills_radio_group_and_updates_widget_states() {
        let document = Document::open(radio_form_pdf()).expect("open radio form");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].field_type, "Btn");
        assert_eq!(fields[0].value, "Red");
        let (updates, trailer) =
            fill_form(&document, &[("color".to_owned(), "Blue".to_owned())]).expect("fill radio");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen radio");
        let fields = read_form_fields(&reopened).expect("read fields after fill");
        assert_eq!(fields[0].value, "Blue");
        let red = reopened
            .get_object(5)
            .expect("red")
            .as_dict_like()
            .cloned()
            .expect("dict");
        let blue = reopened
            .get_object(6)
            .expect("blue")
            .as_dict_like()
            .cloned()
            .expect("dict");
        assert_eq!(red.get_name("AS"), Some("Off"));
        assert_eq!(blue.get_name("AS"), Some("Blue"));
    }

    fn inherited_form_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [6 0 R] >>",
            "<< /Fields [5 0 R] >>",
            "<< /T (parent) /FT /Ch /Ff 262144 /Opt [(one) (two)] /DA (/Helv 18 Tf 0 g) /Kids [6 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [10 10 120 40] >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn inherits_choice_flags_options_and_da_from_parent_field() {
        let document = Document::open(inherited_form_pdf()).expect("open inherited form");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "parent");
        assert_eq!(fields[0].field_type, "Ch");
        let (updates, trailer) =
            fill_form(&document, &[("parent".to_owned(), "Custom".to_owned())])
                .expect("fill inherited choice");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen filled inherited form");
        let fields = read_form_fields(&reopened).expect("read filled fields");
        assert_eq!(fields[0].value, "Custom");
        let widget = reopened
            .get_object(6)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let appearance = widget
            .get("AP")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|ap| ap.get("N").cloned())
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(&appearance) else {
            panic!("appearance should be a stream");
        };
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("/Helv 18.00 Tf"), "{content}");
        assert!(content.contains("(Custom)"), "{content}");
    }

    fn multi_choice_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR << /Font << /Helv 5 0 R >> >> /DA (/Helv 12 Tf 0 g) >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Ch /T (colors) /Ff 1048576 /Opt [[(r) (Red)] [(g) (Green)] [(b) (Blue)]] /Rect [10 10 120 60] >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn fills_multi_select_choice_with_export_array_and_indices() {
        let document = Document::open(multi_choice_pdf()).expect("open multi choice");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(fields[0].name, "colors");
        assert_eq!(fields[0].field_type, "Ch");
        assert_eq!(fields[0].value, "");
        let (updates, trailer) = fill_form_multi(
            &document,
            &[("colors".to_owned(), vec!["Red".to_owned(), "b".to_owned()])],
        )
        .expect("fill multi choice");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen filled multi choice");
        let fields = read_form_fields(&reopened).expect("read filled fields");
        assert_eq!(fields[0].value, "r\nb");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let value = widget.get("V").expect("V array");
        let Object::Array(exports) = value else {
            panic!("V should be an array");
        };
        let exports: Vec<&[u8]> = exports.iter().filter_map(Object::as_bytes).collect();
        assert_eq!(exports, [b"r".as_slice(), b"b".as_slice()]);
        let Object::Array(indices) = widget.get("I").expect("I array") else {
            panic!("I should be an array");
        };
        let indices: Vec<i64> = indices.iter().filter_map(Object::as_int).collect();
        assert_eq!(indices, [0, 2]);
        let appearance = widget
            .get("AP")
            .and_then(Object::as_dict)
            .and_then(|ap| ap.get("N"))
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(appearance) else {
            panic!("appearance should be a stream");
        };
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("(Red) Tj"), "{content}");
        assert!(content.contains("(Blue) Tj"), "{content}");
        let (updates, _) = fill_form_multi(&reopened, &[("colors".to_owned(), Vec::new())])
            .expect("clear multi choice");
        let saved = crate::incremental_save(&reopened, &updates, &Dict::new()).expect("save clear");
        let reopened = Document::open(saved).expect("reopen cleared");
        let fields = read_form_fields(&reopened).expect("read cleared fields");
        assert_eq!(fields[0].value, "");
        assert!(fill_form(&reopened, &[("colors".to_owned(), "Red".to_owned())]).is_ok());
        assert!(
            fill_form_multi(
                &reopened,
                &[(
                    "colors".to_owned(),
                    vec!["Red".to_owned(), "Blue".to_owned()],
                )]
            )
            .is_ok()
        );
    }

    fn rich_text_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 33554432 /T (note) /Rect [10 10 180 40] /V () >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn fills_rich_text_field_and_writes_escaped_rv() {
        let document = Document::open(rich_text_pdf()).expect("open rich text form");
        let (updates, trailer) = fill_form(
            &document,
            &[("note".to_owned(), "Hello <World> & \"Q\"\nline2".to_owned())],
        )
        .expect("fill rich text");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen rich text");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let rv = widget
            .get("RV")
            .and_then(Object::as_bytes)
            .expect("RV string");
        let rv_text = String::from_utf8_lossy(rv);
        assert!(
            rv_text.contains("Hello &lt;World&gt; &amp; &quot;Q&quot;"),
            "{rv_text}"
        );
        assert!(rv_text.contains("</p><p>line2</p>"), "{rv_text}");
        assert!(rv_text.starts_with("<body xmlns=\"http://www.w3.org/1999/xhtml\">"));
        let fields = read_form_fields(&reopened).expect("fields");
        assert_eq!(fields[0].value, "Hello <World> & \"Q\"\nline2");
        let plain = Document::open(form_pdf()).expect("open plain form");
        let (updates, trailer) =
            fill_form(&plain, &[("name".to_owned(), "x".to_owned())]).expect("fill plain");
        let saved = crate::incremental_save(&plain, &updates, &trailer).expect("save plain");
        let reopened = Document::open(saved).expect("reopen plain");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        assert!(widget.get("RV").is_none());
    }

    fn inherited_dr_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [6 0 R] >>",
            "<< /T (group) /Kids [6 0 R] /DR << /Font << /Helv 5 0 R >> >> >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Annot /Subtype /Widget /Parent 4 0 R /FT /Tx /T (child) /DA (/Helv 14 Tf 0 g) /Rect [10 10 180 40] >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn inherits_dr_font_from_parent_field_for_appearance() {
        let document = Document::open(inherited_dr_pdf()).expect("open inherited DR form");
        let fields = read_form_fields(&document).expect("read fields");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "group.child");
        let (updates, trailer) =
            fill_form(&document, &[("group.child".to_owned(), "Hello".to_owned())])
                .expect("fill with inherited DR font");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let widget = reopened
            .get_object(6)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let appearance = widget
            .get("AP")
            .and_then(Object::as_dict)
            .and_then(|ap| ap.get("N"))
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(appearance) else {
            panic!("appearance should be a stream");
        };
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("/Helv 14.00 Tf"), "{content}");
        let fonts = stream
            .dict
            .get("Resources")
            .map(|value| reopened.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
            .and_then(|resources| resources.get("Font").cloned())
            .map(|value| reopened.resolve(&value))
            .and_then(|object| object.as_dict_like().cloned())
            .expect("appearance fonts");
        assert!(
            matches!(fonts.get("Helv"), Some(Object::Reference((5, 0)))),
            "expected inherited font object 5 0 R, got {:?}",
            fonts.get("Helv")
        );
    }

    fn rotated_form_pdf(rotation: i32) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DA (/Helv 12 Tf 0 g) >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 150] /Annots [4 0 R] >>".to_owned(),
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 110 30] /MK << /R {rotation} >> /V () >>"
            ),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn applies_widget_mk_rotation_to_appearance_bbox_and_matrix() {
        let expected = [
            (
                90,
                [0.0, 0.0, 20.0, 100.0],
                [0.0, 1.0, -1.0, 0.0, 100.0, 0.0],
            ),
            (
                180,
                [0.0, 0.0, 100.0, 20.0],
                [-1.0, 0.0, 0.0, -1.0, 100.0, 20.0],
            ),
            (
                270,
                [0.0, 0.0, 20.0, 100.0],
                [0.0, -1.0, 1.0, 0.0, 0.0, 20.0],
            ),
        ];
        for (rotation, bbox, matrix) in expected {
            let document = Document::open(rotated_form_pdf(rotation)).expect("open rotated form");
            let (updates, trailer) = fill_form(&document, &[("name".to_owned(), "Hi".to_owned())])
                .expect("fill rotated form");
            let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
            let reopened = Document::open(saved).expect("reopen");
            let widget = reopened
                .get_object(4)
                .expect("widget")
                .as_dict_like()
                .cloned()
                .expect("widget dict");
            let appearance = widget
                .get("AP")
                .and_then(Object::as_dict)
                .and_then(|ap| ap.get("N"))
                .expect("AP N");
            let Object::Stream(stream) = reopened.resolve(appearance) else {
                panic!("appearance stream");
            };
            let bbox_values: Vec<f64> = stream
                .dict
                .get("BBox")
                .and_then(Object::as_array)
                .map(|items| items.iter().filter_map(Object::as_f64).collect())
                .expect("BBox");
            assert_eq!(bbox_values, bbox, "rotation {rotation}");
            let matrix_values: Vec<f64> = stream
                .dict
                .get("Matrix")
                .and_then(Object::as_array)
                .map(|items| items.iter().filter_map(Object::as_f64).collect())
                .expect("Matrix");
            assert_eq!(matrix_values, matrix, "rotation {rotation}");
            let content = String::from_utf8_lossy(&stream.data);
            assert!(content.contains("(Hi) Tj"), "{content}");
            let pages = reopened.pages().expect("pages");
            let extracted =
                pagella_pdf::text_extract::extract_page_text_with_document(&reopened, &pages[0], 0)
                    .expect("extract rotated annotation");
            assert_eq!(extracted.spans.len(), 1);
            assert_eq!(extracted.spans[0].text, "Hi");
            let transform = extracted.spans[0].transform;
            let rotated = transform.b.abs() > 1e-6
                || transform.c.abs() > 1e-6
                || transform.a < 0.0
                || transform.d < 0.0;
            assert!(rotated, "span transform should be rotated: {transform:?}");
        }
        let negative = Document::open(rotated_form_pdf(-90)).expect("open negative rotation");
        let (updates, trailer) =
            fill_form(&negative, &[("name".to_owned(), "Hi".to_owned())]).expect("fill -90");
        let saved = crate::incremental_save(&negative, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen -90");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let appearance = widget
            .get("AP")
            .and_then(Object::as_dict)
            .and_then(|ap| ap.get("N"))
            .expect("AP N");
        let Object::Stream(stream) = reopened.resolve(appearance) else {
            panic!("appearance stream");
        };
        assert!(
            matches!(stream.dict.get("Matrix"), Some(Object::Array(_))),
            "-90 should normalize to 270"
        );
    }

    fn quadding_form_pdf(quadding: i64) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DR << /Font << /Helv 6 0 R >> >> >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [5 0 R] >>".to_owned(),
            format!("<< /T (group) /FT /Tx /Q {quadding} /Kids [5 0 R] >>"),
            "<< /Type /Annot /Subtype /Widget /Parent 4 0 R /Rect [10 10 110 30] /DA (/Helv 12 Tf 0 g) /V () >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn aligns_text_appearance_with_inherited_quadding() {
        for (quadding, expected_x) in [(0, "2.00"), (1, "44.34"), (2, "86.67")] {
            let document = Document::open(quadding_form_pdf(quadding)).expect("open quadding");
            let (updates, trailer) = fill_form(&document, &[("group".to_owned(), "Hi".to_owned())])
                .expect("fill quadding");
            let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
            let reopened = Document::open(saved).expect("reopen quadding");
            let widget = reopened
                .get_object(5)
                .expect("widget")
                .as_dict_like()
                .cloned()
                .expect("widget dict");
            let appearance = widget
                .get("AP")
                .and_then(Object::as_dict)
                .and_then(|ap| ap.get("N"))
                .expect("AP N");
            let Object::Stream(stream) = reopened.resolve(appearance) else {
                panic!("appearance stream");
            };
            let content = String::from_utf8_lossy(&stream.data);
            assert!(
                content.contains(&format!(" {expected_x} 6.20 Td")),
                "quadding {quadding}: {content}"
            );
            assert!(content.contains("(Hi) Tj"), "{content}");
        }
    }

    #[test]
    fn parses_inline_color_runs_for_rich_appearance() {
        let runs = parse_rich_text_runs("<color=#ff0000>Red</color>Plain<b>Bold</b>");
        assert_eq!(
            runs,
            vec![
                RichTextRun {
                    text: "Red".to_owned(),
                    color: [1.0, 0.0, 0.0],
                    bold: false,
                    italic: false,
                },
                RichTextRun {
                    text: "Plain".to_owned(),
                    color: [0.0, 0.0, 0.0],
                    bold: false,
                    italic: false,
                },
                RichTextRun {
                    text: "Bold".to_owned(),
                    color: [0.0, 0.0, 0.0],
                    bold: true,
                    italic: false,
                },
            ]
        );
    }

    #[test]
    fn writes_rich_text_color_into_field_appearance() {
        let document = Document::open(
            String::from_utf8(form_pdf())
                .expect("utf8")
                .replace("/V ()", "/V () /Ff 33554432")
                .into_bytes(),
        )
        .expect("open rich form pdf");
        let (updates, trailer) = fill_form(
            &document,
            &[(
                "name".to_owned(),
                "<color=#ff0000>Red</color>Plain".to_owned(),
            )],
        )
        .expect("fill rich field");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let ap = reopened
            .resolve(widget.get("AP").expect("AP"))
            .as_dict_like()
            .cloned()
            .expect("AP dict");
        let normal = reopened.resolve(ap.get("N").expect("normal appearance"));
        let stream = normal.as_stream().expect("appearance stream");
        let content = String::from_utf8_lossy(&stream.data);
        assert!(content.contains("1.00 0.00 0.00 rg"));
        assert!(content.contains("(Red) Tj"));
        assert!(content.contains("(Plain) Tj"));
    }

    #[test]
    fn writes_bold_and_italic_fonts_for_rich_appearance() {
        let document = Document::open(
            String::from_utf8(form_pdf())
                .expect("utf8")
                .replace("/V ()", "/V () /Ff 33554432")
                .into_bytes(),
        )
        .expect("open rich form pdf");
        let (updates, trailer) = fill_form(
            &document,
            &[("name".to_owned(), "<b>Bold</b><i>Italic</i>".to_owned())],
        )
        .expect("fill styled field");
        let saved = crate::incremental_save(&document, &updates, &trailer).expect("save");
        let reopened = Document::open(saved.clone()).expect("reopen");
        let widget = reopened
            .get_object(4)
            .expect("widget")
            .as_dict_like()
            .cloned()
            .expect("widget dict");
        let ap = reopened
            .resolve(widget.get("AP").expect("AP"))
            .as_dict_like()
            .cloned()
            .expect("AP dict");
        let normal = reopened.resolve(ap.get("N").expect("normal appearance"));
        let content = String::from_utf8_lossy(&normal.as_stream().expect("stream").data);
        assert!(content.contains("/HB 12.00 Tf"));
        assert!(content.contains("/HI 12.00 Tf"));
        assert!(String::from_utf8_lossy(&saved).contains("/Helvetica-Bold"));
        assert!(String::from_utf8_lossy(&saved).contains("/Helvetica-Oblique"));
    }

    #[test]
    fn fill_form_rejects_unknown_and_oversized_values() {
        let document = Document::open(form_pdf()).expect("open form pdf");
        // Unknown field names are invalid.
        assert!(fill_form(&document, &[("missing".to_owned(), "x".to_owned())]).is_err());
        // A text field receiving two values is invalid.
        let mut document = Document::open(form_pdf()).expect("open form pdf");
        let _ = &mut document;
        let values = vec![("name".to_owned(), vec!["a".to_owned(), "b".to_owned()])];
        assert!(fill_form_multi(&document, &values).is_err());
    }

    #[test]
    fn reads_fields_from_missing_acroform_and_plain_documents() {
        // A document without /AcroForm yields no fields.
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        let document = Document::open(pdf).expect("open");
        let fields = read_form_fields(&document).expect("no acroform");
        assert!(fields.is_empty());
    }

    #[test]
    fn parses_rich_text_runs_with_color_and_style_tags() {
        let runs = parse_rich_text_runs("plain<b>bold</b><i>em</i>");
        assert_eq!(runs.len(), 3);
        assert!(!runs[0].bold && !runs[0].italic);
        assert_eq!(runs[0].text, "plain");
        assert!(runs[1].bold && !runs[1].italic);
        assert_eq!(runs[1].text, "bold");
        assert!(!runs[2].bold && runs[2].italic);
        assert_eq!(runs[2].text, "em");
        // Color tag round-trip: set then reset.
        let runs = parse_rich_text_runs("<color=#FF0000>red</color>black");
        assert_eq!(runs.len(), 2);
        assert!((runs[0].color[0] - 1.0).abs() < 1e-9);
        assert_eq!(runs[0].text, "red");
        assert!(runs[1].color.iter().all(|value| value.abs() < 1e-9));
        assert_eq!(runs[1].text, "black");
        // Unknown tags are dropped, text is kept.
        let runs = parse_rich_text_runs("<oops>text");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "text");
        // Empty input produces no runs.
        assert!(parse_rich_text_runs("").is_empty());
    }
}
