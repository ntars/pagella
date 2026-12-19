//! Minimal CSS parser for EPUB XHTML styling.

use pagella_ir::{Color, TextAlign};

#[derive(Debug, Clone, Default)]
pub struct CssProperties {
    pub font_size: Option<f64>,
    pub color: Option<Color>,
    pub line_height: Option<f64>,
    pub text_align: Option<TextAlign>,
    pub text_indent: Option<f64>,
    pub font_family: Option<String>,
}

impl CssProperties {
    pub fn merge(&mut self, overrides: &Self) {
        if overrides.font_size.is_some() {
            self.font_size = overrides.font_size;
        }
        if overrides.color.is_some() {
            self.color = overrides.color;
        }
        if overrides.line_height.is_some() {
            self.line_height = overrides.line_height;
        }
        if overrides.text_align.is_some() {
            self.text_align = overrides.text_align;
        }
        if overrides.text_indent.is_some() {
            self.text_indent = overrides.text_indent;
        }
        if overrides.font_family.is_some() {
            self.font_family = overrides.font_family.clone();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    Tag(String),
    Class(String),
    Id(String),
    TagClass(String, String),
}

impl Selector {
    fn matches(&self, tag: &str, id: Option<&str>, classes: &[&str]) -> bool {
        match self {
            Self::Tag(name) => name == tag,
            Self::Class(name) => classes.iter().any(|class| class == name),
            Self::Id(name) => id.is_some_and(|value| value == name),
            Self::TagClass(tag_name, class_name) => {
                tag_name == tag && classes.iter().any(|class| class == class_name)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CssRule {
    pub selector: Selector,
    pub properties: CssProperties,
}

pub fn parse_css(text: &str) -> Vec<CssRule> {
    let clean = strip_comments(text);
    let mut rules = Vec::new();
    let bytes = clean.as_bytes();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(open_rel) = clean[cursor..].find('{') else {
            break;
        };
        let open = cursor + open_rel;
        let Some(close_rel) = clean[open + 1..].find('}') else {
            break;
        };
        let close = open + 1 + close_rel;
        let selector_text = clean[cursor..open].trim();
        let properties = parse_declarations(&clean[open + 1..close]);
        for selector in selector_text.split(',') {
            if let Some(selector) = parse_selector(selector.trim()) {
                rules.push(CssRule {
                    selector,
                    properties: properties.clone(),
                });
            }
        }
        cursor = close + 1;
    }
    rules
}

fn strip_comments(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while cursor < text.len() {
        if let Some(relative) = text[cursor..].find("/*") {
            let start = cursor + relative;
            output.push_str(&text[cursor..start]);
            if let Some(end_relative) = text[start + 2..].find("*/") {
                cursor = start + 2 + end_relative + 2;
            } else {
                break;
            }
        } else {
            output.push_str(&text[cursor..]);
            break;
        }
    }
    output
}

fn parse_selector(text: &str) -> Option<Selector> {
    if text.is_empty()
        || text.contains(' ')
        || text.contains('>')
        || text.contains('+')
        || text.contains('[')
        || text.contains(':')
        || text == "*"
    {
        return None;
    }
    if let Some(name) = text.strip_prefix('.') {
        return (!name.is_empty()).then(|| Selector::Class(name.to_owned()));
    }
    if let Some(name) = text.strip_prefix('#') {
        return (!name.is_empty()).then(|| Selector::Id(name.to_owned()));
    }
    if let Some((tag, class)) = text.split_once('.') {
        if !tag.is_empty() && !class.is_empty() {
            return Some(Selector::TagClass(tag.to_owned(), class.to_owned()));
        }
        return None;
    }
    Some(Selector::Tag(text.to_owned()))
}

pub fn parse_declarations(text: &str) -> CssProperties {
    let mut properties = CssProperties::default();
    for declaration in text.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match name.as_str() {
            "font-size" => {
                if let Some(size) = parse_length(value) {
                    if size.is_finite() && size > 0.0 {
                        properties.font_size = Some(size);
                    }
                }
            }
            "color" => {
                if let Some(color) = parse_color(value) {
                    properties.color = Some(color);
                }
            }
            "line-height" => {
                if let Some(height) = parse_line_height(value) {
                    if height.is_finite() && height > 0.0 {
                        properties.line_height = Some(height);
                    }
                }
            }
            "text-align" => {
                properties.text_align = match value.to_ascii_lowercase().as_str() {
                    "left" => Some(TextAlign::Left),
                    "center" => Some(TextAlign::Center),
                    "right" => Some(TextAlign::Right),
                    "justify" => Some(TextAlign::Justify),
                    _ => None,
                };
            }
            "text-indent" => {
                if let Some(indent) = parse_length(value) {
                    if indent.is_finite() {
                        properties.text_indent = Some(indent.max(0.0));
                    }
                }
            }
            "font-family" => {
                let family = value
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'')
                    .to_owned();
                if !family.is_empty()
                    && !matches!(family.as_str(), "serif" | "sans-serif" | "monospace")
                {
                    properties.font_family = Some(family);
                }
            }
            _ => {}
        }
    }
    properties
}

fn parse_length(value: &str) -> Option<f64> {
    let value = value.trim();
    let (number, factor) = if let Some(number) = value.strip_suffix("px") {
        (number, 1.0)
    } else if let Some(number) = value.strip_suffix("pt") {
        (number, 1.0)
    } else if let Some(number) = value.strip_suffix("em") {
        (number, 12.0)
    } else if let Some(number) = value.strip_suffix('%') {
        (number, 0.12)
    } else {
        (value, 1.0)
    };
    number
        .trim()
        .parse::<f64>()
        .ok()
        .map(|number| number * factor)
}

fn parse_line_height(value: &str) -> Option<f64> {
    if value.ends_with("px") || value.ends_with("pt") {
        return parse_length(value).map(|length| length / 12.0);
    }
    if value.ends_with("em") {
        return parse_length(value).map(|length| length / 12.0);
    }
    value.parse::<f64>().ok()
}

fn parse_color(value: &str) -> Option<Color> {
    let lowered = value.to_ascii_lowercase();
    match lowered.as_str() {
        "black" => {
            return Some(Color {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
            });
        }
        "white" => {
            return Some(Color {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
            });
        }
        "red" => {
            return Some(Color {
                red: 1.0,
                green: 0.0,
                blue: 0.0,
            });
        }
        "green" => {
            return Some(Color {
                red: 0.0,
                green: 0.5,
                blue: 0.0,
            });
        }
        "blue" => {
            return Some(Color {
                red: 0.0,
                green: 0.0,
                blue: 1.0,
            });
        }
        "gray" | "grey" => {
            return Some(Color {
                red: 0.5,
                green: 0.5,
                blue: 0.5,
            });
        }
        _ => {}
    }
    let hex = lowered.strip_prefix('#')?;
    if hex.len() == 3 {
        let mut components = [0u8; 3];
        for (index, character) in hex.chars().enumerate() {
            let value = character.to_digit(16)? as u8;
            components[index] = value * 17;
        }
        return Some(Color {
            red: f64::from(components[0]) / 255.0,
            green: f64::from(components[1]) / 255.0,
            blue: f64::from(components[2]) / 255.0,
        });
    }
    if hex.len() != 6 {
        return None;
    }
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color {
        red: f64::from(red) / 255.0,
        green: f64::from(green) / 255.0,
        blue: f64::from(blue) / 255.0,
    })
}

pub fn apply_rules(
    rules: &[CssRule],
    tag: &str,
    id: Option<&str>,
    classes: &[&str],
    inline: Option<&str>,
) -> CssProperties {
    let mut result = CssProperties::default();
    for rule in rules {
        if rule.selector.matches(tag, id, classes) {
            result.merge(&rule.properties);
        }
    }
    if let Some(inline) = inline {
        result.merge(&parse_declarations(inline));
    }
    result
}
