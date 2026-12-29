//! OMML (Office Math Markup Language) parsing into a formula layout tree.

use std::fmt;

/// Error returned while parsing OMML XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MathError {
    /// XML parse error message.
    Xml(String),
    /// No `m:oMath` or `m:oMathPara` element was found.
    MissingFormula,
    /// LaTeX input parse error message.
    Latex(String),
}

impl fmt::Display for MathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(message) => write!(formatter, "OMML XML error: {message}"),
            Self::MissingFormula => formatter.write_str("OMML has no m:oMath/m:oMathPara element"),
            Self::Latex(message) => write!(formatter, "LaTeX math error: {message}"),
        }
    }
}

impl std::error::Error for MathError {}

/// A parsed formula structure node for layout.
#[derive(Debug, Clone, PartialEq)]
pub enum MathNode {
    /// A horizontal sequence of child nodes.
    Row(Vec<MathNode>),
    /// Literal text.
    Text(String),
    /// Fraction with numerator and denominator.
    Fraction {
        /// Numerator expression.
        numerator: Box<MathNode>,
        /// Denominator expression.
        denominator: Box<MathNode>,
    },
    /// Radical expression with optional degree.
    Radical {
        /// Optional root degree.
        degree: Option<Box<MathNode>>,
        /// Radicand expression.
        radicand: Box<MathNode>,
    },
    /// Base with optional subscript/superscript.
    Script {
        /// Base expression.
        base: Box<MathNode>,
        /// Subscript expression.
        subscript: Option<Box<MathNode>>,
        /// Superscript expression.
        superscript: Option<Box<MathNode>>,
    },
    /// Large operator such as sum or integral.
    Nary {
        /// Operator character.
        operator: String,
        /// Lower limit expression.
        lower: Option<Box<MathNode>>,
        /// Upper limit expression.
        upper: Option<Box<MathNode>>,
        /// Operated expression.
        body: Box<MathNode>,
    },
    /// Matrix with row-major cells.
    Matrix {
        /// Row count.
        rows: usize,
        /// Column count.
        columns: usize,
        /// Row-major cell expressions.
        cells: Vec<MathNode>,
    },
    /// Delimited expression such as parentheses or brackets.
    Delimiter {
        /// Opening delimiter.
        begin: String,
        /// Closing delimiter.
        end: String,
        /// Delimited content.
        content: Box<MathNode>,
    },
    /// Function application (`sin`, `cos`, ...).
    Function {
        /// Function name text.
        name: String,
        /// Function argument.
        argument: Box<MathNode>,
    },
}

fn local_name<'a>(node: roxmltree::Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}

fn is_math_namespace(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name()
        .namespace()
        .is_none_or(|namespace| namespace.contains("officeDocument/2006/math"))
}

fn attr_val(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value().to_owned())
}

fn children_named<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Vec<roxmltree::Node<'a, 'input>> {
    node.children()
        .filter(|child| child.is_element() && local_name(*child) == name)
        .collect()
}

fn first_child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && local_name(*child) == name)
}

fn parse_optional(node: roxmltree::Node<'_, '_>, name: &str) -> Option<Box<MathNode>> {
    first_child(node, name).map(|child| Box::new(parse_node(child)))
}

fn parse_required(node: roxmltree::Node<'_, '_>, name: &str) -> Box<MathNode> {
    Box::new(
        first_child(node, name)
            .map(parse_node)
            .unwrap_or_else(|| MathNode::Text(String::new())),
    )
}

fn parse_children(node: roxmltree::Node<'_, '_>) -> MathNode {
    let children: Vec<MathNode> = node
        .children()
        .filter(|child| child.is_element() && is_math_namespace(*child))
        .map(parse_node)
        .collect();
    match children.as_slice() {
        [] => MathNode::Row(Vec::new()),
        [only] => only.clone(),
        _ => MathNode::Row(children),
    }
}

fn parse_node(node: roxmltree::Node<'_, '_>) -> MathNode {
    match local_name(node) {
        "r" => {
            let text: String = node
                .descendants()
                .filter(|descendant| {
                    descendant.is_element()
                        && local_name(*descendant) == "t"
                        && is_math_namespace(*descendant)
                })
                .filter_map(|descendant| descendant.text())
                .collect();
            MathNode::Text(text)
        }
        "f" => MathNode::Fraction {
            numerator: parse_required(node, "num"),
            denominator: parse_required(node, "den"),
        },
        "rad" => MathNode::Radical {
            degree: parse_optional(node, "deg"),
            radicand: parse_required(node, "e"),
        },
        "sSup" => MathNode::Script {
            base: parse_required(node, "e"),
            subscript: None,
            superscript: parse_optional(node, "sup"),
        },
        "sSub" => MathNode::Script {
            base: parse_required(node, "e"),
            subscript: parse_optional(node, "sub"),
            superscript: None,
        },
        "sSubSup" => MathNode::Script {
            base: parse_required(node, "e"),
            subscript: parse_optional(node, "sub"),
            superscript: parse_optional(node, "sup"),
        },
        "nary" => {
            let operator = first_child(node, "naryPr")
                .and_then(|properties| first_child(properties, "chr"))
                .and_then(|chr| attr_val(chr, "val"))
                .unwrap_or_else(|| "∫".to_owned());
            MathNode::Nary {
                operator,
                lower: parse_optional(node, "sub"),
                upper: parse_optional(node, "sup"),
                body: parse_required(node, "e"),
            }
        }
        "m" => {
            let mut cells = Vec::new();
            let mut rows = 0usize;
            let mut columns = 0usize;
            for row in children_named(node, "mr") {
                rows += 1;
                let row_cells = children_named(row, "e");
                columns = columns.max(row_cells.len());
                for cell in row_cells {
                    cells.push(parse_node(cell));
                }
            }
            MathNode::Matrix {
                rows,
                columns,
                cells,
            }
        }
        "d" => {
            let properties = first_child(node, "dPr");
            let begin = properties
                .and_then(|properties| first_child(properties, "begChr"))
                .and_then(|chr| attr_val(chr, "val"))
                .unwrap_or_else(|| "(".to_owned());
            let end = properties
                .and_then(|properties| first_child(properties, "endChr"))
                .and_then(|chr| attr_val(chr, "val"))
                .unwrap_or_else(|| ")".to_owned());
            let contents: Vec<MathNode> = children_named(node, "e")
                .into_iter()
                .map(parse_node)
                .collect();
            let content = match contents.as_slice() {
                [] => MathNode::Row(Vec::new()),
                [only] => only.clone(),
                _ => MathNode::Row(contents),
            };
            MathNode::Delimiter {
                begin,
                end,
                content: Box::new(content),
            }
        }
        "func" => {
            let name = first_child(node, "fName")
                .map(parse_text_like)
                .unwrap_or_default();
            MathNode::Function {
                name,
                argument: parse_required(node, "e"),
            }
        }
        "oMath" | "oMathPara" => parse_children(node),
        _ => parse_children(node),
    }
}

fn parse_text_like(node: roxmltree::Node<'_, '_>) -> String {
    match parse_node(node) {
        MathNode::Text(text) => text,
        MathNode::Row(children) => children
            .into_iter()
            .map(|child| match child {
                MathNode::Text(text) => text,
                _ => String::new(),
            })
            .collect(),
        _ => String::new(),
    }
}

/// Parses OMML XML into a formula layout tree.
///
/// The root may be an `m:oMathPara`, `m:oMath`, or any element containing one.
pub fn parse_omml(xml: &str) -> Result<MathNode, MathError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| MathError::Xml(error.to_string()))?;
    let root = document
        .descendants()
        .find(|node| {
            node.is_element()
                && is_math_namespace(*node)
                && matches!(local_name(*node), "oMathPara" | "oMath")
        })
        .ok_or(MathError::MissingFormula)?;
    Ok(parse_node(root))
}

struct LatexParser {
    chars: Vec<char>,
    position: usize,
}

/// Maps a LaTeX command name to a Unicode math symbol.
///
/// Thin wrapper around the parser table so callers can validate expression
/// tokens without parsing a whole formula.
#[must_use]
pub fn latex_symbol(name: &str) -> Option<&'static str> {
    LatexParser::latex_symbol(name)
}

