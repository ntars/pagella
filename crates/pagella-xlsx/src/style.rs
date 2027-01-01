//! Resolved XLSX visual cell styles (fonts, fills, borders, alignment, theme).
//!
//! The raw `xl/styles.xml` is preserved verbatim in the `xlsx-styles`
//! annotation for XLSX output. This module resolves the subset of styles that
//! flow-format writers (PDF/PPTX) can render into a compact per-cell JSON
//! annotation (`xlsx-cell-styles:<sheet>`): bold/italic, text color, font
//! size, solid fill, border color and horizontal alignment, with theme colors
//! resolved through `xl/theme/theme1.xml` (including tint).

use std::collections::BTreeMap;

use roxmltree::Document;

/// Resolved per-side border colors.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct BorderSides {
    pub(crate) left: Option<[u8; 3]>,
    pub(crate) right: Option<[u8; 3]>,
    pub(crate) top: Option<[u8; 3]>,
    pub(crate) bottom: Option<[u8; 3]>,
}

impl BorderSides {
    fn any(&self) -> bool {
        self.left.is_some() || self.right.is_some() || self.top.is_some() || self.bottom.is_some()
    }

    fn first(&self) -> Option<[u8; 3]> {
        self.left.or(self.right).or(self.top).or(self.bottom)
    }
}

/// Resolved visual style for one cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ResolvedStyle {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) color: Option<[u8; 3]>,
    pub(crate) font_size: Option<f64>,
    pub(crate) fill: Option<[u8; 3]>,
    pub(crate) border: Option<[u8; 3]>,
    pub(crate) border_sides: Option<BorderSides>,
    pub(crate) align: Option<&'static str>,
    pub(crate) vertical: Option<&'static str>,
    pub(crate) link: Option<String>,
}

impl ResolvedStyle {
    /// Returns `true` when the style changes how the cell is rendered.
    pub(crate) fn is_visual(&self) -> bool {
        self.bold
            || self.italic
            || self.color.is_some()
            || self.font_size.is_some()
            || self.fill.is_some()
            || self.border.is_some()
            || self.border_sides.is_some()
            || self.align.is_some()
            || self.vertical.is_some()
            || self.link.is_some()
    }

    /// Encodes the non-default attributes as a JSON object.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        if self.bold {
            map.insert("bold".to_owned(), serde_json::Value::Bool(true));
        }
        if self.italic {
            map.insert("italic".to_owned(), serde_json::Value::Bool(true));
        }
        if let Some([red, green, blue]) = self.color {
            map.insert("color".to_owned(), serde_json::json!([red, green, blue]));
        }
        if let Some(size) = self.font_size {
            map.insert("font_size".to_owned(), serde_json::json!(size));
        }
        if let Some([red, green, blue]) = self.fill {
            map.insert("fill".to_owned(), serde_json::json!([red, green, blue]));
        }
        if let Some([red, green, blue]) = self.border {
            map.insert("border".to_owned(), serde_json::json!([red, green, blue]));
        }
        if let Some(sides) = &self.border_sides {
            let mut object = serde_json::Map::new();
            for (name, color) in [
                ("left", sides.left),
                ("right", sides.right),
                ("top", sides.top),
                ("bottom", sides.bottom),
            ] {
                if let Some([red, green, blue]) = color {
                    object.insert(name.to_owned(), serde_json::json!([red, green, blue]));
                }
            }
            if !object.is_empty() {
                map.insert("border_sides".to_owned(), serde_json::Value::Object(object));
            }
        }
        if let Some(align) = self.align {
            map.insert("align".to_owned(), serde_json::json!(align));
        }
        if let Some(vertical) = self.vertical {
            map.insert("vertical".to_owned(), serde_json::json!(vertical));
        }
        if let Some(link) = &self.link {
            map.insert("link".to_owned(), serde_json::json!(link));
        }
        serde_json::Value::Object(map)
    }
}

/// Resolved differential formatting (conditional format) entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DxfStyle {
    pub(crate) fill: Option<[u8; 3]>,
    pub(crate) color: Option<[u8; 3]>,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
}