impl LatexParser {
    fn new(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            position: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.position).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.position += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.position += 1;
        }
    }

    fn parse_expression(&mut self, stop: Option<char>) -> Result<MathNode, MathError> {
        let mut nodes = Vec::new();
        loop {
            self.skip_whitespace();
            match self.peek() {
                None => break,
                Some(ch) if Some(ch) == stop => break,
                _ => {}
            }
            let atom = self.parse_atom()?;
            let atom = self.parse_scripts(atom)?;
            nodes.push(atom);
        }
        Ok(match nodes.len() {
            0 => MathNode::Row(Vec::new()),
            1 => nodes.remove(0),
            _ => MathNode::Row(nodes),
        })
    }

    fn parse_group(&mut self) -> Result<MathNode, MathError> {
        self.skip_whitespace();
        if self.peek() == Some('{') {
            self.next();
            let inner = self.parse_expression(Some('}'))?;
            if self.next() != Some('}') {
                return Err(MathError::Latex("missing closing `}`".to_owned()));
            }
            Ok(inner)
        } else {
            self.parse_atom()
        }
    }

    fn parse_atom(&mut self) -> Result<MathNode, MathError> {
        self.skip_whitespace();
        let Some(ch) = self.next() else {
            return Ok(MathNode::Text(String::new()));
        };
        match ch {
            '{' => {
                let inner = self.parse_expression(Some('}'))?;
                if self.next() != Some('}') {
                    return Err(MathError::Latex("missing closing `}`".to_owned()));
                }
                Ok(inner)
            }
            '\\' => self.parse_command(),
            '^' | '_' => Err(MathError::Latex(format!("unexpected script marker `{ch}`"))),
            '}' => Err(MathError::Latex("unexpected closing `}`".to_owned())),
            other if matches!(other, '+' | '-' | '=' | '<' | '>' | ',') => {
                Ok(MathNode::Text(other.to_string()))
            }
            other => {
                let mut text = String::new();
                text.push(other);
                while let Some(next) = self.peek() {
                    if next.is_whitespace()
                        || matches!(
                            next,
                            '\\' | '{'
                                | '}'
                                | '^'
                                | '_'
                                | '&'
                                | '['
                                | ']'
                                | '+'
                                | '-'
                                | '='
                                | '<'
                                | '>'
                                | ','
                        )
                    {
                        break;
                    }
                    text.push(next);
                    self.position += 1;
                }
                Ok(MathNode::Text(text))
            }
        }
    }

    fn read_raw_group(&mut self) -> Result<String, MathError> {
        self.skip_whitespace();
        if self.next() != Some('{') {
            return Err(MathError::Latex("expected `{`".to_owned()));
        }
        let mut value = String::new();
        loop {
            match self.next() {
                Some('}') => return Ok(value),
                Some(ch) => value.push(ch),
                None => return Err(MathError::Latex("missing closing `}`".to_owned())),
            }
        }
    }

    fn read_delimiter(&mut self) -> String {
        self.skip_whitespace();
        match self.peek() {
            Some('\\') => {
                self.next();
                let Some(first) = self.next() else {
                    return String::new();
                };
                if first == '{' {
                    return "{".to_owned();
                }
                if first == '}' {
                    return "}".to_owned();
                }
                if first == '|' {
                    return "‖".to_owned();
                }
                let mut name = first.to_string();
                while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    name.push(self.next().unwrap_or_default());
                }
                match name.as_str() {
                    "lbrace" => "{".to_owned(),
                    "rbrace" => "}".to_owned(),
                    "vert" => "|".to_owned(),
                    "Vert" => "‖".to_owned(),
                    "langle" => "⟨".to_owned(),
                    "rangle" => "⟩".to_owned(),
                    "lfloor" => "⌊".to_owned(),
                    "rfloor" => "⌋".to_owned(),
                    "lceil" => "⌈".to_owned(),
                    "rceil" => "⌉".to_owned(),
                    _ => first.to_string(),
                }
            }
            Some('.') => {
                self.next();
                String::new()
            }
            Some(ch) => {
                self.next();
                ch.to_string()
            }
            None => String::new(),
        }
    }

    fn parse_left_right(&mut self) -> Result<MathNode, MathError> {
        let begin = self.read_delimiter();
        let rest: String = self.chars[self.position..].iter().collect();
        let mut depth = 0usize;
        let mut search = 0usize;
        let mut right_index = None;
        while let Some(offset) = rest[search..].find('\\') {
            let index = search + offset;
            if rest[index..].starts_with("\\left") {
                depth += 1;
                search = index + 5;
            } else if rest[index..].starts_with("\\right") {
                if depth == 0 {
                    right_index = Some(index);
                    break;
                }
                depth -= 1;
                search = index + 6;
            } else if index + 1 < rest.len() {
                let mut chars = rest[index + 1..].chars();
                let _ = chars.next();
                search = index + 1;
            } else {
                break;
            }
        }
        let Some(index) = right_index else {
            return Err(MathError::Latex("missing `\\right`".to_owned()));
        };
        let inner = &rest[..index];
        let consumed_chars = rest[..index].chars().count() + "\\right".chars().count();
        self.position += consumed_chars;
        let end = self.read_delimiter();
        let content = parse_latex(inner.trim())?;
        Ok(MathNode::Delimiter {
            begin,
            end,
            content: Box::new(content),
        })
    }

    fn parse_matrix_environment(&mut self) -> Result<MathNode, MathError> {
        let environment = self.read_raw_group()?;
        let (begin, end) = match environment.as_str() {
            "matrix" => ("", ""),
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "aligned" | "align" | "align*" | "split" | "gathered" => ("", ""),
            "cases" => ("{", ""),
            other => {
                return Err(MathError::Latex(format!(
                    "unsupported LaTeX environment `{other}`"
                )));
            }
        };
        let rest: String = self.chars[self.position..].iter().collect();
        let end_marker = format!("\\end{{{environment}}}");
        let Some(offset) = rest.find(&end_marker) else {
            return Err(MathError::Latex(format!(
                "missing `\\end{{{environment}}}`"
            )));
        };
        let body = &rest[..offset];
        let offset_chars = rest[..offset].chars().count();
        self.position += offset_chars + end_marker.chars().count();
        let row_texts: Vec<&str> = body.split("\\\\").collect();
        let mut cells = Vec::new();
        let mut rows = 0usize;
        let mut columns = 0usize;
        for row_text in row_texts {
            if row_text.trim().is_empty() {
                continue;
            }
            rows += 1;
            let row_cells: Vec<&str> = row_text.split('&').collect();
            columns = columns.max(row_cells.len());
            for cell_text in row_cells {
                cells.push(parse_latex(cell_text.trim())?);
            }
        }
        let matrix = MathNode::Matrix {
            rows,
            columns,
            cells,
        };
        if begin.is_empty() && end.is_empty() {
            Ok(matrix)
        } else {
            Ok(MathNode::Delimiter {
                begin: begin.to_owned(),
                end: end.to_owned(),
                content: Box::new(matrix),
            })
        }
    }

    /// Maps a LaTeX command name to a Unicode math symbol.
    ///
    /// Only commands whose glyph exists in common CJK math fonts are included;
    /// unknown commands remain literal text so no content is silently dropped.
    #[must_use]
    pub fn latex_symbol(name: &str) -> Option<&'static str> {
        Some(match name {
            "alpha" => "α",
            "beta" => "β",
            "gamma" => "γ",
            "delta" => "δ",
            "epsilon" | "varepsilon" => "ε",
            "zeta" => "ζ",
            "eta" => "η",
            "theta" | "vartheta" => "θ",
            "iota" => "ι",
            "kappa" => "κ",
            "lambda" => "λ",
            "mu" => "μ",
            "nu" => "ν",
            "xi" => "ξ",
            "omicron" => "ο",
            "pi" | "varpi" => "π",
            "rho" | "varrho" => "ρ",
            "sigma" | "varsigma" => "σ",
            "tau" => "τ",
            "upsilon" => "υ",
            "phi" | "varphi" => "φ",
            "chi" => "χ",
            "psi" => "ψ",
            "omega" => "ω",
            "Gamma" => "Γ",
            "Delta" => "Δ",
            "Theta" => "Θ",
            "Lambda" => "Λ",
            "Xi" => "Ξ",
            "Pi" => "Π",
            "Sigma" => "Σ",
            "Upsilon" => "Υ",
            "Phi" => "Φ",
            "Psi" => "Ψ",
            "Omega" => "Ω",
            "pm" | "plusmn" => "±",
            "mp" => "∓",
            "times" => "×",
            "div" => "÷",
            "cdot" => "·",
            "ast" => "∗",
            "star" => "⋆",
            "circ" => "∘",
            "bullet" => "•",
            "oplus" => "⊕",
            "otimes" => "⊗",
            "odot" => "⊙",
            "leq" | "le" => "≤",
            "geq" | "ge" => "≥",
            "neq" | "ne" => "≠",
            "approx" => "≈",
            "equiv" => "≡",
            "sim" => "∼",
            "simeq" => "≃",
            "cong" => "≅",
            "propto" => "∝",
            "ll" => "≪",
            "gg" => "≫",
            "in" => "∈",
            "notin" => "∉",
            "ni" => "∋",
            "subset" => "⊂",
            "supset" => "⊃",
            "subseteq" => "⊆",
            "supseteq" => "⊇",
            "cup" => "∪",
            "cap" => "∩",
            "emptyset" => "∅",
            "infty" => "∞",
            "partial" => "∂",
            "nabla" => "∇",
            "forall" => "∀",
            "exists" => "∃",
            "neg" | "lnot" => "¬",
            "land" | "wedge" => "∧",
            "lor" | "vee" => "∨",
            "to" | "rightarrow" => "→",
            "leftarrow" => "←",
            "leftrightarrow" => "↔",
            "Rightarrow" => "⇒",
            "Leftarrow" => "⇐",
            "Leftrightarrow" => "⇔",
            "uparrow" => "↑",
            "downarrow" => "↓",
            "mapsto" => "↦",
            "angle" => "∠",
            "perp" => "⊥",
            "parallel" => "∥",
            "diamond" => "⋄",
            "ldots" | "dots" => "…",
            "cdots" => "⋯",
            "vdots" => "⋮",
            "ddots" => "⋱",
            "sum" => "∑",
            "prod" => "∏",
            "int" => "∫",
            "iint" => "∬",
            "oint" => "∮",
            "bigcup" => "⋃",
            "bigcap" => "⋂",
            "degree" => "°",
            "prime" => "′",
            "hbar" => "ℏ",
            "ell" => "ℓ",
            "Re" => "ℜ",
            "Im" => "ℑ",
            "aleph" => "ℵ",
            _ => return None,
        })
    }

    fn parse_command(&mut self) -> Result<MathNode, MathError> {
        let mut name = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphabetic() {
                name.push(ch);
                self.position += 1;
            } else {
                break;
            }
        }
        if name.is_empty() {
            let Some(symbol) = self.next() else {
                return Ok(MathNode::Text("\\".to_owned()));
            };
            return Ok(MathNode::Text(symbol.to_string()));
        }
        match name.as_str() {
            "frac" => {
                let numerator = self.parse_group()?;
                let denominator = self.parse_group()?;
                Ok(MathNode::Fraction {
                    numerator: Box::new(numerator),
                    denominator: Box::new(denominator),
                })
            }
            "sqrt" => {
                self.skip_whitespace();
                let degree = if self.peek() == Some('[') {
                    self.next();
                    let value = self.parse_expression(Some(']'))?;
                    if self.next() != Some(']') {
                        return Err(MathError::Latex("missing closing `]`".to_owned()));
                    }
                    Some(Box::new(value))
                } else {
                    None
                };
                let radicand = self.parse_group()?;
                Ok(MathNode::Radical {
                    degree,
                    radicand: Box::new(radicand),
                })
            }
            "begin" => self.parse_matrix_environment(),
            "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" | "textrm" => {
                let raw = self.read_raw_group()?;
                Ok(MathNode::Text(raw))
            }
            "left" => self.parse_left_right(),
            "sum" | "prod" | "int" => {
                let operator = Self::latex_symbol(&name).unwrap_or("∫").to_owned();
                let mut lower = None;
                let mut upper = None;
                loop {
                    self.skip_whitespace();
                    match self.peek() {
                        Some('_') => {
                            self.next();
                            lower = Some(Box::new(self.parse_group()?));
                        }
                        Some('^') => {
                            self.next();
                            upper = Some(Box::new(self.parse_group()?));
                        }
                        _ => break,
                    }
                }
                let body_atom = self.parse_group()?;
                let body = self.parse_scripts(body_atom)?;
                Ok(MathNode::Nary {
                    operator,
                    lower,
                    upper,
                    body: Box::new(body),
                })
            }
            other => {
                let text = Self::latex_symbol(other)
                    .map_or_else(|| format!("\\{other}"), ToOwned::to_owned);
                Ok(MathNode::Text(text))
            }
        }
    }

    fn parse_scripts(&mut self, base: MathNode) -> Result<MathNode, MathError> {
        let mut subscript = None;
        let mut superscript = None;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some('_') => {
                    self.next();
                    subscript = Some(Box::new(self.parse_group()?));
                }
                Some('^') => {
                    self.next();
                    superscript = Some(Box::new(self.parse_group()?));
                }
                _ => break,
            }
        }
        if subscript.is_none() && superscript.is_none() {
            return Ok(base);
        }
        Ok(MathNode::Script {
            base: Box::new(base),
            subscript,
            superscript,
        })
    }
}

/// Parses a LaTeX math subset into the formula layout tree.
///
/// Supported constructs include `\frac`, `\sqrt` (with optional degree),
/// `_`/`^` scripts, `\sum`/`\prod`/`\int` with limits, braces, and a small set
/// of Greek/operator commands. Unsupported commands are preserved as text.
pub fn parse_latex(input: &str) -> Result<MathNode, MathError> {
    let mut parser = LatexParser::new(input);
    let node = parser.parse_expression(None)?;
    parser.skip_whitespace();
    if parser.peek().is_some() {
        return Err(MathError::Latex("unexpected trailing input".to_owned()));
    }
    Ok(node)
}

/// Vertical metrics of a laid-out formula in layout units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathMetrics {
    /// Total advance width.
    pub width: f64,
    /// Height above the baseline.
    pub height: f64,
    /// Depth below the baseline.
    pub depth: f64,
}

impl MathMetrics {
    /// Total height from the highest point to the lowest descender.
    #[must_use]
    pub fn total_height(self) -> f64 {
        self.height + self.depth
    }
}

fn text_advance(ch: char, font_size: f64) -> f64 {
    if ch.is_ascii() {
        font_size * 0.5
    } else {
        font_size
    }
}

fn measure_text_width(text: &str, font_size: f64) -> f64 {
    text.chars().map(|ch| text_advance(ch, font_size)).sum()
}

/// Measures a formula tree with a simplified baseline-relative metric model.
///
/// Non-finite or non-positive `font_size` falls back to `12.0`. The model is
/// deterministic and intended for line-height reservation and layout tests; it
/// does not depend on font tables yet.
#[must_use]
pub fn measure_math(node: &MathNode, font_size: f64) -> MathMetrics {
    let font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        12.0
    };
    let script_size = font_size * 0.7;
    match node {
        MathNode::Row(children) => {
            let mut width = 0.0;
            let mut height = font_size * 0.75;
            let mut depth = font_size * 0.2;
            for child in children {
                let child_metrics = measure_math(child, font_size);
                width += child_metrics.width;
                height = height.max(child_metrics.height);
                depth = depth.max(child_metrics.depth);
            }
            MathMetrics {
                width,
                height,
                depth,
            }
        }
        MathNode::Text(text) => MathMetrics {
            width: measure_text_width(text, font_size),
            height: font_size * 0.75,
            depth: font_size * 0.2,
        },
        MathNode::Fraction {
            numerator,
            denominator,
        } => {
            let numerator_metrics = measure_math(numerator, script_size);
            let denominator_metrics = measure_math(denominator, script_size);
            let gap = font_size * 0.15;
            MathMetrics {
                width: numerator_metrics.width.max(denominator_metrics.width) + font_size * 0.2,
                height: numerator_metrics.total_height() + gap,
                depth: denominator_metrics.total_height(),
            }
        }
        MathNode::Radical { degree, radicand } => {
            let radicand_metrics = measure_math(radicand, font_size);
            let degree_width = degree.as_ref().map_or(0.0, |degree| {
                measure_math(degree, script_size).width + font_size * 0.1
            });
            MathMetrics {
                width: radicand_metrics.width + font_size * 0.6 + degree_width,
                height: radicand_metrics.height + font_size * 0.1,
                depth: radicand_metrics.depth,
            }
        }
        MathNode::Script {
            base,
            subscript,
            superscript,
        } => {
            let base_metrics = measure_math(base, font_size);
            let sub_metrics = subscript
                .as_ref()
                .map(|node| measure_math(node, script_size));
            let sup_metrics = superscript
                .as_ref()
                .map(|node| measure_math(node, script_size));
            let script_width = sub_metrics
                .map(|metrics| metrics.width)
                .unwrap_or(0.0)
                .max(sup_metrics.map(|metrics| metrics.width).unwrap_or(0.0));
            MathMetrics {
                width: base_metrics.width + script_width,
                height: base_metrics.height.max(
                    sup_metrics
                        .map(|metrics| base_metrics.height * 0.4 + metrics.total_height())
                        .unwrap_or(0.0),
                ),
                depth: base_metrics.depth.max(
                    sub_metrics
                        .map(|metrics| base_metrics.depth * 0.4 + metrics.total_height())
                        .unwrap_or(0.0),
                ),
            }
        }
        MathNode::Nary {
            operator,
            lower,
            upper,
            body,
        } => {
            let body_metrics = measure_math(body, font_size);
            let operator_metrics = measure_math(&MathNode::Text(operator.clone()), font_size);
            let lower_metrics = lower.as_ref().map(|node| measure_math(node, script_size));
            let upper_metrics = upper.as_ref().map(|node| measure_math(node, script_size));
            let limit_width = lower_metrics
                .map(|metrics| metrics.width)
                .unwrap_or(0.0)
                .max(upper_metrics.map(|metrics| metrics.width).unwrap_or(0.0));
            let limit_height = upper_metrics
                .map(|metrics| metrics.total_height() + font_size * 0.1)
                .unwrap_or(0.0);
            let limit_depth = lower_metrics
                .map(|metrics| metrics.total_height() + font_size * 0.1)
                .unwrap_or(0.0);
            let operator_width = operator_metrics.width.max(limit_width) + font_size * 0.2;
            MathMetrics {
                width: operator_width + body_metrics.width,
                height: body_metrics
                    .height
                    .max(operator_metrics.height + limit_height),
                depth: body_metrics.depth.max(operator_metrics.depth + limit_depth),
            }
        }
        MathNode::Matrix {
            rows,
            columns,
            cells,
        } => {
            let mut column_widths = vec![0.0_f64; *columns];
            let mut row_heights = vec![0.0_f64; *rows];
            let mut row_depths = vec![0.0_f64; *rows];
            for (index, cell) in cells.iter().enumerate() {
                let row = index / (*columns).max(1);
                let column = index % (*columns).max(1);
                if row >= *rows || column >= *columns {
                    continue;
                }
                let metrics = measure_math(cell, font_size);
                column_widths[column] = column_widths[column].max(metrics.width);
                row_heights[row] = row_heights[row].max(metrics.height);
                row_depths[row] = row_depths[row].max(metrics.depth);
            }
            let column_gap = font_size * 0.6;
            let row_gap = font_size * 0.3;
            let width =
                column_widths.iter().sum::<f64>() + column_gap * columns.saturating_sub(1) as f64;
            let height = row_heights.iter().sum::<f64>() + row_gap * rows.saturating_sub(1) as f64;
            let depth = row_depths.iter().copied().fold(0.0, f64::max);
            MathMetrics {
                width,
                height,
                depth,
            }
        }
        MathNode::Delimiter { content, .. } => {
            let content_metrics = measure_math(content, font_size);
            MathMetrics {
                width: content_metrics.width + font_size * 0.8,
                height: content_metrics.height + font_size * 0.1,
                depth: content_metrics.depth + font_size * 0.05,
            }
        }
        MathNode::Function { name, argument } => {
            let argument_metrics = measure_math(argument, font_size);
            MathMetrics {
                width: measure_text_width(name, font_size)
                    + font_size * 0.2
                    + argument_metrics.width,
                height: argument_metrics.height.max(font_size * 0.75),
                depth: argument_metrics.depth.max(font_size * 0.2),
            }
        }
    }
}