/// Resolved cell styles indexed by `cellXfs` style id.
#[derive(Default)]
pub(crate) struct StyleTable {
    pub(crate) styles: Vec<ResolvedStyle>,
    pub(crate) dxfs: Vec<DxfStyle>,
    /// Style features that flow formats still do not render.
    pub(crate) unrendered_features: Vec<&'static str>,
}

#[derive(Default)]
struct FontStyle {
    bold: bool,
    italic: bool,
    color: Option<[u8; 3]>,
    size: Option<f64>,
}

pub(crate) fn parse_hex_rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim();
    let hex = if hex.len() == 8 {
        &hex[2..]
    } else if hex.len() == 6 {
        hex
    } else {
        return None;
    };
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([red, green, blue])
}

fn apply_tint([red, green, blue]: [u8; 3], tint: f64) -> [u8; 3] {
    let adjust = |channel: u8| -> u8 {
        let value = f64::from(channel) / 255.0;
        let result = if tint < 0.0 {
            value * (1.0 + tint)
        } else {
            value + (1.0 - value) * tint
        };
        (result.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [adjust(red), adjust(green), adjust(blue)]
}

fn resolve_color(node: roxmltree::Node<'_, '_>, theme: &[Option<[u8; 3]>; 12]) -> Option<[u8; 3]> {
    let mut color = if let Some(rgb) = node.attribute("rgb") {
        parse_hex_rgb(rgb)
    } else if let Some(index) = node
        .attribute("theme")
        .and_then(|value| value.parse::<usize>().ok())
    {
        theme.get(index).copied().flatten()
    } else {
        None
    };
    if let Some(tint) = node
        .attribute("tint")
        .and_then(|value| value.parse::<f64>().ok())
    {
        color = color.map(|rgb| apply_tint(rgb, tint));
    }
    color
}

fn parse_theme(theme_xml: &str) -> [Option<[u8; 3]>; 12] {
    let mut colors = [None; 12];
    let Ok(document) = Document::parse(theme_xml) else {
        return colors;
    };
    let Some(scheme) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "clrScheme")
    else {
        return colors;
    };
    let mut named: BTreeMap<&str, Option<[u8; 3]>> = BTreeMap::new();
    for child in scheme.children().filter(|node| node.is_element()) {
        let color = child
            .children()
            .find(|node| node.is_element())
            .and_then(|node| match node.tag_name().name() {
                "srgbClr" => node.attribute("val").and_then(parse_hex_rgb),
                "sysClr" => node.attribute("lastClr").and_then(parse_hex_rgb),
                _ => None,
            });
        named.insert(child.tag_name().name(), color);
    }
    // SpreadsheetML theme index order: lt1, dk1, lt2, dk2, accent1..6,
    // hlink, folHlink.
    let order = [
        "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];
    for (index, name) in order.iter().enumerate() {
        colors[index] = named.get(name).copied().flatten();
    }
    colors
}

fn flag_enabled(node: roxmltree::Node<'_, '_>) -> bool {
    match node.attribute("val") {
        Some(value) => !matches!(value, "0" | "false" | "False"),
        None => true,
    }
}

fn parse_fonts(document: &Document<'_>, theme: &[Option<[u8; 3]>; 12]) -> Vec<FontStyle> {
    let mut fonts = Vec::new();
    let Some(fonts_node) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "fonts")
    else {
        return fonts;
    };
    for font in fonts_node
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "font")
    {
        let mut style = FontStyle::default();
        for child in font.children().filter(|node| node.is_element()) {
            match child.tag_name().name() {
                "b" => style.bold = flag_enabled(child),
                "i" => style.italic = flag_enabled(child),
                "sz" => {
                    style.size = child
                        .attribute("val")
                        .and_then(|value| value.parse::<f64>().ok());
                }
                "color" => style.color = resolve_color(child, theme),
                _ => {}
            }
        }
        fonts.push(style);
    }
    fonts
}