/// Baseline-relative metrics of one inline line box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InlineLineMetrics {
    /// Height above the line baseline.
    pub ascent: f64,
    /// Depth below the line baseline.
    pub descent: f64,
    /// Total line height reserved by the layout.
    pub line_height: f64,
}

/// Reserves inline line height and expands the line box for an inline formula.
///
/// `line_height_multiple` is the normal text line-height multiplier (for
/// example `1.2`). Invalid or non-positive font sizes fall back to `12.0`;
/// invalid or non-positive multipliers fall back to `1.2`. When `formula` is
/// supplied, its ascent/descent are merged into the line box and the total
/// height becomes at least the formula's total height.
#[must_use]
pub fn inline_line_metrics(
    font_size: f64,
    line_height_multiple: f64,
    formula: Option<MathMetrics>,
) -> InlineLineMetrics {
    let font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        12.0
    };
    let multiple = if line_height_multiple.is_finite() && line_height_multiple > 0.0 {
        line_height_multiple
    } else {
        1.2
    };
    let base_ascent = font_size * 0.75;
    let base_descent = font_size * 0.2;
    let normal_line_height = font_size * multiple;
    match formula {
        Some(metrics) => {
            let ascent = base_ascent.max(metrics.height);
            let descent = base_descent.max(metrics.depth);
            let line_height = normal_line_height.max(metrics.total_height());
            InlineLineMetrics {
                ascent,
                descent,
                line_height,
            }
        }
        None => InlineLineMetrics {
            ascent: base_ascent,
            descent: base_descent,
            line_height: normal_line_height,
        },
    }
}

/// One drawing primitive emitted by formula layout.
#[derive(Debug, Clone, PartialEq)]
pub enum FormulaDrawOp {
    /// Draw text with its baseline at `(x, y)`.
    Text {
        /// Baseline x coordinate.
        x: f64,
        /// Baseline y coordinate.
        y: f64,
        /// Text to draw.
        text: String,
        /// Font size in layout units.
        font_size: f64,
    },
    /// Draw a straight line (fraction bar, radical overbar, ...).
    Line {
        /// Start x.
        x0: f64,
        /// Start y.
        y0: f64,
        /// End x.
        x1: f64,
        /// End y.
        y1: f64,
    },
}

/// Laid-out formula box and its drawing primitives.
#[derive(Debug, Clone, PartialEq)]
pub struct FormulaLayout {
    /// Advance width.
    pub width: f64,
    /// Height above the baseline.
    pub height: f64,
    /// Depth below the baseline.
    pub depth: f64,
    /// Primitives in paint order.
    pub ops: Vec<FormulaDrawOp>,
}

fn push_stretchy_delimiter(
    delimiter: &str,
    x: f64,
    baseline: f64,
    height: f64,
    depth: f64,
    font_size: f64,
    ops: &mut Vec<FormulaDrawOp>,
) {
    let width = font_size * 0.4;
    let top = baseline - height;
    let bottom = baseline + depth;
    let middle_x = x + width / 2.0;
    let mut line = |x0: f64, y0: f64, x1: f64, y1: f64| {
        ops.push(FormulaDrawOp::Line { x0, y0, x1, y1 });
    };
    match delimiter {
        "(" => {
            line(x + width, top, middle_x, top + (bottom - top) * 0.12);
            line(middle_x, top + (bottom - top) * 0.12, x, baseline);
            line(x, baseline, middle_x, bottom - (bottom - top) * 0.12);
            line(middle_x, bottom - (bottom - top) * 0.12, x + width, bottom);
        }
        ")" => {
            line(x, top, middle_x, top + (bottom - top) * 0.12);
            line(middle_x, top + (bottom - top) * 0.12, x + width, baseline);
            line(
                x + width,
                baseline,
                middle_x,
                bottom - (bottom - top) * 0.12,
            );
            line(middle_x, bottom - (bottom - top) * 0.12, x, bottom);
        }
        "[" => {
            line(x + width, top, x + width, bottom);
            line(x + width, top, x, top);
            line(x + width, bottom, x, bottom);
        }
        "]" => {
            line(x, top, x, bottom);
            line(x, top, x + width, top);
            line(x, bottom, x + width, bottom);
        }
        "{" => {
            line(x + width, top, middle_x, top + (bottom - top) * 0.08);
            line(middle_x, top + (bottom - top) * 0.08, middle_x, baseline);
            line(middle_x, baseline, x, baseline);
            line(middle_x, baseline, middle_x, bottom - (bottom - top) * 0.08);
            line(middle_x, bottom - (bottom - top) * 0.08, x + width, bottom);
        }
        "}" => {
            line(x, top, middle_x, top + (bottom - top) * 0.08);
            line(middle_x, top + (bottom - top) * 0.08, middle_x, baseline);
            line(middle_x, baseline, x + width, baseline);
            line(middle_x, baseline, middle_x, bottom - (bottom - top) * 0.08);
            line(middle_x, bottom - (bottom - top) * 0.08, x, bottom);
        }
        "|" => {
            line(middle_x, top, middle_x, bottom);
        }
        "‖" => {
            line(x + width * 0.35, top, x + width * 0.35, bottom);
            line(x + width * 0.65, top, x + width * 0.65, bottom);
        }
        "<" => {
            line(x + width, top, x, baseline);
            line(x, baseline, x + width, bottom);
        }
        ">" => {
            line(x, top, x + width, baseline);
            line(x + width, baseline, x, bottom);
        }
        _ => {
            ops.push(FormulaDrawOp::Text {
                x,
                y: baseline,
                text: delimiter.to_owned(),
                font_size,
            });
        }
    }
}

fn layout_node(node: &MathNode, x: f64, y: f64, font_size: f64, ops: &mut Vec<FormulaDrawOp>) {
    let script_size = font_size * 0.7;
    match node {
        MathNode::Row(children) => {
            let mut cursor = x;
            for child in children {
                let metrics = measure_math(child, font_size);
                layout_node(child, cursor, y, font_size, ops);
                cursor += metrics.width;
            }
        }
        MathNode::Text(text) => {
            if !text.is_empty() {
                ops.push(FormulaDrawOp::Text {
                    x,
                    y,
                    text: text.clone(),
                    font_size,
                });
            }
        }
        MathNode::Fraction {
            numerator,
            denominator,
        } => {
            let metrics = measure_math(node, font_size);
            let numerator_metrics = measure_math(numerator, script_size);
            let denominator_metrics = measure_math(denominator, script_size);
            let numerator_x = x + (metrics.width - numerator_metrics.width).max(0.0) / 2.0;
            let denominator_x = x + (metrics.width - denominator_metrics.width).max(0.0) / 2.0;
            layout_node(
                numerator,
                numerator_x,
                y - font_size * 0.85,
                script_size,
                ops,
            );
            layout_node(
                denominator,
                denominator_x,
                y + font_size * 0.65,
                script_size,
                ops,
            );
            let bar_y = y - font_size * 0.25;
            ops.push(FormulaDrawOp::Line {
                x0: x,
                y0: bar_y,
                x1: x + metrics.width,
                y1: bar_y,
            });
        }
        MathNode::Radical { degree, radicand } => {
            let metrics = measure_math(node, font_size);
            let degree_width = degree
                .as_ref()
                .map(|degree| measure_math(degree, script_size).width + font_size * 0.1);
            if let Some(degree) = degree {
                layout_node(degree, x, y - font_size * 0.35, script_size, ops);
            }
            let radicand_x = x + degree_width.unwrap_or(0.0) + font_size * 0.6;
            layout_node(radicand, radicand_x, y, font_size, ops);
            let top = y - metrics.height;
            ops.push(FormulaDrawOp::Line {
                x0: x + degree_width.unwrap_or(0.0),
                y0: top,
                x1: x + metrics.width,
                y1: top,
            });
        }
        MathNode::Script {
            base,
            subscript,
            superscript,
        } => {
            let base_metrics = measure_math(base, font_size);
            layout_node(base, x, y, font_size, ops);
            let script_x = x + base_metrics.width;
            if let Some(subscript) = subscript {
                layout_node(subscript, script_x, y + font_size * 0.35, script_size, ops);
            }
            if let Some(superscript) = superscript {
                layout_node(
                    superscript,
                    script_x,
                    y - font_size * 0.45,
                    script_size,
                    ops,
                );
            }
        }
        MathNode::Nary {
            operator,
            lower,
            upper,
            body,
        } => {
            let operator_metrics = measure_math(&MathNode::Text(operator.clone()), font_size);
            let operator_width = operator_metrics.width.max(
                lower
                    .as_ref()
                    .map(|node| measure_math(node, script_size).width)
                    .unwrap_or(0.0)
                    .max(
                        upper
                            .as_ref()
                            .map(|node| measure_math(node, script_size).width)
                            .unwrap_or(0.0),
                    ),
            ) + font_size * 0.2;
            layout_node(
                &MathNode::Text(operator.clone()),
                x + (operator_width - operator_metrics.width).max(0.0) / 2.0,
                y,
                font_size,
                ops,
            );
            if let Some(lower) = lower {
                let width = measure_math(lower, script_size).width;
                layout_node(
                    lower,
                    x + (operator_width - width).max(0.0) / 2.0,
                    y + font_size * 0.65,
                    script_size,
                    ops,
                );
            }
            if let Some(upper) = upper {
                let width = measure_math(upper, script_size).width;
                layout_node(
                    upper,
                    x + (operator_width - width).max(0.0) / 2.0,
                    y - font_size * 1.05,
                    script_size,
                    ops,
                );
            }
            layout_node(body, x + operator_width, y, font_size, ops);
        }
        MathNode::Matrix {
            rows,
            columns,
            cells,
        } => {
            let column_count = (*columns).max(1);
            let column_gap = font_size * 0.6;
            let row_gap = font_size * 0.3;
            let mut column_widths = vec![0.0_f64; *columns];
            let mut row_heights = vec![0.0_f64; *rows];
            for (index, cell) in cells.iter().enumerate() {
                let row = index / column_count;
                let column = index % column_count;
                if row >= *rows || column >= *columns {
                    continue;
                }
                let metrics = measure_math(cell, font_size);
                column_widths[column] = column_widths[column].max(metrics.width);
                row_heights[row] = row_heights[row].max(metrics.height);
            }
            let mut row_y = y;
            for (row, row_height) in row_heights.iter().enumerate().take(*rows) {
                let mut column_x = x;
                for (column, column_width) in column_widths.iter().enumerate().take(*columns) {
                    let index = row * column_count + column;
                    if let Some(cell) = cells.get(index) {
                        let cell_metrics = measure_math(cell, font_size);
                        let offset_x = (*column_width - cell_metrics.width).max(0.0) / 2.0;
                        layout_node(cell, column_x + offset_x, row_y, font_size, ops);
                    }
                    column_x += *column_width + column_gap;
                }
                row_y += *row_height + row_gap;
            }
        }
        MathNode::Delimiter {
            begin,
            end,
            content,
        } => {
            let metrics = measure_math(node, font_size);
            let content_metrics = measure_math(content, font_size);
            let delimiter_width = font_size * 0.4;
            let stretchy = content_metrics.total_height() > font_size * 1.2;
            if !begin.is_empty() {
                if stretchy {
                    push_stretchy_delimiter(
                        begin,
                        x,
                        y,
                        content_metrics.height + font_size * 0.08,
                        content_metrics.depth + font_size * 0.05,
                        font_size,
                        ops,
                    );
                } else {
                    ops.push(FormulaDrawOp::Text {
                        x,
                        y,
                        text: begin.clone(),
                        font_size,
                    });
                }
            }
            layout_node(content, x + delimiter_width, y, font_size, ops);
            if !end.is_empty() {
                if stretchy {
                    push_stretchy_delimiter(
                        end,
                        x + metrics.width - delimiter_width,
                        y,
                        content_metrics.height + font_size * 0.08,
                        content_metrics.depth + font_size * 0.05,
                        font_size,
                        ops,
                    );
                } else {
                    ops.push(FormulaDrawOp::Text {
                        x: x + metrics.width - delimiter_width,
                        y,
                        text: end.clone(),
                        font_size,
                    });
                }
            }
        }
        MathNode::Function { name, argument } => {
            let name_width = measure_text_width(name, font_size);
            if !name.is_empty() {
                ops.push(FormulaDrawOp::Text {
                    x,
                    y,
                    text: name.clone(),
                    font_size,
                });
            }
            layout_node(
                argument,
                x + name_width + font_size * 0.2,
                y,
                font_size,
                ops,
            );
        }
    }
}

/// Lays out a formula tree into baseline-relative text and line primitives.
///
/// Coordinates use the same top-left layout units as the rest of the crate;
/// callers translate the result into their output space. Invalid font sizes
/// fall back to `12.0`.
#[must_use]
pub fn layout_math(node: &MathNode, x: f64, y: f64, font_size: f64) -> FormulaLayout {
    let font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        12.0
    };
    let x = if x.is_finite() { x } else { 0.0 };
    let y = if y.is_finite() { y } else { 0.0 };
    let metrics = measure_math(node, font_size);
    let mut ops = Vec::new();
    layout_node(node, x, y, font_size, &mut ops);
    FormulaLayout {
        width: metrics.width,
        height: metrics.height,
        depth: metrics.depth,
        ops,
    }
}

/// Alignment of a formula block inside its horizontal box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormulaAlign {
    /// Left aligned.
    Left,
    /// Centered.
    Center,
    /// Right aligned.
    Right,
}

/// Result metrics for a multi-line formula block layout.
#[derive(Debug, Clone, PartialEq)]
pub struct FormulaBlockMetrics {
    /// Maximum node width.
    pub width: f64,
    /// Total vertical height across all lines.
    pub height: f64,
    /// Maximum node depth.
    pub depth: f64,
    /// X position of the first line.
    pub node_x: f64,
    /// X position of the optional formula number.
    pub number_x: Option<f64>,
}