fn parse_fills(document: &Document<'_>, theme: &[Option<[u8; 3]>; 12]) -> Vec<Option<[u8; 3]>> {
    let Some(fills_node) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "fills")
    else {
        return Vec::new();
    };
    fills_node
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "fill")
        .map(|fill| -> Option<[u8; 3]> {
            if let Some(pattern) = fill
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "patternFill")
            {
                let solid = pattern.attribute("patternType") == Some("solid");
                let foreground = pattern
                    .children()
                    .find(|node| node.is_element() && node.tag_name().name() == "fgColor")
                    .and_then(|node| resolve_color(node, theme));
                let background = pattern
                    .children()
                    .find(|node| node.is_element() && node.tag_name().name() == "bgColor")
                    .and_then(|node| resolve_color(node, theme));
                return if solid {
                    foreground
                } else {
                    foreground.or(background)
                };
            }
            if let Some(gradient) = fill
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "gradientFill")
            {
                let colors: Vec<[u8; 3]> = gradient
                    .children()
                    .filter(|node| node.is_element() && node.tag_name().name() == "stop")
                    .filter_map(|stop| {
                        stop.children()
                            .find(|node| node.is_element())
                            .and_then(|node| resolve_color(node, theme))
                    })
                    .collect();
                if colors.is_empty() {
                    return None;
                }
                let count = colors.len() as f64;
                let red = (colors.iter().map(|color| f64::from(color[0])).sum::<f64>() / count)
                    .round() as u8;
                let green = (colors.iter().map(|color| f64::from(color[1])).sum::<f64>() / count)
                    .round() as u8;
                let blue = (colors.iter().map(|color| f64::from(color[2])).sum::<f64>() / count)
                    .round() as u8;
                return Some([red, green, blue]);
            }
            None
        })
        .collect()
}

fn parse_borders(document: &Document<'_>, theme: &[Option<[u8; 3]>; 12]) -> Vec<BorderSides> {
    let Some(borders_node) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "borders")
    else {
        return Vec::new();
    };
    borders_node
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "border")
        .map(|border| {
            let mut sides = BorderSides::default();
            for side in border.children().filter(|node| node.is_element()) {
                let target = match side.tag_name().name() {
                    "left" | "start" => &mut sides.left,
                    "right" | "end" => &mut sides.right,
                    "top" => &mut sides.top,
                    "bottom" => &mut sides.bottom,
                    _ => continue,
                };
                let style = side.attribute("style").unwrap_or("none");
                if style.is_empty() || style == "none" {
                    continue;
                }
                let color = side
                    .children()
                    .find(|node| node.is_element() && node.tag_name().name() == "color")
                    .and_then(|node| resolve_color(node, theme))
                    .unwrap_or([0, 0, 0]);
                *target = Some(color);
            }
            sides
        })
        .collect()
}

fn parse_dxfs(document: &Document<'_>, theme: &[Option<[u8; 3]>; 12]) -> Vec<DxfStyle> {
    let Some(dxfs_node) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "dxfs")
    else {
        return Vec::new();
    };
    dxfs_node
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "dxf")
        .map(|dxf| {
            let mut style = DxfStyle::default();
            if let Some(fill) = dxf
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "patternFill")
            {
                let solid = matches!(
                    fill.attribute("patternType"),
                    None | Some("solid") | Some("gray125")
                );
                if solid {
                    style.fill = fill
                        .children()
                        .find(|node| {
                            node.is_element()
                                && matches!(node.tag_name().name(), "fgColor" | "bgColor")
                        })
                        .and_then(|node| resolve_color(node, theme));
                }
            }
            if let Some(font) = dxf
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "font")
            {
                for child in font.children().filter(|node| node.is_element()) {
                    match child.tag_name().name() {
                        "b" => style.bold = flag_enabled(child),
                        "i" => style.italic = flag_enabled(child),
                        "color" => style.color = resolve_color(child, theme),
                        _ => {}
                    }
                }
            }
            style
        })
        .collect()
}

/// Parses a theme part's color scheme for reuse by rich-text run parsing.
pub(crate) fn parse_theme_colors(theme_xml: Option<&str>) -> [Option<[u8; 3]>; 12] {
    theme_xml.map(parse_theme).unwrap_or([None; 12])
}

/// Resolves a `<color>` element against a parsed theme.
pub(crate) fn resolve_color_node(
    node: roxmltree::Node<'_, '_>,
    theme: &[Option<[u8; 3]>; 12],
) -> Option<[u8; 3]> {
    resolve_color(node, theme)
}