/// Lays out one or more formula nodes as a multi-line block with alignment and
/// an optional right-side formula number.
///
/// Non-finite or non-positive `font_size` falls back to `12.0`; non-finite
/// box positions fall back to `0.0` and non-finite/negative widths to `0.0`.
/// When a number is present it reserves approximate width
/// `chars * font_size * 0.5 + font_size` from the right edge.
#[must_use]
pub fn layout_formula_block(
    nodes: &[MathNode],
    box_x: f64,
    box_y: f64,
    box_width: f64,
    font_size: f64,
    align: FormulaAlign,
    number: Option<&str>,
) -> (FormulaBlockMetrics, Vec<FormulaDrawOp>) {
    let font_size = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        12.0
    };
    let box_x = if box_x.is_finite() { box_x } else { 0.0 };
    let box_y = if box_y.is_finite() { box_y } else { 0.0 };
    let box_width = if box_width.is_finite() {
        box_width.max(0.0)
    } else {
        0.0
    };
    let number_text = number.map(str::trim).filter(|number| !number.is_empty());
    let number_width = number_text
        .map(|text| text.chars().count() as f64 * font_size * 0.5)
        .unwrap_or(0.0);
    let gap = if number_text.is_some() {
        font_size
    } else {
        0.0
    };
    let available = (box_width - number_width - gap).max(0.0);
    let mut ops = Vec::new();
    let mut cursor_y = box_y;
    let mut max_width = 0.0_f64;
    let mut max_depth = 0.0_f64;
    let mut first_x = box_x;
    for (line_index, node) in nodes.iter().enumerate() {
        let metrics = measure_math(node, font_size);
        let line_x = match align {
            FormulaAlign::Left => box_x,
            FormulaAlign::Center => box_x + (available - metrics.width).max(0.0) / 2.0,
            FormulaAlign::Right => box_x + (available - metrics.width).max(0.0),
        };
        if line_index == 0 {
            first_x = line_x;
        }
        let layout = layout_math(node, line_x, cursor_y, font_size);
        ops.extend(layout.ops);
        max_width = max_width.max(metrics.width);
        max_depth = max_depth.max(metrics.depth);
        cursor_y += metrics.total_height();
        if line_index + 1 < nodes.len() {
            cursor_y += font_size * 0.5;
        }
    }
    let height = cursor_y - box_y;
    let number_x = number_text.map(|text| {
        let x = box_x + box_width - number_width;
        ops.push(FormulaDrawOp::Text {
            x,
            y: box_y + height / 2.0 + font_size * 0.35,
            text: text.to_owned(),
            font_size,
        });
        x
    });
    (
        FormulaBlockMetrics {
            width: max_width,
            height,
            depth: max_depth,
            node_x: first_x,
            number_x,
        },
        ops,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fraction_text_and_superscript_tree() {
        let xml = r#"<?xml version="1.0"?><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f><m:r><m:t>+</m:t></m:r><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath>"#;
        let tree = parse_omml(xml).expect("parse omml");
        let MathNode::Row(nodes) = tree else {
            panic!("expected row");
        };
        assert_eq!(nodes.len(), 3);
        assert_eq!(
            nodes[0],
            MathNode::Fraction {
                numerator: Box::new(MathNode::Text("a".to_owned())),
                denominator: Box::new(MathNode::Text("b".to_owned())),
            }
        );
        assert_eq!(nodes[1], MathNode::Text("+".to_owned()));
        assert_eq!(
            nodes[2],
            MathNode::Script {
                base: Box::new(MathNode::Text("x".to_owned())),
                subscript: None,
                superscript: Some(Box::new(MathNode::Text("2".to_owned()))),
            }
        );
    }

    #[test]
    fn parses_radical_nary_matrix_and_delimiter_nodes() {
        let xml = r#"<?xml version="1.0"?><m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:oMath><m:rad><m:deg><m:r><m:t>3</m:t></m:r></m:deg><m:e><m:r><m:t>x</m:t></m:r></m:e></m:rad><m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub><m:r><m:t>i=1</m:t></m:r></m:sub><m:sup><m:r><m:t>n</m:t></m:r></m:sup><m:e><m:r><m:t>a</m:t></m:r></m:e></m:nary><m:m><m:mr><m:e><m:r><m:t>1</m:t></m:r></m:e><m:e><m:r><m:t>2</m:t></m:r></m:e></m:mr><m:mr><m:e><m:r><m:t>3</m:t></m:r></m:e><m:e><m:r><m:t>4</m:t></m:r></m:e></m:mr></m:m><m:d><m:dPr><m:begChr m:val="["/><m:endChr m:val="]"/></m:dPr><m:e><m:r><m:t>y</m:t></m:r></m:e></m:d></m:oMath></m:oMathPara>"#;
        let tree = parse_omml(xml).expect("parse omml");
        let MathNode::Row(nodes) = tree else {
            panic!("expected row");
        };
        assert_eq!(nodes.len(), 4);
        assert!(matches!(
            &nodes[0],
            MathNode::Radical { degree: Some(degree), .. } if **degree == MathNode::Text("3".to_owned())
        ));
        assert!(matches!(
            &nodes[1],
            MathNode::Nary { operator, lower: Some(_), upper: Some(_), .. } if operator == "∑"
        ));
        assert_eq!(
            nodes[2],
            MathNode::Matrix {
                rows: 2,
                columns: 2,
                cells: vec![
                    MathNode::Text("1".to_owned()),
                    MathNode::Text("2".to_owned()),
                    MathNode::Text("3".to_owned()),
                    MathNode::Text("4".to_owned()),
                ],
            }
        );
        assert_eq!(
            nodes[3],
            MathNode::Delimiter {
                begin: "[".to_owned(),
                end: "]".to_owned(),
                content: Box::new(MathNode::Text("y".to_owned())),
            }
        );
    }

    #[test]
    fn centers_matrix_cells_in_columns_and_rows() {
        let matrix = MathNode::Matrix {
            rows: 2,
            columns: 2,
            cells: vec![
                MathNode::Text("a".to_owned()),
                MathNode::Text("bb".to_owned()),
                MathNode::Text("ccc".to_owned()),
                MathNode::Text("d".to_owned()),
            ],
        };
        let font_size = 12.0;
        let layout = layout_math(&matrix, 100.0, 200.0, font_size);
        let text_ops: Vec<(f64, f64, String)> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                FormulaDrawOp::Text { x, y, text, .. } => Some((*x, *y, text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(text_ops.len(), 4);
        // Column widths: 'a'=6, 'bb'=12, 'ccc'=18, 'd'=6; gap=7.2
        let row0_y = text_ops[0].1;
        assert_eq!(row0_y, text_ops[1].1);
        let row1_y = text_ops[2].1;
        assert!(row1_y > row0_y);
        // Column 0 centers 'a' and 'ccc' on the same column axis:
        let a_center = text_ops[0].0 + 6.0 / 2.0;
        let ccc_center = text_ops[2].0 + 18.0 / 2.0;
        assert!((a_center - ccc_center).abs() < 1e-6);
        // Column 1 centers 'bb' and 'd' on the same column axis:
        let bb_center = text_ops[1].0 + 12.0 / 2.0;
        let d_center = text_ops[3].0 + 6.0 / 2.0;
        assert!((bb_center - d_center).abs() < 1e-6);
    }

    #[test]
    fn parses_left_right_delimiters_and_text_groups() {
        let node = parse_latex("\\left( x + 1 \\right)").expect("left right");
        let MathNode::Delimiter { begin, end, .. } = node else {
            panic!("expected delimiter");
        };
        assert_eq!(begin, "(");
        assert_eq!(end, ")");
        let text = parse_latex("\\text{km/h}").expect("text group");
        assert_eq!(text, MathNode::Text("km/h".to_owned()));
        let nested = parse_latex("\\left[ \\left( a \\right) \\right]").expect("nested left right");
        let MathNode::Delimiter {
            begin,
            end,
            content,
        } = nested
        else {
            panic!("expected nested delimiter");
        };
        assert_eq!(begin, "[");
        assert_eq!(end, "]");
        assert!(matches!(*content, MathNode::Delimiter { .. }));
        assert!(parse_latex("\\left( x").is_err());
        let named = parse_latex("\\left\\langle a \\right\\rangle").expect("named delimiters");
        let MathNode::Delimiter { begin, end, .. } = named else {
            panic!("expected named delimiter");
        };
        assert_eq!(begin, "⟨");
        assert_eq!(end, "⟩");
        let floor = parse_latex("\\left\\lfloor x \\right\\rfloor").expect("floor delimiters");
        let MathNode::Delimiter { begin, end, .. } = floor else {
            panic!("expected floor delimiter");
        };
        assert_eq!(begin, "⌊");
        assert_eq!(end, "⌋");
    }

    #[test]
    fn parses_extended_math_symbols() {
        assert_eq!(super::latex_symbol("leq"), Some("≤"));
        assert_eq!(super::latex_symbol("infty"), Some("∞"));
        assert_eq!(super::latex_symbol("rightarrow"), Some("→"));
        assert_eq!(super::latex_symbol("unknown"), None);
        let node = parse_latex("\\alpha \\leq \\beta \\infty").expect("extended formula");
        let MathNode::Row(children) = node else {
            panic!("expected row");
        };
        let texts: Vec<&str> = children
            .iter()
            .map(|child| match child {
                MathNode::Text(text) => text.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(texts, ["α", "≤", "β", "∞"]);
    }

    #[test]
    fn parses_latex_fraction_and_script_tree() {
        let tree = parse_latex(r"\frac{a+b}{c^2}").expect("parse latex fraction");
        let MathNode::Fraction {
            numerator,
            denominator,
        } = tree
        else {
            panic!("expected fraction");
        };
        assert!(matches!(*numerator, MathNode::Row(_)));
        assert_eq!(
            *denominator,
            MathNode::Script {
                base: Box::new(MathNode::Text("c".to_owned())),
                subscript: None,
                superscript: Some(Box::new(MathNode::Text("2".to_owned()))),
            }
        );
    }

    #[test]
    fn parses_latex_radical_and_nary_limits() {
        let radical = parse_latex(r"\sqrt[3]{x}").expect("parse latex radical");
        assert_eq!(
            radical,
            MathNode::Radical {
                degree: Some(Box::new(MathNode::Text("3".to_owned()))),
                radicand: Box::new(MathNode::Text("x".to_owned())),
            }
        );
        let sum = parse_latex(r"\sum_{i=1}^{n} a_i").expect("parse latex sum");
        let MathNode::Nary {
            operator,
            lower,
            upper,
            body,
        } = sum
        else {
            panic!("expected nary");
        };
        assert_eq!(operator, "∑");
        assert!(lower.is_some());
        assert_eq!(*upper.unwrap(), MathNode::Text("n".to_owned()));
        assert_eq!(
            *body,
            MathNode::Script {
                base: Box::new(MathNode::Text("a".to_owned())),
                subscript: Some(Box::new(MathNode::Text("i".to_owned()))),
                superscript: None,
            }
        );
    }

    #[test]
    fn parses_latex_combined_sub_superscript_and_rejects_trailing_brace() {
        let node = parse_latex("x_1^2").expect("parse scripts");
        assert_eq!(
            node,
            MathNode::Script {
                base: Box::new(MathNode::Text("x".to_owned())),
                subscript: Some(Box::new(MathNode::Text("1".to_owned()))),
                superscript: Some(Box::new(MathNode::Text("2".to_owned()))),
            }
        );
        assert!(matches!(
            parse_latex(r"\frac{a}{b}}"),
            Err(MathError::Latex(_))
        ));
    }

    #[test]
    fn parses_latex_matrix_and_parenthesized_matrix() {
        let matrix =
            parse_latex(r"\begin{matrix} 1 & 2 \\ 3 & 4 \end{matrix}").expect("parse latex matrix");
        assert_eq!(
            matrix,
            MathNode::Matrix {
                rows: 2,
                columns: 2,
                cells: vec![
                    MathNode::Text("1".to_owned()),
                    MathNode::Text("2".to_owned()),
                    MathNode::Text("3".to_owned()),
                    MathNode::Text("4".to_owned()),
                ],
            }
        );
        let pmatrix =
            parse_latex(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}").expect("parse pmatrix");
        assert_eq!(
            pmatrix,
            MathNode::Delimiter {
                begin: "(".to_owned(),
                end: ")".to_owned(),
                content: Box::new(MathNode::Matrix {
                    rows: 2,
                    columns: 2,
                    cells: vec![
                        MathNode::Text("a".to_owned()),
                        MathNode::Text("b".to_owned()),
                        MathNode::Text("c".to_owned()),
                        MathNode::Text("d".to_owned()),
                    ],
                }),
            }
        );
    }

    #[test]
    fn rejects_unsupported_or_unterminated_latex_environment() {
        assert!(matches!(
            parse_latex(r"\begin{tikzpicture} a \end{tikzpicture}"),
            Err(MathError::Latex(_))
        ));
        assert!(matches!(
            parse_latex(r"\begin{matrix} a & b"),
            Err(MathError::Latex(_))
        ));
    }

    #[test]
    fn measures_fraction_script_and_delimiter_metrics() {
        let fraction = parse_latex(r"\frac{a}{b}").expect("frac");
        let metrics = measure_math(&fraction, 10.0);
        assert!(metrics.width > 0.0);
        assert!(metrics.height > 7.5);
        assert!(metrics.depth > 6.0);
        let script = parse_latex("x^2_1").expect("script");
        let script_metrics = measure_math(&script, 10.0);
        assert!(script_metrics.height > 7.5);
        assert!(script_metrics.depth > 2.0);
        let delimiter = parse_latex(r"\begin{pmatrix} a \end{pmatrix}").expect("pmatrix");
        let delimiter_metrics = measure_math(&delimiter, 10.0);
        assert!(delimiter_metrics.width > 8.0);
        assert!(delimiter_metrics.height > 7.5);
    }

    #[test]
    fn measures_matrix_rows_columns_and_invalid_font_size_fallback() {
        let matrix = parse_latex(r"\begin{matrix} a & b \\ c & d \end{matrix}").expect("matrix");
        let metrics = measure_math(&matrix, 10.0);
        let cell = measure_math(&MathNode::Text("a".to_owned()), 10.0);
        assert!(metrics.width > cell.width * 3.0);
        assert!(metrics.height > cell.height * 2.0);
        assert_eq!(
            measure_math(&MathNode::Text("a".to_owned()), f64::NAN),
            measure_math(&MathNode::Text("a".to_owned()), 12.0)
        );
    }

    #[test]
    fn inline_formula_expands_line_box_and_baseline_metrics() {
        let normal = inline_line_metrics(10.0, 1.2, None);
        assert!((normal.ascent - 7.5).abs() < 1e-9);
        assert!((normal.descent - 2.0).abs() < 1e-9);
        assert!((normal.line_height - 12.0).abs() < 1e-9);
        let fraction = parse_latex(r"\frac{a}{b}").expect("frac");
        let formula = measure_math(&fraction, 10.0);
        let expanded = inline_line_metrics(10.0, 1.2, Some(formula));
        assert!(expanded.ascent >= formula.height);
        assert!(expanded.descent >= formula.depth);
        assert!(expanded.line_height >= formula.total_height());
        assert!(expanded.line_height > normal.line_height);
    }

    #[test]
    fn inline_line_metrics_fall_back_for_invalid_inputs() {
        let invalid = inline_line_metrics(f64::NAN, -1.0, None);
        let fallback = inline_line_metrics(12.0, 1.2, None);
        assert_eq!(invalid, fallback);
    }

    #[test]
    fn layouts_fraction_into_text_and_bar_primitives() {
        let fraction = parse_latex(r"\frac{a}{b}").expect("frac");
        let layout = layout_math(&fraction, 10.0, 20.0, 12.0);
        assert!(layout.width > 0.0);
        let texts: Vec<&str> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                FormulaDrawOp::Text { text, .. } => Some(text.as_str()),
                FormulaDrawOp::Line { .. } => None,
            })
            .collect();
        assert_eq!(texts, vec!["a", "b"]);
        let bars: Vec<&FormulaDrawOp> = layout
            .ops
            .iter()
            .filter(|op| matches!(op, FormulaDrawOp::Line { .. }))
            .collect();
        assert_eq!(bars.len(), 1);
        let FormulaDrawOp::Line { x0, x1, .. } = bars[0] else {
            unreachable!()
        };
        assert!((*x0 - 10.0).abs() < 1e-9);
        assert!(*x1 > *x0);
    }

    #[test]
    fn layouts_scripts_matrices_and_invalid_coordinates() {
        let script = parse_latex("x_1^2").expect("script");
        let layout = layout_math(&script, 0.0, 10.0, 10.0);
        let text_ops: Vec<(String, f64, f64)> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                FormulaDrawOp::Text {
                    text,
                    x,
                    y,
                    font_size,
                } => Some((text.clone(), *x, *y + *font_size)),
                FormulaDrawOp::Line { .. } => None,
            })
            .collect();
        assert_eq!(text_ops.len(), 3);
        assert_eq!(text_ops[0].0, "x");
        assert!(text_ops.iter().any(|(text, _, _)| text == "1"));
        assert!(text_ops.iter().any(|(text, _, _)| text == "2"));
        let matrix = parse_latex(r"\begin{matrix} a & b \\ c & d \end{matrix}").expect("matrix");
        let matrix_layout = layout_math(&matrix, f64::NAN, f64::NAN, f64::NAN);
        assert_eq!(matrix_layout.ops.len(), 4);
        assert!(matrix_layout.width > 0.0);
        let fallback = measure_math(&matrix, 12.0);
        assert!((matrix_layout.width - fallback.width).abs() < 1e-9);
    }

    #[test]
    fn layouts_formula_block_alignment_numbering_and_multiline() {
        let node = parse_latex(r"\frac{a}{b}").expect("fraction");
        let (left, left_ops) = layout_formula_block(
            std::slice::from_ref(&node),
            10.0,
            20.0,
            400.0,
            12.0,
            FormulaAlign::Left,
            None,
        );
        assert_eq!(left.node_x, 10.0);
        assert_eq!(left.number_x, None);
        let (center, _) = layout_formula_block(
            std::slice::from_ref(&node),
            0.0,
            0.0,
            400.0,
            12.0,
            FormulaAlign::Center,
            Some("(1)"),
        );
        assert!(center.node_x > 0.0);
        assert!(center.number_x.expect("number x") > 300.0);
        assert!(
            left_ops
                .iter()
                .any(|op| matches!(op, FormulaDrawOp::Text { text, .. } if text == "a"))
        );
        let (_, numbered_ops) = layout_formula_block(
            std::slice::from_ref(&node),
            0.0,
            0.0,
            400.0,
            12.0,
            FormulaAlign::Right,
            Some("(1)"),
        );
        assert!(
            numbered_ops
                .iter()
                .any(|op| matches!(op, FormulaDrawOp::Text { text, .. } if text == "(1)"))
        );
        let multiple = vec![node.clone(), node];
        let (multi, multi_ops) =
            layout_formula_block(&multiple, 0.0, 0.0, 400.0, 12.0, FormulaAlign::Center, None);
        assert!(multi.height > left.height);
        assert!(multi_ops.len() > left_ops.len());
        let (fallback, _) = layout_formula_block(
            &multiple[..1],
            f64::NAN,
            f64::NAN,
            f64::NAN,
            f64::NAN,
            FormulaAlign::Left,
            None,
        );
        assert!(fallback.height > 0.0);
    }

    #[test]
    fn stretches_tall_delimiters_into_vector_lines() {
        let tall = parse_latex(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}").expect("pmatrix");
        let layout = layout_math(&tall, 0.0, 0.0, 12.0);
        assert!(
            layout
                .ops
                .iter()
                .any(|op| matches!(op, FormulaDrawOp::Line { .. }))
        );
        let short = parse_latex(r"\begin{pmatrix} a \end{pmatrix}").expect("short pmatrix");
        let short_layout = layout_math(&short, 0.0, 0.0, 12.0);
        assert!(
            short_layout
                .ops
                .iter()
                .any(|op| matches!(op, FormulaDrawOp::Text { text, .. } if text == "("))
        );
    }
}

/// One inline `$...$` formula occurrence in a text line.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineFormulaRun {
    /// Byte offset of the opening `$`.
    pub start: usize,
    /// Byte offset just past the closing `$`.
    pub end: usize,
    /// Formula source between the delimiters.
    pub expression: String,
    /// Parsed formula tree.
    pub node: MathNode,
}

/// Parses inline `$...$` formula runs from a text line.
///
/// Display `$$...$$` sequences are skipped. Unclosed formulas and formula
/// parse errors are reported as [`MathError::Latex`].
pub fn parse_inline_formula_runs(text: &str) -> Result<Vec<InlineFormulaRun>, MathError> {
    let mut runs = Vec::new();
    let mut position = 0usize;
    while let Some(relative) = text[position..].find('$') {
        let start = position + relative;
        if text[start..].starts_with("$$") {
            position = start + 2;
            continue;
        }
        let Some(relative_end) = text[start + 1..].find('$') else {
            return Err(MathError::Latex("unclosed inline formula".to_owned()));
        };
        let end = start + 1 + relative_end + 1;
        let expression = &text[start + 1..end - 1];
        runs.push(InlineFormulaRun {
            start,
            end,
            expression: expression.to_owned(),
            node: parse_latex(expression)?,
        });
        position = end;
    }
    Ok(runs)
}