/// Returns `true` when any custom number format uses a color token such as
/// `[Red]`, which flow formats do not render yet.
pub(crate) fn has_number_format_color(styles_xml: &str) -> bool {
    let Ok(document) = Document::parse(styles_xml) else {
        return false;
    };
    document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "numFmt")
        .filter_map(|node| node.attribute("formatCode"))
        .any(|code| {
            let mut rest = code;
            while let Some(start) = rest.find('[') {
                let after = &rest[start + 1..];
                let Some(end) = after.find(']') else {
                    break;
                };
                let token = after[..end].trim().to_ascii_lowercase();
                if matches!(
                    token.as_str(),
                    "red" | "blue" | "green" | "black" | "white" | "yellow" | "cyan" | "magenta"
                ) || token.starts_with("color")
                {
                    return true;
                }
                rest = &after[end + 1..];
            }
            false
        })
}

/// Loads resolved cell styles from `xl/styles.xml` and an optional theme part.
pub(crate) fn load(styles_xml: &str, theme_xml: Option<&str>) -> StyleTable {
    let theme = theme_xml.map(parse_theme).unwrap_or([None; 12]);
    let Ok(document) = Document::parse(styles_xml) else {
        return StyleTable::default();
    };
    let fonts = parse_fonts(&document, &theme);
    let fills = parse_fills(&document, &theme);
    let borders = parse_borders(&document, &theme);
    let mut styles = Vec::new();
    if let Some(cell_xfs) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cellXfs")
    {
        for xf in cell_xfs
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "xf")
        {
            let font_id = xf
                .attribute("fontId")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let fill_id = xf
                .attribute("fillId")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let border_id = xf
                .attribute("borderId")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let mut style = ResolvedStyle::default();
            if let Some(font) = fonts.get(font_id) {
                style.bold = font.bold;
                style.italic = font.italic;
                style.color = font.color;
                style.font_size = font.size;
            }
            style.fill = fills.get(fill_id).copied().flatten();
            if let Some(sides) = borders.get(border_id)
                && sides.any()
            {
                style.border = sides.first();
                style.border_sides = Some(sides.clone());
            }
            if let Some(alignment) = xf
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "alignment")
            {
                style.align = match alignment.attribute("horizontal") {
                    Some("center") | Some("centerContinuous") => Some("center"),
                    Some("right") => Some("right"),
                    Some("left") | Some("justify") => Some("left"),
                    _ => None,
                };
                style.vertical = match alignment.attribute("vertical") {
                    Some("center") => Some("middle"),
                    Some("bottom") => Some("bottom"),
                    Some("top") => Some("top"),
                    _ => None,
                };
            }
            styles.push(style);
        }
    }
    let mut unrendered_features: Vec<&'static str> = Vec::new();
    let mut push_feature = |feature: &'static str| {
        if !unrendered_features.contains(&feature) {
            unrendered_features.push(feature);
        }
    };
    for node in document.descendants().filter(|node| node.is_element()) {
        match node.tag_name().name() {
            "dxf" => push_feature("dxf"),
            "gradientFill" => push_feature("gradient_fill"),
            "patternFill"
                if !matches!(
                    node.attribute("patternType"),
                    None | Some("none") | Some("solid")
                ) =>
            {
                push_feature("pattern_fill");
            }
            "diagonal"
                if node
                    .attribute("style")
                    .is_some_and(|style| !style.is_empty() && style != "none") =>
            {
                push_feature("diagonal_border");
            }
            "name"
                if node.parent().is_some_and(|parent| {
                    parent.is_element() && parent.tag_name().name() == "font"
                }) && node.attribute("val").is_some_and(|value| {
                    !value.is_empty() && !value.eq_ignore_ascii_case("Calibri")
                }) =>
            {
                push_feature("font_family");
            }
            "alignment"
                if node
                    .attribute("wrapText")
                    .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true")) =>
            {
                push_feature("wrap_text");
            }
            _ => {}
        }
    }
    let dxfs = parse_dxfs(&document, &theme);
    StyleTable {
        styles,
        dxfs,
        unrendered_features,
    }
}