/// Computes the line box needed by a text line containing inline formulas.
///
/// Plain text yields normal [`inline_line_metrics`]; all parsed formula
/// metrics are merged by taking the maximum ascent, descent, and height.
pub fn inline_formula_line_metrics(
    text: &str,
    font_size: f64,
    line_height_multiple: f64,
) -> Result<InlineLineMetrics, MathError> {
    let runs = parse_inline_formula_runs(text)?;
    let mut metrics = inline_line_metrics(font_size, line_height_multiple, None);
    for run in &runs {
        let measured = measure_math(&run.node, font_size);
        let formula_metrics = inline_line_metrics(font_size, line_height_multiple, Some(measured));
        metrics.ascent = metrics.ascent.max(formula_metrics.ascent);
        metrics.descent = metrics.descent.max(formula_metrics.descent);
        metrics.line_height = metrics.line_height.max(formula_metrics.line_height);
    }
    Ok(metrics)
}

#[cfg(test)]
mod inline_tests {
    use super::*;

    #[test]
    fn parses_inline_formula_runs_and_expands_line_box() {
        let text = "前文 $\\frac{a}{b}$ 后文";
        let runs = parse_inline_formula_runs(text).expect("parse inline runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].expression, "\\frac{a}{b}");
        assert!(runs[0].node == parse_latex("\\frac{a}{b}").expect("formula"));
        let base = inline_line_metrics(12.0, 1.2, None);
        let expanded = inline_formula_line_metrics(text, 12.0, 1.2).expect("metrics");
        assert!(expanded.line_height >= base.line_height);
        assert!(expanded.ascent >= base.ascent);
        assert!(
            parse_inline_formula_runs("plain text")
                .expect("plain")
                .is_empty()
        );
        assert!(parse_inline_formula_runs("$\\frac{a}{b}$").is_ok());
        assert!(
            parse_inline_formula_runs("$$a^2$$")
                .expect("display skipped")
                .is_empty()
        );
        assert!(parse_inline_formula_runs("$unterminated").is_err());
    }
}

#[cfg(test)]
mod math_helper_tests {
    use super::*;

    #[test]
    fn parses_latex_scripts_and_sum() {
        // Subscript + superscript on a base (sub-first or sup-first order).
        let node = parse_latex("x_1^2").expect("parse scripts");
        assert_eq!(
            node,
            MathNode::Script {
                base: Box::new(MathNode::Text("x".to_owned())),
                subscript: Some(Box::new(MathNode::Text("1".to_owned()))),
                superscript: Some(Box::new(MathNode::Text("2".to_owned()))),
            }
        );
        // Sum with upper and lower limits; body carries the rest.
        let node = parse_latex(r"\sum_{i=1}^{n} a").expect("parse sum");
        let MathNode::Nary {
            operator,
            lower,
            upper,
            body,
        } = node
        else {
            panic!("expected nary");
        };
        assert_eq!(operator, "∑");
        // The group `{i=1}` is parsed as a row of text atoms, not a single
        // text node (observed behavior of the LaTeX parser).
        assert!(matches!(&*lower.unwrap(), MathNode::Row(_)));
        assert_eq!(*upper.unwrap(), MathNode::Text("n".to_owned()));
        assert_eq!(*body, MathNode::Text("a".to_owned()));
        // Integral body.
        let node = parse_latex(r"\int x").expect("parse int");
        let MathNode::Nary { operator, .. } = node else {
            panic!("expected nary");
        };
        assert_eq!(operator, "∫");
    }

    #[test]
    fn latex_symbol_maps_common_greek_and_operators() {
        assert_eq!(latex_symbol("alpha"), Some("α"));
        assert_eq!(latex_symbol("beta"), Some("β"));
        assert_eq!(latex_symbol("sum"), Some("∑"));
        assert_eq!(latex_symbol("infty"), Some("∞"));
        assert!(latex_symbol("nope").is_none());
    }

    #[test]
    fn measure_math_falls_back_for_bad_font_size() {
        let node = parse_latex("ab").expect("parse");
        // Non-positive size falls back to 12.0.
        let metrics = measure_math(&node, 0.0);
        assert!(metrics.width > 0.0);
        let normal = measure_math(&node, 24.0);
        assert!(normal.width > metrics.width);
        // total_height sums height and depth.
        assert!((metrics.total_height() - (metrics.height + metrics.depth)).abs() < 1e-9);
    }

    #[test]
    fn measure_math_covers_fraction_radical_script_matrix() {
        // Fraction widens the layout and adds vertical extent.
        let fraction = parse_latex(r"rac{a}{b}").expect("frac");
        let metrics = measure_math(&fraction, 12.0);
        assert!(metrics.width > 0.0 && metrics.height >= 0.0 && metrics.depth >= 0.0);
        // Radical with a degree.
        let radical = parse_latex(r"\sqrt[3]{x}").expect("rad");
        assert!(measure_math(&radical, 12.0).width > 0.0);
        // Matrix occupies grid width.
        let matrix = parse_latex(r"egin{matrix} a & b \ c & d \end{matrix}").expect("matrix");
        assert!(measure_math(&matrix, 12.0).width > 0.0);
    }

    #[test]
    fn parse_latex_handles_delimiters_and_functions() {
        // Braces delimit a row.
        let node = parse_latex(r"{x + y}").expect("group");
        assert!(matches!(node, MathNode::Row(_)));
    }
}
