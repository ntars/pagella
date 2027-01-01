//! Excel formula evaluation (W-01, expanded in 第 49、61、64、66 轮).
//!
//! Supports numbers (including scientific notation such as `1E3` and
//! `1.5E-2`), strings, booleans, cell references (including absolute `$A$1`),
//! ranges (`A1:B3`), cross-sheet references (`Sheet2!A1`, `'Sheet name'!A1`
//! and sheet-qualified ranges with workbook-wide cycle detection),
//! arithmetic/comparison/`&`, parentheses, error values (`#DIV/0!`,
//! `#VALUE!`, `#N/A`, `#NUM!`, `#REF!`, `#NAME?`), wildcard criteria
//! (`*`, `?`, `~` escape, case-insensitive), and functions: SUM, AVERAGE,
//! COUNT, MAX, MIN, ROUND, IF, IFS, IFERROR, ABS, INT, MOD, ROUNDUP,
//! ROUNDDOWN, TRUNC, SIGN, SQRT, POWER, EXP, LN, LOG10, PI, SIN, COS, TAN,
//! DEGREES, RADIANS, AND, OR, NOT, MEDIAN, PRODUCT, FLOOR, CEILING, COUNTIF,
//! COUNTIFS, SUMIF, SUMIFS, AVERAGEIF, AVERAGEIFS, LARGE, SMALL, INDEX,
//! MATCH, VLOOKUP, XLOOKUP, SUMPRODUCT, LEFT, RIGHT, MID, LEN, DATE, YEAR,
//! MONTH, DAY, TEXT, COUNTBLANK, COUNTA, TRIM, UPPER, LOWER, CONCAT,
//! TEXTJOIN, SUBSTITUTE, FIND, SEARCH. 第 64 轮 adds array constants
//! (`{1,2;3,4}`), 3D sheet ranges (`Sheet1:Sheet3!A1`), external workbook
//! references, and the 1904 date system. 第 66 轮 adds whole-column/row
//! references (`A:A`, `1:1`), time/scientific `TEXT`, cached external-link
//! values, and top-level array evaluation for multi-cell array formulas.

#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Formula evaluation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormulaError {
    /// Parse failure.
    Parse(String),
    /// Circular reference detected.
    Circular,
    /// Unknown function or reference.
    Unknown(String),
}

impl std::fmt::Display for FormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(message) => write!(f, "formula parse error: {message}"),
            Self::Circular => f.write_str("formula circular reference"),
            Self::Unknown(message) => write!(f, "formula unknown: {message}"),
        }
    }
}

impl std::error::Error for FormulaError {}

/// Cell coordinate (row, col), zero-based.
pub type CellPos = (usize, usize);

/// Formula context: cell values + formulas allow recursive evaluation.
pub struct Context<'a> {
    /// Raw cell values (numbers as strings, text as-is).
    pub values: &'a BTreeMap<CellPos, String>,
    /// Formula text by cell.
    pub formulas: &'a BTreeMap<CellPos, String>,
    /// Workbook sheets keyed by upper-cased sheet name, for cross-sheet refs.
    pub sheets: Option<&'a BTreeMap<String, SheetData>>,
    /// Workbook sheet order (upper-cased names) for 3D ranges.
    pub sheet_order: Option<&'a [String]>,
    /// Name of the current sheet (matched case-insensitively), when known.
    pub sheet: Option<&'a str>,
    /// Whether the workbook uses the 1904 date system.
    pub date_1904: bool,
}

/// Raw cell values and formula texts for one sheet, used by cross-sheet
/// formula evaluation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetData {
    /// Raw cell values (numbers as strings, text as-is).
    pub values: BTreeMap<CellPos, String>,
    /// Formula text by cell.
    pub formulas: BTreeMap<CellPos, String>,
}

/// Excel-style error value written into evaluated cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcelError {
    /// `#DIV/0!`
    DivisionByZero,
    /// `#VALUE!`
    Value,
    /// `#REF!`
    Ref,
    /// `#NAME?`
    Name,
    /// `#NUM!`
    Num,
    /// `#N/A`
    NotAvailable,
    /// `#SPILL!`
    Spill,
    /// `#CALC!`
    Calc,
}

impl ExcelError {
    /// Canonical Excel error text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DivisionByZero => "#DIV/0!",
            Self::Value => "#VALUE!",
            Self::Ref => "#REF!",
            Self::Name => "#NAME?",
            Self::Num => "#NUM!",
            Self::NotAvailable => "#N/A",
            Self::Spill => "#SPILL!",
            Self::Calc => "#CALC!",
        }
    }
}

/// Formula value: number, text, boolean, or Excel error value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Numeric value.
    Number(f64),
    /// Text value.
    Text(String),
    /// Boolean value.
    Bool(bool),
    /// Excel error value.
    Error(ExcelError),
}

impl Value {
    fn finite(value: f64) -> Self {
        if value.is_finite() {
            Self::Number(value)
        } else {
            Self::Error(ExcelError::Num)
        }
    }

    /// Formats the value as the string written into a cell.
    #[must_use]
    pub fn to_cell_string(&self) -> String {
        match self {
            Self::Number(value) => format!("{value}"),
            Self::Text(text) => text.clone(),
            Self::Bool(value) => {
                if *value {
                    "TRUE".to_owned()
                } else {
                    "FALSE".to_owned()
                }
            }
            Self::Error(error) => error.as_str().to_owned(),
        }
    }

    fn truthy(&self) -> Result<bool, ExcelError> {
        match self {
            Self::Error(error) => Err(*error),
            Self::Bool(value) => Ok(*value),
            Self::Number(value) => Ok(*value != 0.0),
            Self::Text(text) => {
                let trimmed = text.trim();
                Ok(!trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false"))
            }
        }
    }

    fn to_number(&self) -> Result<f64, ExcelError> {
        match self {
            Self::Error(error) => Err(*error),
            Self::Number(value) => Ok(*value),
            Self::Bool(value) => Ok(if *value { 1.0 } else { 0.0 }),
            Self::Text(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    Ok(0.0)
                } else {
                    trimmed.parse::<f64>().map_err(|_| ExcelError::Value)
                }
            }
        }
    }

    fn to_text(&self) -> Result<String, ExcelError> {
        match self {
            Self::Error(error) => Err(*error),
            _ => Ok(self.to_cell_string()),
        }
    }
}

fn parse_pos(text: &str) -> Option<CellPos> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    if chars.get(index) == Some(&'$') {
        index += 1;
    }
    let letters_start = index;
    while index < chars.len() && chars[index].is_ascii_alphabetic() {
        index += 1;
    }
    if index == letters_start {
        return None;
    }
    let letters_end = index;
    if chars.get(index) == Some(&'$') {
        index += 1;
    }
    let digits_start = index;
    while index < chars.len() && chars[index].is_ascii_digit() {
        index += 1;
    }
    if index == digits_start || index != chars.len() {
        return None;
    }
    let mut col = 0usize;
    for ch in &chars[letters_start..letters_end] {
        col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row: usize = chars[digits_start..index]
        .iter()
        .collect::<String>()
        .parse()
        .ok()?;
    Some((row.saturating_sub(1), col.saturating_sub(1)))
}

fn parse_cell_position(text: &str) -> Result<CellPos, FormulaError> {
    parse_pos(text).ok_or_else(|| FormulaError::Unknown(text.to_owned()))
}

/// Token of the formula language.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Ident(String),
    Sheet(String),
    External(String),
    Op(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Semicolon,
    Colon,
    Bang,
}

fn tokenize(text: &str) -> Result<Vec<Token>, FormulaError> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '"' {
            i += 1;
            let mut text = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        text.push('"');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    text.push(chars[i]);
                    i += 1;
                }
            }
            if !closed {
                return Err(FormulaError::Parse(
                    "unterminated string literal".to_owned(),
                ));
            }
            out.push(Token::Text(text));
            continue;
        }
        if ch == '\'' {
            i += 1;
            let mut name = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        name.push('\'');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    name.push(chars[i]);
                    i += 1;
                }
            }
            if !closed {
                return Err(FormulaError::Parse("unterminated sheet name".to_owned()));
            }
            out.push(Token::Sheet(name));
            continue;
        }
        if ch == '[' {
            i += 1;
            let mut name = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == ']' {
                    i += 1;
                    closed = true;
                    break;
                }
                name.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(FormulaError::Parse(
                    "unterminated external reference".to_owned(),
                ));
            }
            out.push(Token::External(name));
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                let digits_start = j;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                if j > digits_start {
                    i = j;
                }
            }
            let value: f64 = chars[start..i]
                .iter()
                .collect::<String>()
                .parse()
                .map_err(|_| FormulaError::Parse("bad number".to_owned()))?;
            out.push(Token::Number(value));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            out.push(Token::Ident(ident.to_ascii_uppercase()));
            continue;
        }
        match ch {
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            '{' => {
                out.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Token::RBrace);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            ';' => {
                out.push(Token::Semicolon);
                i += 1;
            }
            ':' => {
                out.push(Token::Colon);
                i += 1;
            }
            '!' => {
                out.push(Token::Bang);
                i += 1;
            }
            '+' | '-' | '*' | '/' | '^' | '&' => {
                out.push(Token::Op(ch.to_string()));
                i += 1;
            }
            '<' | '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    out.push(Token::Op(format!("{ch}=")));
                    i += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '>' && ch == '<' {
                    out.push(Token::Op("<>".to_owned()));
                    i += 2;
                } else {
                    out.push(Token::Op(ch.to_string()));
                    i += 1;
                }
            }
            '=' => {
                out.push(Token::Op("=".to_owned()));
                i += 1;
            }
            other => {
                return Err(FormulaError::Parse(format!("unexpected char {other}")));
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Arg {
    Value(Value),
    Range {
        rows: usize,
        cols: usize,
        values: Vec<Value>,
    },
}

fn external_sheet_key(book: &str, sheet: &str) -> String {
    format!(
        "{}!{}",
        book.trim_matches('\'').to_ascii_uppercase(),
        sheet.trim_matches('\'').to_ascii_uppercase()
    )
}

fn split_quoted_external(name: &str) -> Option<(String, String)> {
    let rest = name.strip_prefix('[')?;
    let end = rest.find(']')?;
    Some((rest[..end].to_owned(), rest[end + 1..].to_owned()))
}

fn parse_column_index(name: &str) -> Option<usize> {
    let cleaned = name.trim_start_matches('$');
    if cleaned.is_empty() || !cleaned.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    let mut column = 0usize;
    for ch in cleaned.chars() {
        column = column
            .checked_mul(26)?
            .checked_add(ch.to_ascii_uppercase() as usize - 'A' as usize + 1)?;
    }
    Some(column - 1)
}

fn parse_row_index(token: &Token) -> Option<usize> {
    let row = match token {
        Token::Number(value) if value.is_finite() && *value >= 1.0 && value.fract() == 0.0 => {
            *value as usize
        }
        Token::Ident(name) => {
            let cleaned = name.trim_start_matches('$');
            if cleaned.is_empty() || !cleaned.chars().all(|ch| ch.is_ascii_digit()) {
                return None;
            }
            cleaned.parse::<usize>().ok()?
        }
        _ => return None,
    };
    row.checked_sub(1)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    values: &'a BTreeMap<CellPos, String>,
    formulas: &'a BTreeMap<CellPos, String>,
    sheets: Option<&'a BTreeMap<String, SheetData>>,
    sheet_order: Option<&'a [String]>,
    date_1904: bool,
    sheet_key: Option<String>,
    visiting: Vec<(Option<String>, CellPos)>,
}

fn compare_numbers(left: f64, right: f64) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

fn compare_values(left: &Value, right: &Value) -> Result<Ordering, ExcelError> {
    match (left, right) {
        (Value::Error(error), _) | (_, Value::Error(error)) => Err(*error),
        (Value::Number(a), Value::Number(b)) => Ok(compare_numbers(*a, *b)),
        (Value::Text(a), Value::Text(b)) => Ok(a.to_lowercase().cmp(&b.to_lowercase())),
        (Value::Bool(a), Value::Bool(b)) => Ok(a.cmp(b)),
        _ => Ok(compare_numbers(left.to_number()?, right.to_number()?)),
    }
}

fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => (a - b).abs() < 1e-9,
        (Value::Text(a), Value::Text(b)) => a.eq_ignore_ascii_case(b),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Error(a), Value::Error(b)) => a == b,
        _ => false,
    }
}

fn matches_criterion(value: &Value, criterion: &Value) -> bool {
    match criterion {
        Value::Number(expected) => {
            numeric_for_criteria(value).is_some_and(|actual| (actual - expected).abs() < 1e-9)
        }
        Value::Bool(expected) => value.truthy().is_ok_and(|actual| actual == *expected),
        Value::Text(text) => {
            let text = text.trim();
            let (operator, rest) = if let Some(rest) = text.strip_prefix(">=") {
                (">=", rest)
            } else if let Some(rest) = text.strip_prefix("<=") {
                ("<=", rest)
            } else if let Some(rest) = text.strip_prefix("<>") {
                ("<>", rest)
            } else if let Some(rest) = text.strip_prefix('>') {
                (">", rest)
            } else if let Some(rest) = text.strip_prefix('<') {
                ("<", rest)
            } else if let Some(rest) = text.strip_prefix('=') {
                ("=", rest)
            } else {
                ("=", text)
            };
            let rest = rest.trim();
            if let Ok(expected) = rest.parse::<f64>() {
                let Some(actual) = numeric_for_criteria(value) else {
                    return operator == "<>";
                };
                return match operator {
                    "=" => (actual - expected).abs() < 1e-9,
                    "<>" => (actual - expected).abs() >= 1e-9,
                    ">" => actual > expected,
                    "<" => actual < expected,
                    ">=" => actual >= expected,
                    "<=" => actual <= expected,
                    _ => false,
                };
            }
            let actual = match value {
                Value::Error(_) => return operator == "<>",
                other => other.to_cell_string().to_lowercase(),
            };
            let expected = rest.to_lowercase();
            if rest.is_empty() && operator == "=" {
                return actual.is_empty();
            }
            if (operator == "=" || operator == "<>")
                && (rest.contains('*') || rest.contains('?') || rest.contains('~'))
            {
                let matched = wildcard_match(&expected, &actual);
                return if operator == "=" { matched } else { !matched };
            }
            let ordering = actual.cmp(&expected);
            match operator {
                "=" => ordering == Ordering::Equal,
                "<>" => ordering != Ordering::Equal,
                ">" => ordering == Ordering::Greater,
                "<" => ordering == Ordering::Less,
                ">=" => ordering != Ordering::Less,
                "<=" => ordering != Ordering::Greater,
                _ => false,
            }
        }
        Value::Error(_) => false,
    }
}

enum WildcardToken {
    Star,
    Any,
    Literal(char),
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut tokens = Vec::with_capacity(pattern.len());
    let mut index = 0usize;
    while index < pattern.len() {
        match pattern[index] {
            '~' => {
                if let Some(next) = pattern.get(index + 1) {
                    tokens.push(WildcardToken::Literal(*next));
                    index += 2;
                } else {
                    tokens.push(WildcardToken::Literal('~'));
                    index += 1;
                }
            }
            '*' => {
                tokens.push(WildcardToken::Star);
                index += 1;
            }
            '?' => {
                tokens.push(WildcardToken::Any);
                index += 1;
            }
            other => {
                tokens.push(WildcardToken::Literal(other));
                index += 1;
            }
        }
    }
    let mut dp = vec![false; text.len() + 1];
    dp[0] = true;
    for token in tokens {
        let mut next = vec![false; text.len() + 1];
        match token {
            WildcardToken::Star => {
                next[0] = dp[0];
                for position in 1..=text.len() {
                    next[position] = dp[position] || next[position - 1];
                }
            }
            WildcardToken::Any => {
                next[1..].copy_from_slice(&dp[..text.len()]);
            }
            WildcardToken::Literal(expected) => {
                for position in 1..=text.len() {
                    next[position] = dp[position - 1] && text[position - 1] == expected;
                }
            }
        }
        dp = next;
    }
    dp[text.len()]
}

fn numeric_for_criteria(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number),
        Value::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn arg_value(args: &[Arg], index: usize) -> Value {
    match args.get(index) {
        Some(Arg::Value(value)) => value.clone(),
        Some(Arg::Range { values, .. }) => values.first().cloned().unwrap_or(Value::Number(0.0)),
        None => Value::Number(0.0),
    }
}

fn arg_number(args: &[Arg], index: usize) -> Result<Option<f64>, ExcelError> {
    match args.get(index) {
        None => Ok(None),
        Some(Arg::Value(value)) => value.to_number().map(Some),
        Some(Arg::Range { values, .. }) => match values.first() {
            Some(value) => value.to_number().map(Some),
            None => Ok(None),
        },
    }
}

fn arg_values(args: &[Arg], index: usize) -> Vec<Value> {
    match args.get(index) {
        Some(Arg::Value(value)) => vec![value.clone()],
        Some(Arg::Range { values, .. }) => values.clone(),
        None => Vec::new(),
    }
}

fn collect_numbers(args: &[Arg]) -> Result<Vec<f64>, ExcelError> {
    let mut numbers = Vec::new();
    for arg in args {
        match arg {
            Arg::Value(Value::Error(error)) => return Err(*error),
            Arg::Value(Value::Number(number)) => numbers.push(*number),
            Arg::Value(Value::Bool(value)) => numbers.push(if *value { 1.0 } else { 0.0 }),
            Arg::Value(Value::Text(text)) => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    numbers.push(trimmed.parse::<f64>().map_err(|_| ExcelError::Value)?);
                }
            }
            Arg::Range { values, .. } => {
                for value in values {
                    match value {
                        Value::Error(error) => return Err(*error),
                        Value::Number(number) => numbers.push(*number),
                        Value::Bool(value) => numbers.push(if *value { 1.0 } else { 0.0 }),
                        Value::Text(_) => {}
                    }
                }
            }
        }
    }
    Ok(numbers)
}

fn flatten_values(args: &[Arg]) -> Result<Vec<Value>, ExcelError> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Arg::Value(Value::Error(error)) => return Err(*error),
            Arg::Value(value) => out.push(value.clone()),
            Arg::Range { values, .. } => {
                for value in values {
                    if let Value::Error(error) = value {
                        return Err(*error);
                    }
                    out.push(value.clone());
                }
            }
        }
    }
    Ok(out)
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_expr(&mut self) -> Result<Value, FormulaError> {
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Value, FormulaError> {
        let mut left = self.parse_concat()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if !matches!(op.as_str(), "=" | "<>" | "<" | ">" | "<=" | ">=") {
                break;
            }
            self.next();
            let right = self.parse_concat()?;
            left = match compare_values(&left, &right) {
                Ok(ordering) => Value::Bool(match op.as_str() {
                    "=" => ordering == Ordering::Equal,
                    "<>" => ordering != Ordering::Equal,
                    "<" => ordering == Ordering::Less,
                    ">" => ordering == Ordering::Greater,
                    "<=" => ordering != Ordering::Greater,
                    ">=" => ordering != Ordering::Less,
                    _ => false,
                }),
                Err(error) => Value::Error(error),
            };
        }
        Ok(left)
    }

    fn parse_concat(&mut self) -> Result<Value, FormulaError> {
        let mut left = self.parse_additive()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if op != "&" {
                break;
            }
            self.next();
            let right = self.parse_additive()?;
            left = match (left.to_text(), right.to_text()) {
                (Ok(a), Ok(b)) => Value::Text(format!("{a}{b}")),
                (Err(error), _) | (_, Err(error)) => Value::Error(error),
            };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Value, FormulaError> {
        let mut left = self.parse_multiplicative()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if op != "+" && op != "-" {
                break;
            }
            self.next();
            let right = self.parse_multiplicative()?;
            left = match (left.to_number(), right.to_number()) {
                (Ok(a), Ok(b)) => Value::finite(if op == "+" { a + b } else { a - b }),
                (Err(error), _) | (_, Err(error)) => Value::Error(error),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Value, FormulaError> {
        let mut left = self.parse_power()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if op != "*" && op != "/" {
                break;
            }
            self.next();
            let right = self.parse_power()?;
            left = match (left.to_number(), right.to_number()) {
                (Ok(a), Ok(b)) => {
                    if op == "*" {
                        Value::finite(a * b)
                    } else if b == 0.0 {
                        Value::Error(ExcelError::DivisionByZero)
                    } else {
                        Value::finite(a / b)
                    }
                }
                (Err(error), _) | (_, Err(error)) => Value::Error(error),
            };
        }
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<Value, FormulaError> {
        let base = self.parse_unary()?;
        if let Some(Token::Op(op)) = self.peek().cloned() {
            if op == "^" {
                self.next();
                let exponent = self.parse_power()?;
                return Ok(match (base.to_number(), exponent.to_number()) {
                    (Ok(a), Ok(b)) => Value::finite(a.powf(b)),
                    (Err(error), _) | (_, Err(error)) => Value::Error(error),
                });
            }
        }
        Ok(base)
    }

    fn parse_unary(&mut self) -> Result<Value, FormulaError> {
        if let Some(Token::Op(op)) = self.peek().cloned() {
            if op == "-" {
                self.next();
                return Ok(match self.parse_unary()?.to_number() {
                    Ok(value) => Value::finite(-value),
                    Err(error) => Value::Error(error),
                });
            }
            if op == "+" {
                self.next();
                return self.parse_unary();
            }
        }
        self.parse_primary()
    }

    fn cell_value_in(&mut self, sheet: Option<&str>, pos: CellPos) -> Result<Value, FormulaError> {
        let requested_key = sheet.map(|name| name.to_ascii_uppercase());
        let same_sheet = match (&requested_key, &self.sheet_key) {
            (None, _) => true,
            (Some(requested), Some(current)) => requested == current,
            (Some(_), None) => false,
        };
        let sheets = self.sheets;
        let (values, formulas, sheet_key) = if same_sheet {
            (self.values, self.formulas, self.sheet_key.clone())
        } else {
            let Some(sheets) = sheets else {
                return Ok(Value::Error(ExcelError::Ref));
            };
            let Some(data) = sheets.get(requested_key.as_deref().unwrap_or_default()) else {
                return Ok(Value::Error(ExcelError::Ref));
            };
            (&data.values, &data.formulas, requested_key.clone())
        };
        let visit_key = (sheet_key.clone(), pos);
        if self.visiting.contains(&visit_key) {
            return Err(FormulaError::Circular);
        }
        if let Some(formula) = formulas.get(&pos) {
            let tokens = tokenize(formula.trim_start_matches('='))?;
            let mut visiting = self.visiting.clone();
            visiting.push(visit_key);
            let mut nested = Parser {
                tokens,
                pos: 0,
                values,
                formulas,
                sheets: self.sheets,
                sheet_order: self.sheet_order,
                date_1904: self.date_1904,
                sheet_key,
                visiting,
            };
            let value = nested.parse_expr()?;
            if nested.pos != nested.tokens.len() {
                return Err(FormulaError::Parse("trailing tokens".to_owned()));
            }
            return Ok(value);
        }
        let Some(text) = values.get(&pos) else {
            return Ok(Value::Text(String::new()));
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Value::Text(String::new()));
        }
        if let Ok(number) = trimmed.parse::<f64>() {
            return Ok(Value::Number(number));
        }
        Ok(match trimmed {
            "#DIV/0!" => Value::Error(ExcelError::DivisionByZero),
            "#VALUE!" => Value::Error(ExcelError::Value),
            "#REF!" => Value::Error(ExcelError::Ref),
            "#NAME?" => Value::Error(ExcelError::Name),
            "#NUM!" => Value::Error(ExcelError::Num),
            "#N/A" => Value::Error(ExcelError::NotAvailable),
            "#SPILL!" => Value::Error(ExcelError::Spill),
            "#CALC!" => Value::Error(ExcelError::Calc),
            _ => Value::Text(trimmed.to_owned()),
        })
    }

    fn cell_value(&mut self, pos: CellPos) -> Result<Value, FormulaError> {
        self.cell_value_in(None, pos)
    }

    fn consume_cell_or_range(&mut self) -> Result<(), FormulaError> {
        let Some(Token::Ident(_)) = self.next() else {
            return Err(FormulaError::Parse("reference needs a cell".to_owned()));
        };
        if matches!(self.peek(), Some(Token::Colon)) {
            self.next();
            let Some(Token::Ident(_)) = self.next() else {
                return Err(FormulaError::Parse("bad range".to_owned()));
            };
        }
        Ok(())
    }

    fn parse_external_target(&mut self) -> Result<(String, CellPos, bool), FormulaError> {
        let sheet = match self.next() {
            Some(Token::Ident(name)) | Some(Token::Sheet(name)) => name,
            _ => {
                return Err(FormulaError::Parse(
                    "external reference needs a sheet".to_owned(),
                ));
            }
        };
        if !matches!(self.next(), Some(Token::Bang)) {
            return Err(FormulaError::Parse(
                "external reference needs `!`".to_owned(),
            ));
        }
        let Some(Token::Ident(cell)) = self.next() else {
            return Err(FormulaError::Parse(
                "external reference needs a cell".to_owned(),
            ));
        };
        let pos = parse_cell_position(&cell)?;
        let is_range = if matches!(self.peek(), Some(Token::Colon)) {
            self.next();
            let Some(Token::Ident(_)) = self.next() else {
                return Err(FormulaError::Parse("bad external range".to_owned()));
            };
            true
        } else {
            false
        };
        Ok((sheet, pos, is_range))
    }

    fn external_range_arg(
        &mut self,
        book: &str,
        sheet: &str,
        a: CellPos,
        b: CellPos,
    ) -> Result<Arg, FormulaError> {
        let key = external_sheet_key(book, sheet);
        let (r0, r1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let (c0, c1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        let rows = r1 - r0 + 1;
        let cols = c1 - c0 + 1;
        let mut values = Vec::with_capacity(rows * cols);
        for row in r0..=r1 {
            for col in c0..=c1 {
                values.push(self.cell_value_in(Some(&key), (row, col))?);
            }
        }
        Ok(Arg::Range { rows, cols, values })
    }

    fn parse_array_body(&mut self) -> Result<(usize, usize, Vec<Value>), FormulaError> {
        let mut rows: Vec<Vec<Value>> = Vec::new();
        let mut row: Vec<Value> = Vec::new();
        if matches!(self.peek(), Some(Token::RBrace)) {
            self.next();
            return Ok((0, 0, Vec::new()));
        }
        loop {
            row.push(self.parse_expr()?);
            match self.next() {
                Some(Token::Comma) => continue,
                Some(Token::Semicolon) => {
                    rows.push(std::mem::take(&mut row));
                }
                Some(Token::RBrace) => {
                    rows.push(row);
                    break;
                }
                _ => return Err(FormulaError::Parse("bad array constant".to_owned())),
            }
        }
        let cols = rows.first().map(Vec::len).unwrap_or(0);
        if rows.iter().any(|row| row.len() != cols) {
            return Err(FormulaError::Parse("ragged array constant".to_owned()));
        }
        let row_count = rows.len();
        Ok((row_count, cols, rows.into_iter().flatten().collect()))
    }

    fn parse_primary(&mut self) -> Result<Value, FormulaError> {
        let Some(token) = self.next() else {
            return Err(FormulaError::Parse("unexpected end".to_owned()));
        };
        match token {
            Token::Number(value) => Ok(Value::Number(value)),
            Token::Text(text) => Ok(Value::Text(text)),
            Token::External(book) => {
                let (sheet, pos, is_range) = self.parse_external_target()?;
                let key = external_sheet_key(&book, &sheet);
                let value = self.cell_value_in(Some(&key), pos)?;
                if is_range {
                    Ok(Value::Error(ExcelError::Value))
                } else {
                    Ok(value)
                }
            }
            Token::LParen => {
                let value = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(FormulaError::Parse("missing closing paren".to_owned()));
                }
                Ok(value)
            }
            Token::LBrace => {
                let (_, _, values) = self.parse_array_body()?;
                Ok(values.into_iter().next().unwrap_or(Value::Number(0.0)))
            }
            Token::Sheet(name) => {
                if let Some((book, sheet)) = split_quoted_external(&name) {
                    if !matches!(self.next(), Some(Token::Bang)) {
                        return Err(FormulaError::Parse(
                            "sheet name must be followed by `!`".to_owned(),
                        ));
                    }
                    let Some(Token::Ident(cell)) = self.next() else {
                        return Err(FormulaError::Parse(
                            "sheet reference needs a cell".to_owned(),
                        ));
                    };
                    let pos = parse_cell_position(&cell)?;
                    let is_range = if matches!(self.peek(), Some(Token::Colon)) {
                        self.next();
                        let Some(Token::Ident(_)) = self.next() else {
                            return Err(FormulaError::Parse("bad external range".to_owned()));
                        };
                        true
                    } else {
                        false
                    };
                    let key = external_sheet_key(&book, &sheet);
                    let value = self.cell_value_in(Some(&key), pos)?;
                    return Ok(if is_range {
                        Value::Error(ExcelError::Value)
                    } else {
                        value
                    });
                }
                if name.contains(':') {
                    if !matches!(self.next(), Some(Token::Bang)) {
                        return Err(FormulaError::Parse(
                            "sheet name must be followed by `!`".to_owned(),
                        ));
                    }
                    self.consume_cell_or_range()?;
                    return Ok(Value::Error(ExcelError::Value));
                }
                if name.contains('[') {
                    if !matches!(self.next(), Some(Token::Bang)) {
                        return Err(FormulaError::Parse(
                            "sheet name must be followed by `!`".to_owned(),
                        ));
                    }
                    self.consume_cell_or_range()?;
                    return Ok(Value::Error(ExcelError::Ref));
                }
                if !matches!(self.next(), Some(Token::Bang)) {
                    return Err(FormulaError::Parse(
                        "sheet name must be followed by `!`".to_owned(),
                    ));
                }
                let Some(Token::Ident(cell)) = self.next() else {
                    return Err(FormulaError::Parse(
                        "sheet reference needs a cell".to_owned(),
                    ));
                };
                let pos = parse_cell_position(&cell)?;
                self.cell_value_in(Some(&name), pos)
            }
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    return self.parse_function(&name);
                }
                if matches!(self.peek(), Some(Token::Colon))
                    && matches!(
                        self.tokens.get(self.pos + 1),
                        Some(Token::Ident(_) | Token::Sheet(_))
                    )
                    && matches!(self.tokens.get(self.pos + 2), Some(Token::Bang))
                {
                    self.next();
                    self.next();
                    self.next();
                    self.consume_cell_or_range()?;
                    return Ok(Value::Error(ExcelError::Value));
                }
                if matches!(self.peek(), Some(Token::Bang)) {
                    self.next();
                    let Some(Token::Ident(cell)) = self.next() else {
                        return Err(FormulaError::Parse(
                            "sheet reference needs a cell".to_owned(),
                        ));
                    };
                    let pos = parse_cell_position(&cell)?;
                    return self.cell_value_in(Some(&name), pos);
                }
                match name.as_str() {
                    "TRUE" => return Ok(Value::Bool(true)),
                    "FALSE" => return Ok(Value::Bool(false)),
                    _ => {}
                }
                let pos = parse_cell_position(&name)?;
                self.cell_value(pos)
            }
            other => Err(FormulaError::Parse(format!("unexpected token {other:?}"))),
        }
    }

    fn try_parse_3d_range_arg(&mut self) -> Result<Option<Arg>, FormulaError> {
        let start_pos = self.pos;
        let (first, second) = match (
            self.tokens.get(self.pos).cloned(),
            self.tokens.get(self.pos + 1).cloned(),
            self.tokens.get(self.pos + 2).cloned(),
            self.tokens.get(self.pos + 3).cloned(),
        ) {
            (
                Some(Token::Ident(first)),
                Some(Token::Colon),
                Some(Token::Ident(second)),
                Some(Token::Bang),
            )
            | (
                Some(Token::Sheet(first)),
                Some(Token::Colon),
                Some(Token::Sheet(second)),
                Some(Token::Bang),
            ) => {
                self.pos += 4;
                (first, second)
            }
            (Some(Token::Sheet(name)), Some(Token::Bang), _, _) if name.contains(':') => {
                let Some((first, second)) = name.split_once(':') else {
                    self.pos = start_pos;
                    return Ok(None);
                };
                self.pos += 2;
                (first.to_owned(), second.to_owned())
            }
            _ => {
                self.pos = start_pos;
                return Ok(None);
            }
        };
        let Some(Token::Ident(start_cell)) = self.next() else {
            return Err(FormulaError::Parse("3D reference needs a cell".to_owned()));
        };
        let a = parse_cell_position(&start_cell)?;
        let b = if matches!(self.peek(), Some(Token::Colon)) {
            self.next();
            let Some(Token::Ident(end_cell)) = self.next() else {
                return Err(FormulaError::Parse("bad 3D range".to_owned()));
            };
            parse_cell_position(&end_cell)?
        } else {
            a
        };
        let (r0, r1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let (c0, c1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        let rows = r1 - r0 + 1;
        let cols = c1 - c0 + 1;
        let Some(order) = self.sheet_order else {
            return Ok(Some(Arg::Value(Value::Error(ExcelError::Ref))));
        };
        let first_upper = first.to_ascii_uppercase();
        let second_upper = second.to_ascii_uppercase();
        let Some(i0) = order.iter().position(|name| *name == first_upper) else {
            return Ok(Some(Arg::Value(Value::Error(ExcelError::Ref))));
        };
        let Some(i1) = order.iter().position(|name| *name == second_upper) else {
            return Ok(Some(Arg::Value(Value::Error(ExcelError::Ref))));
        };
        let (lo, hi) = if i0 <= i1 { (i0, i1) } else { (i1, i0) };
        let mut values = Vec::with_capacity(rows * cols * (hi - lo + 1));
        for sheet_key in &order[lo..=hi] {
            for row in r0..=r1 {
                for col in c0..=c1 {
                    values.push(self.cell_value_in(Some(sheet_key.as_str()), (row, col))?);
                }
            }
        }
        Ok(Some(Arg::Range { rows, cols, values }))
    }

    fn try_parse_whole_range_arg(&mut self) -> Result<Option<Arg>, FormulaError> {
        let start_pos = self.pos;
        let mut sheet: Option<String> = None;
        match (
            self.tokens.get(self.pos).cloned(),
            self.tokens.get(self.pos + 1).cloned(),
        ) {
            (Some(Token::Ident(name)), Some(Token::Bang))
            | (Some(Token::Sheet(name)), Some(Token::Bang)) => {
                if name.contains('[') || name.contains(':') {
                    self.pos = start_pos;
                    return Ok(None);
                }
                sheet = Some(name);
                self.pos += 2;
            }
            _ => {}
        }
        let mut col_range: Option<(usize, usize)> = None;
        if let (Some(Token::Ident(first)), Some(Token::Colon), Some(Token::Ident(second))) = (
            self.tokens.get(self.pos).cloned(),
            self.tokens.get(self.pos + 1).cloned(),
            self.tokens.get(self.pos + 2).cloned(),
        ) && let (Some(a), Some(b)) = (parse_column_index(&first), parse_column_index(&second))
        {
            col_range = Some((a.min(b), a.max(b)));
            self.pos += 3;
        }
        let mut row_range: Option<(usize, usize)> = None;
        if col_range.is_none()
            && let (Some(first), Some(Token::Colon), Some(second)) = (
                self.tokens.get(self.pos).cloned(),
                self.tokens.get(self.pos + 1).cloned(),
                self.tokens.get(self.pos + 2).cloned(),
            )
            && let (Some(a), Some(b)) = (parse_row_index(&first), parse_row_index(&second))
        {
            row_range = Some((a.min(b), a.max(b)));
            self.pos += 3;
        }
        if col_range.is_none() && row_range.is_none() {
            self.pos = start_pos;
            return Ok(None);
        }
        let requested_key = sheet.as_ref().map(|name| name.to_ascii_uppercase());
        let same_sheet = match (&requested_key, &self.sheet_key) {
            (None, _) => true,
            (Some(requested), Some(current)) => requested == current,
            (Some(_), None) => false,
        };
        if !same_sheet {
            let Some(sheets) = self.sheets else {
                return Ok(Some(Arg::Value(Value::Error(ExcelError::Ref))));
            };
            if !sheets.contains_key(requested_key.as_deref().unwrap_or_default()) {
                return Ok(Some(Arg::Value(Value::Error(ExcelError::Ref))));
            }
        }
        let (max_row, max_col, has_cell) = {
            let (values_map, formulas_map): (
                &BTreeMap<CellPos, String>,
                &BTreeMap<CellPos, String>,
            ) = if same_sheet {
                (self.values, self.formulas)
            } else {
                let data = self
                    .sheets
                    .and_then(|sheets| sheets.get(requested_key.as_deref().unwrap_or_default()))
                    .expect("checked sheet exists");
                (&data.values, &data.formulas)
            };
            let mut max_row = 0usize;
            let mut max_col = 0usize;
            let mut has_cell = false;
            for (row, col) in values_map.keys().chain(formulas_map.keys()) {
                has_cell = true;
                max_row = max_row.max(*row);
                max_col = max_col.max(*col);
            }
            (max_row, max_col, has_cell)
        };
        let (r0, r1, c0, c1) = if let Some((c0, c1)) = col_range {
            (0, if has_cell { max_row } else { 0 }, c0, c1)
        } else {
            let (r0, r1) = row_range.unwrap_or((0, 0));
            (r0, r1, 0, if has_cell { max_col } else { 0 })
        };
        let rows = r1 - r0 + 1;
        let cols = c1 - c0 + 1;
        let mut values = Vec::with_capacity(rows.saturating_mul(cols));
        for row in r0..=r1 {
            for col in c0..=c1 {
                values.push(self.cell_value_in(sheet.as_deref(), (row, col))?);
            }
        }
        Ok(Some(Arg::Range { rows, cols, values }))
    }

    fn try_parse_external_range_arg(&mut self) -> Result<Option<Arg>, FormulaError> {
        let start_pos = self.pos;
        let (book, sheet) = match self.tokens.get(self.pos).cloned() {
            Some(Token::External(book)) => {
                let sheet = match self.tokens.get(self.pos + 1).cloned() {
                    Some(Token::Ident(name)) | Some(Token::Sheet(name)) => name,
                    _ => {
                        self.pos = start_pos;
                        return Ok(None);
                    }
                };
                if !matches!(self.tokens.get(self.pos + 2), Some(Token::Bang))
                    || !matches!(self.tokens.get(self.pos + 3), Some(Token::Ident(_)))
                    || !matches!(self.tokens.get(self.pos + 4), Some(Token::Colon))
                    || !matches!(self.tokens.get(self.pos + 5), Some(Token::Ident(_)))
                {
                    self.pos = start_pos;
                    return Ok(None);
                }
                self.pos += 3;
                (book, sheet)
            }
            Some(Token::Sheet(name)) if name.contains('[') => {
                let Some((book, sheet)) = split_quoted_external(&name) else {
                    self.pos = start_pos;
                    return Ok(None);
                };
                if !matches!(self.tokens.get(self.pos + 1), Some(Token::Bang))
                    || !matches!(self.tokens.get(self.pos + 2), Some(Token::Ident(_)))
                    || !matches!(self.tokens.get(self.pos + 3), Some(Token::Colon))
                    || !matches!(self.tokens.get(self.pos + 4), Some(Token::Ident(_)))
                {
                    self.pos = start_pos;
                    return Ok(None);
                }
                self.pos += 2;
                (book, sheet)
            }
            _ => {
                self.pos = start_pos;
                return Ok(None);
            }
        };
        let Some(Token::Ident(start_cell)) = self.next() else {
            self.pos = start_pos;
            return Ok(None);
        };
        let a = parse_cell_position(&start_cell)?;
        self.next();
        let Some(Token::Ident(end_cell)) = self.next() else {
            return Err(FormulaError::Parse("bad external range".to_owned()));
        };
        let b = parse_cell_position(&end_cell)?;
        self.external_range_arg(&book, &sheet, a, b).map(Some)
    }

    fn try_parse_range_arg(&mut self) -> Result<Option<Arg>, FormulaError> {
        let start_pos = self.pos;
        if let Some(range) = self.try_parse_3d_range_arg()? {
            return Ok(Some(range));
        }
        self.pos = start_pos;
        let mut start_sheet: Option<String> = None;
        match (
            self.tokens.get(self.pos).cloned(),
            self.tokens.get(self.pos + 1).cloned(),
        ) {
            (Some(Token::Ident(name)), Some(Token::Bang))
            | (Some(Token::Sheet(name)), Some(Token::Bang)) => {
                if name.contains('[') {
                    return Ok(None);
                }
                start_sheet = Some(name);
                self.pos += 2;
            }
            _ => {}
        }
        let Some(Token::Ident(start)) = self.tokens.get(self.pos).cloned() else {
            self.pos = start_pos;
            return Ok(None);
        };
        if !matches!(self.tokens.get(self.pos + 1), Some(Token::Colon)) {
            self.pos = start_pos;
            return Ok(None);
        }
        let Ok(a) = parse_cell_position(&start) else {
            self.pos = start_pos;
            return Ok(None);
        };
        self.pos += 2;
        let mut end_sheet: Option<String> = None;
        match (
            self.tokens.get(self.pos).cloned(),
            self.tokens.get(self.pos + 1).cloned(),
        ) {
            (Some(Token::Ident(name)), Some(Token::Bang))
            | (Some(Token::Sheet(name)), Some(Token::Bang)) => {
                end_sheet = Some(name);
                self.pos += 2;
            }
            _ => {}
        }
        let Some(Token::Ident(end)) = self.next() else {
            return Err(FormulaError::Parse("bad range".to_owned()));
        };
        let b = parse_cell_position(&end)?;
        if let (Some(first), Some(second)) = (&start_sheet, &end_sheet)
            && !first.eq_ignore_ascii_case(second)
        {
            return Err(FormulaError::Parse(
                "3D sheet ranges are not supported".to_owned(),
            ));
        }
        let sheet = start_sheet.or(end_sheet);
        let (r0, r1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let (c0, c1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        let rows = r1 - r0 + 1;
        let cols = c1 - c0 + 1;
        let mut values = Vec::with_capacity(rows * cols);
        for row in r0..=r1 {
            for col in c0..=c1 {
                values.push(self.cell_value_in(sheet.as_deref(), (row, col))?);
            }
        }
        Ok(Some(Arg::Range { rows, cols, values }))
    }

    fn parse_function(&mut self, name: &str) -> Result<Value, FormulaError> {
        let mut args: Vec<Arg> = Vec::new();
        if matches!(self.peek(), Some(Token::RParen)) {
            self.next();
        } else {
            loop {
                if matches!(self.peek(), Some(Token::LBrace)) {
                    self.next();
                    let (rows, cols, values) = self.parse_array_body()?;
                    args.push(Arg::Range { rows, cols, values });
                } else if let Some(range) = self.try_parse_whole_range_arg()? {
                    args.push(range);
                } else if let Some(range) = self.try_parse_external_range_arg()? {
                    args.push(range);
                } else if let Some(range) = self.try_parse_range_arg()? {
                    args.push(range);
                } else {
                    args.push(Arg::Value(self.parse_expr()?));
                }
                match self.next() {
                    Some(Token::Comma) => continue,
                    Some(Token::RParen) => break,
                    _ => return Err(FormulaError::Parse("bad function args".to_owned())),
                }
            }
        }
        self.call_function(name, &args)
    }

    fn call_function(&self, name: &str, args: &[Arg]) -> Result<Value, FormulaError> {
        let fail = |error: ExcelError| Ok(Value::Error(error));
        match name {
            "SUM" => match collect_numbers(args) {
                Ok(numbers) => Ok(Value::finite(numbers.iter().sum())),
                Err(error) => fail(error),
            },
            "AVERAGE" => match collect_numbers(args) {
                Ok(numbers) => {
                    if numbers.is_empty() {
                        Ok(Value::Number(0.0))
                    } else {
                        Ok(Value::finite(
                            numbers.iter().sum::<f64>() / numbers.len() as f64,
                        ))
                    }
                }
                Err(error) => fail(error),
            },
            "COUNT" => match collect_numbers(args) {
                Ok(numbers) => Ok(Value::Number(numbers.len() as f64)),
                Err(error) => fail(error),
            },
            "MAX" | "MIN" => match collect_numbers(args) {
                Ok(numbers) => {
                    if numbers.is_empty() {
                        Ok(Value::Number(0.0))
                    } else {
                        let value = if name == "MAX" {
                            numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        } else {
                            numbers.iter().copied().fold(f64::INFINITY, f64::min)
                        };
                        Ok(Value::finite(value))
                    }
                }
                Err(error) => fail(error),
            },
            "MEDIAN" => match collect_numbers(args) {
                Ok(mut numbers) => {
                    if numbers.is_empty() {
                        Ok(Value::Number(0.0))
                    } else {
                        numbers.sort_by(|a, b| a.total_cmp(b));
                        let mid = numbers.len() / 2;
                        let value = if numbers.len() % 2 == 1 {
                            numbers[mid]
                        } else {
                            (numbers[mid - 1] + numbers[mid]) / 2.0
                        };
                        Ok(Value::finite(value))
                    }
                }
                Err(error) => fail(error),
            },
            "PRODUCT" => match collect_numbers(args) {
                Ok(numbers) => Ok(Value::finite(numbers.iter().product())),
                Err(error) => fail(error),
            },
            "AND" | "OR" => match flatten_values(args) {
                Ok(values) => {
                    if name == "AND" {
                        let result = !values.is_empty()
                            && values.iter().all(|value| value.truthy().unwrap_or(false));
                        Ok(Value::Number(if result { 1.0 } else { 0.0 }))
                    } else {
                        let result = values.iter().any(|value| value.truthy().unwrap_or(false));
                        Ok(Value::Number(if result { 1.0 } else { 0.0 }))
                    }
                }
                Err(error) => fail(error),
            },
            "NOT" => match arg_value(args, 0).truthy() {
                Ok(value) => Ok(Value::Number(if value { 0.0 } else { 1.0 })),
                Err(error) => fail(error),
            },
            "IF" => match arg_value(args, 0).truthy() {
                Ok(true) => Ok(arg_value(args, 1)),
                Ok(false) => Ok(arg_value(args, 2)),
                Err(error) => fail(error),
            },
            "IFERROR" => Ok(match arg_value(args, 0) {
                Value::Error(_) => arg_value(args, 1),
                value => value,
            }),
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => {
                let x = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let digits = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0) as i32,
                    Err(error) => return fail(error),
                };
                let factor = 10f64.powi(digits);
                let scaled = x * factor;
                let rounded = match name {
                    "ROUND" => scaled.round(),
                    "ROUNDUP" => {
                        if scaled >= 0.0 {
                            scaled.ceil()
                        } else {
                            scaled.floor()
                        }
                    }
                    "ROUNDDOWN" => {
                        if scaled >= 0.0 {
                            scaled.floor()
                        } else {
                            scaled.ceil()
                        }
                    }
                    _ => scaled.trunc(),
                };
                Ok(Value::finite(rounded / factor))
            }
            "ABS" | "INT" | "SIGN" | "SQRT" | "EXP" | "LN" | "LOG10" | "SIN" | "COS" | "TAN"
            | "DEGREES" | "RADIANS" => {
                let x = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                match name {
                    "ABS" => Ok(Value::finite(x.abs())),
                    "INT" => Ok(Value::finite(x.floor())),
                    "SIGN" => Ok(Value::Number(if x > 0.0 {
                        1.0
                    } else if x < 0.0 {
                        -1.0
                    } else {
                        0.0
                    })),
                    "SQRT" => {
                        if x < 0.0 {
                            fail(ExcelError::Num)
                        } else {
                            Ok(Value::finite(x.sqrt()))
                        }
                    }
                    "EXP" => Ok(Value::finite(x.exp())),
                    "LN" => {
                        if x <= 0.0 {
                            fail(ExcelError::Num)
                        } else {
                            Ok(Value::finite(x.ln()))
                        }
                    }
                    "LOG10" => {
                        if x <= 0.0 {
                            fail(ExcelError::Num)
                        } else {
                            Ok(Value::finite(x.log10()))
                        }
                    }
                    "SIN" => Ok(Value::finite(x.sin())),
                    "COS" => Ok(Value::finite(x.cos())),
                    "TAN" => Ok(Value::finite(x.tan())),
                    "DEGREES" => Ok(Value::finite(x.to_degrees())),
                    _ => Ok(Value::finite(x.to_radians())),
                }
            }
            "PI" => Ok(Value::Number(std::f64::consts::PI)),
            "MOD" => {
                let a = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let b = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                if b == 0.0 {
                    fail(ExcelError::DivisionByZero)
                } else {
                    Ok(Value::finite(a - b * (a / b).floor()))
                }
            }
            "POWER" => {
                let a = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let b = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                Ok(Value::finite(a.powf(b)))
            }
            "FLOOR" | "CEILING" => {
                let x = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let significance = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(1.0),
                    Err(error) => return fail(error),
                };
                if significance == 0.0 {
                    fail(ExcelError::DivisionByZero)
                } else if name == "FLOOR" {
                    Ok(Value::finite((x / significance).floor() * significance))
                } else {
                    Ok(Value::finite((x / significance).ceil() * significance))
                }
            }
            "COUNTIF" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(
                        "COUNTIF needs a range and a criterion".to_owned(),
                    ));
                }
                let range = arg_values(args, 0);
                let criterion = arg_value(args, 1);
                Ok(Value::Number(
                    range
                        .iter()
                        .filter(|value| matches_criterion(value, &criterion))
                        .count() as f64,
                ))
            }
            "SUMIF" | "AVERAGEIF" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(format!(
                        "{name} needs a range and a criterion"
                    )));
                }
                let range = arg_values(args, 0);
                let criterion = arg_value(args, 1);
                let sums = if args.len() >= 3 {
                    arg_values(args, 2)
                } else {
                    range.clone()
                };
                let mut total = 0.0f64;
                let mut count = 0usize;
                for (index, value) in range.iter().enumerate() {
                    if !matches_criterion(value, &criterion) {
                        continue;
                    }
                    let Some(target) = sums.get(index) else {
                        continue;
                    };
                    match target {
                        Value::Error(error) => return fail(*error),
                        Value::Number(number) => {
                            total += number;
                            count += 1;
                        }
                        Value::Bool(value) => {
                            total += if *value { 1.0 } else { 0.0 };
                            count += 1;
                        }
                        Value::Text(_) => {}
                    }
                }
                if name == "SUMIF" {
                    Ok(Value::finite(total))
                } else if count == 0 {
                    fail(ExcelError::DivisionByZero)
                } else {
                    Ok(Value::finite(total / count as f64))
                }
            }
            "COUNTIFS" | "SUMIFS" | "AVERAGEIFS" => {
                let (first_index, sum_range) = if name == "COUNTIFS" {
                    (0usize, Vec::new())
                } else {
                    if args.len() < 3 {
                        return Err(FormulaError::Parse(format!(
                            "{name} needs a sum range and criteria pairs"
                        )));
                    }
                    (1usize, arg_values(args, 0))
                };
                let pairs = args.len().saturating_sub(first_index);
                if pairs == 0 || pairs % 2 != 0 {
                    return Err(FormulaError::Parse(format!(
                        "{name} needs criteria range/criterion pairs"
                    )));
                }
                let first_range = arg_values(args, first_index);
                let mut total = 0.0f64;
                let mut matched = 0usize;
                for index in 0..first_range.len() {
                    let mut all = true;
                    for pair in 0..pairs / 2 {
                        let range = arg_values(args, first_index + pair * 2);
                        let criterion = arg_value(args, first_index + pair * 2 + 1);
                        let Some(value) = range.get(index) else {
                            all = false;
                            break;
                        };
                        if !matches_criterion(value, &criterion) {
                            all = false;
                            break;
                        }
                    }
                    if !all {
                        continue;
                    }
                    matched += 1;
                    if name == "COUNTIFS" {
                        continue;
                    }
                    if let Some(target) = sum_range.get(index) {
                        match target {
                            Value::Number(number) => total += number,
                            Value::Bool(value) => total += if *value { 1.0 } else { 0.0 },
                            Value::Error(error) => return fail(*error),
                            Value::Text(_) => {}
                        }
                    }
                }
                match name {
                    "COUNTIFS" => Ok(Value::Number(matched as f64)),
                    "SUMIFS" => Ok(Value::finite(total)),
                    _ if matched == 0 => fail(ExcelError::DivisionByZero),
                    _ => Ok(Value::finite(total / matched as f64)),
                }
            }
            "LARGE" | "SMALL" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(format!("{name} needs an array and k")));
                }
                let mut values = Vec::new();
                for arg in &args[..args.len() - 1] {
                    match arg {
                        Arg::Value(value) => {
                            if let Ok(number) = value.to_number() {
                                values.push(number);
                            }
                        }
                        Arg::Range { values: range, .. } => {
                            for value in range {
                                if let Value::Number(number) = value {
                                    values.push(*number);
                                }
                            }
                        }
                    }
                }
                let k = match arg_number(args, args.len() - 1) {
                    Ok(value) => value.unwrap_or(1.0),
                    Err(error) => return fail(error),
                };
                values.sort_by(|a, b| a.total_cmp(b));
                let k = k.round().max(1.0) as usize;
                let picked = if name == "LARGE" {
                    values
                        .len()
                        .checked_sub(k)
                        .and_then(|index| values.get(index))
                } else {
                    values.get(k - 1)
                };
                match picked {
                    Some(value) => Ok(Value::Number(*value)),
                    None => Err(FormulaError::Unknown(format!("{name} index out of range"))),
                }
            }
            "VLOOKUP" => {
                if args.len() < 3 {
                    return Err(FormulaError::Parse(
                        "VLOOKUP needs at least 3 arguments".to_owned(),
                    ));
                }
                let lookup = arg_value(args, 0);
                if let Value::Error(error) = lookup {
                    return fail(error);
                }
                let Arg::Range { rows, cols, values } = &args[1] else {
                    return fail(ExcelError::Value);
                };
                if *rows == 0 || *cols == 0 {
                    return fail(ExcelError::NotAvailable);
                }
                let col = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(0.0).round() as isize,
                    Err(error) => return fail(error),
                };
                if col < 1 || col as usize > *cols {
                    return fail(ExcelError::Ref);
                }
                let approximate = match args.get(3) {
                    Some(Arg::Value(value)) => value.truthy().unwrap_or(true),
                    _ => true,
                };
                let col = col as usize - 1;
                let mut found = None;
                if approximate {
                    for row in 0..*rows {
                        let key = &values[row * cols];
                        if compare_values(key, &lookup).is_ok_and(|o| o != Ordering::Greater) {
                            found = Some(row);
                        } else if found.is_some() {
                            break;
                        }
                    }
                } else {
                    for row in 0..*rows {
                        if values_equal(&values[row * cols], &lookup) {
                            found = Some(row);
                            break;
                        }
                    }
                }
                match found {
                    Some(row) => Ok(values[row * cols + col].clone()),
                    None => fail(ExcelError::NotAvailable),
                }
            }
            "INDEX" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(
                        "INDEX needs at least 2 arguments".to_owned(),
                    ));
                }
                let Arg::Range { rows, cols, values } = &args[0] else {
                    return fail(ExcelError::Value);
                };
                let row = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0).round() as isize,
                    Err(error) => return fail(error),
                };
                let col = if args.len() >= 3 {
                    match arg_number(args, 2) {
                        Ok(value) => Some(value.unwrap_or(0.0).round() as isize),
                        Err(error) => return fail(error),
                    }
                } else {
                    None
                };
                let (row, col) = match col {
                    Some(col) => (row, col),
                    None if *rows == 1 => (1, row),
                    None => (row, 1),
                };
                if row < 1 || col < 1 || row as usize > *rows || col as usize > *cols {
                    return fail(ExcelError::Ref);
                }
                Ok(values[(row as usize - 1) * cols + (col as usize - 1)].clone())
            }
            "MATCH" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(
                        "MATCH needs at least 2 arguments".to_owned(),
                    ));
                }
                let lookup = arg_value(args, 0);
                if let Value::Error(error) = lookup {
                    return fail(error);
                }
                let Arg::Range { values, .. } = &args[1] else {
                    return fail(ExcelError::Value);
                };
                let match_type = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(1.0).round() as i32,
                    Err(error) => return fail(error),
                };
                let mut found = None;
                if match_type == 0 {
                    for (index, value) in values.iter().enumerate() {
                        if values_equal(value, &lookup) {
                            found = Some(index + 1);
                            break;
                        }
                    }
                } else if match_type > 0 {
                    for (index, value) in values.iter().enumerate() {
                        if compare_values(value, &lookup).is_ok_and(|o| o != Ordering::Greater) {
                            found = Some(index + 1);
                        } else {
                            break;
                        }
                    }
                } else {
                    for (index, value) in values.iter().enumerate() {
                        if compare_values(value, &lookup).is_ok_and(|o| o != Ordering::Less) {
                            found = Some(index + 1);
                        } else {
                            break;
                        }
                    }
                }
                match found {
                    Some(index) => Ok(Value::Number(index as f64)),
                    None => fail(ExcelError::NotAvailable),
                }
            }
            "LEFT" | "RIGHT" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let count = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(1.0).max(0.0) as usize,
                    Err(error) => return fail(error),
                };
                let result: String = if name == "LEFT" {
                    text.chars().take(count).collect()
                } else {
                    let mut chars: Vec<char> = text.chars().rev().take(count).collect();
                    chars.reverse();
                    chars.into_iter().collect()
                };
                Ok(Value::Text(result))
            }
            "MID" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let start = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(1.0).max(1.0) as usize,
                    Err(error) => return fail(error),
                };
                let count = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(0.0).max(0.0) as usize,
                    Err(error) => return fail(error),
                };
                let result: String = text
                    .chars()
                    .skip(start.saturating_sub(1))
                    .take(count)
                    .collect();
                Ok(Value::Text(result))
            }
            "LEN" => match arg_value(args, 0).to_text() {
                Ok(text) => Ok(Value::Number(text.chars().count() as f64)),
                Err(error) => fail(error),
            },
            "SUMPRODUCT" => {
                if args.is_empty() {
                    return Err(FormulaError::Parse(
                        "SUMPRODUCT needs at least one array".to_owned(),
                    ));
                }
                let arrays: Vec<Vec<Value>> = (0..args.len())
                    .map(|index| arg_values(args, index))
                    .collect();
                let length = arrays[0].len();
                if arrays.iter().any(|array| array.len() != length) {
                    return fail(ExcelError::Value);
                }
                let mut total = 0.0f64;
                for index in 0..length {
                    let mut product = 1.0f64;
                    for array in &arrays {
                        match &array[index] {
                            Value::Error(error) => return fail(*error),
                            Value::Number(number) => product *= number,
                            Value::Bool(value) => product *= if *value { 1.0 } else { 0.0 },
                            Value::Text(_) => product = 0.0,
                        }
                    }
                    total += product;
                }
                Ok(Value::finite(total))
            }
            "IFS" => {
                if args.len() < 2 || args.len() % 2 != 0 {
                    return Err(FormulaError::Parse(
                        "IFS needs condition/value pairs".to_owned(),
                    ));
                }
                for pair in 0..args.len() / 2 {
                    match arg_value(args, pair * 2).truthy() {
                        Ok(true) => return Ok(arg_value(args, pair * 2 + 1)),
                        Ok(false) => continue,
                        Err(error) => return fail(error),
                    }
                }
                fail(ExcelError::NotAvailable)
            }
            "XLOOKUP" => {
                if args.len() < 3 {
                    return Err(FormulaError::Parse(
                        "XLOOKUP needs lookup, lookup_array and return_array".to_owned(),
                    ));
                }
                let lookup = arg_value(args, 0);
                if let Value::Error(error) = lookup {
                    return fail(error);
                }
                let lookup_values = arg_values(args, 1);
                let return_values = arg_values(args, 2);
                if lookup_values.is_empty() || lookup_values.len() != return_values.len() {
                    return fail(ExcelError::Value);
                }
                let if_not_found = args.get(3).map(|_| arg_value(args, 3));
                let match_mode = match arg_number(args, 4) {
                    Ok(value) => value.unwrap_or(0.0).round() as i32,
                    Err(error) => return fail(error),
                };
                let search_mode = match arg_number(args, 5) {
                    Ok(value) => value.unwrap_or(1.0).round() as i32,
                    Err(error) => return fail(error),
                };
                let indices: Vec<usize> = if search_mode == -1 {
                    (0..lookup_values.len()).rev().collect()
                } else {
                    (0..lookup_values.len()).collect()
                };
                let mut exact = None;
                for index in indices {
                    if values_equal(&lookup_values[index], &lookup) {
                        exact = Some(index);
                        break;
                    }
                }
                let found = if exact.is_some() {
                    exact
                } else {
                    match match_mode {
                        -1 => {
                            let mut best: Option<(usize, f64)> = None;
                            for (index, value) in lookup_values.iter().enumerate() {
                                if compare_values(value, &lookup).is_ok_and(|o| o == Ordering::Less)
                                {
                                    let number = value.to_number().unwrap_or(f64::NEG_INFINITY);
                                    if best.is_none_or(|(_, current)| number > current) {
                                        best = Some((index, number));
                                    }
                                }
                            }
                            best.map(|(index, _)| index)
                        }
                        1 => {
                            let mut best: Option<(usize, f64)> = None;
                            for (index, value) in lookup_values.iter().enumerate() {
                                if compare_values(value, &lookup)
                                    .is_ok_and(|o| o == Ordering::Greater)
                                {
                                    let number = value.to_number().unwrap_or(f64::INFINITY);
                                    if best.is_none_or(|(_, current)| number < current) {
                                        best = Some((index, number));
                                    }
                                }
                            }
                            best.map(|(index, _)| index)
                        }
                        _ => None,
                    }
                };
                match found {
                    Some(index) => Ok(return_values[index].clone()),
                    None => Ok(if_not_found.unwrap_or(Value::Error(ExcelError::NotAvailable))),
                }
            }
            "TRIM" => match arg_value(args, 0).to_text() {
                Ok(text) => Ok(Value::Text(
                    text.split_whitespace().collect::<Vec<_>>().join(" "),
                )),
                Err(error) => fail(error),
            },
            "UPPER" | "LOWER" => match arg_value(args, 0).to_text() {
                Ok(text) => Ok(Value::Text(if name == "UPPER" {
                    text.to_uppercase()
                } else {
                    text.to_lowercase()
                })),
                Err(error) => fail(error),
            },
            "CONCAT" => match flatten_values(args) {
                Ok(values) => {
                    let mut out = String::new();
                    for value in values {
                        match value.to_text() {
                            Ok(text) => out.push_str(&text),
                            Err(error) => return fail(error),
                        }
                    }
                    Ok(Value::Text(out))
                }
                Err(error) => fail(error),
            },
            "TEXTJOIN" => {
                if args.len() < 3 {
                    return Err(FormulaError::Parse(
                        "TEXTJOIN needs delimiter, ignore_empty and values".to_owned(),
                    ));
                }
                let delimiter = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let ignore_empty = match arg_value(args, 1).truthy() {
                    Ok(value) => value,
                    Err(error) => return fail(error),
                };
                match flatten_values(&args[2..]) {
                    Ok(values) => {
                        let mut parts = Vec::new();
                        for value in values {
                            let text = match value.to_text() {
                                Ok(text) => text,
                                Err(error) => return fail(error),
                            };
                            if ignore_empty && text.is_empty() {
                                continue;
                            }
                            parts.push(text);
                        }
                        Ok(Value::Text(parts.join(&delimiter)))
                    }
                    Err(error) => fail(error),
                }
            }
            "SUBSTITUTE" => {
                if args.len() < 3 {
                    return Err(FormulaError::Parse(
                        "SUBSTITUTE needs text, old_text and new_text".to_owned(),
                    ));
                }
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let old = match arg_value(args, 1).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let new = match arg_value(args, 2).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let instance = match arg_number(args, 3) {
                    Ok(value) => value.map(|value| value.trunc() as i64),
                    Err(error) => return fail(error),
                };
                if old.is_empty() {
                    return Ok(Value::Text(text));
                }
                if let Some(instance) = instance {
                    if instance < 1 {
                        return fail(ExcelError::Value);
                    }
                    let mut count = 0i64;
                    let mut result = String::new();
                    let mut rest = text.as_str();
                    while let Some(index) = rest.find(&old) {
                        result.push_str(&rest[..index]);
                        count += 1;
                        if count == instance {
                            result.push_str(&new);
                            result.push_str(&rest[index + old.len()..]);
                            return Ok(Value::Text(result));
                        }
                        result.push_str(&old);
                        rest = &rest[index + old.len()..];
                    }
                    Ok(Value::Text(text))
                } else {
                    Ok(Value::Text(text.replace(&old, &new)))
                }
            }
            "FIND" | "SEARCH" => {
                if args.len() < 2 {
                    return Err(FormulaError::Parse(format!(
                        "{name} needs find_text and within_text"
                    )));
                }
                let needle = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let haystack = match arg_value(args, 1).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let start = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(1.0).trunc().max(1.0) as usize,
                    Err(error) => return fail(error),
                };
                let position =
                    wildcard_search_position(&haystack, &needle, start, name == "SEARCH");
                match position {
                    Some(position) => Ok(Value::Number(position as f64)),
                    None => fail(ExcelError::Value),
                }
            }
            "EXACT" => {
                let left = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let right = match arg_value(args, 1).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                Ok(Value::Bool(left == right))
            }
            "REPT" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let count = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0).trunc().max(0.0) as usize,
                    Err(error) => return fail(error),
                };
                if count.saturating_mul(text.chars().count()) > 32_767 {
                    return fail(ExcelError::Value);
                }
                Ok(Value::Text(text.repeat(count)))
            }
            "TEXTBEFORE" | "TEXTAFTER" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let delimiter = match arg_value(args, 1).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let instance = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(1.0).trunc() as i64,
                    Err(error) => return fail(error),
                };
                if instance == 0 {
                    return fail(ExcelError::Value);
                }
                let match_mode = match arg_number(args, 3) {
                    Ok(value) => value.unwrap_or(0.0).trunc() as i32,
                    Err(error) => return fail(error),
                };
                if delimiter.is_empty() {
                    return Ok(Value::Text(if name == "TEXTBEFORE" {
                        String::new()
                    } else {
                        text
                    }));
                }
                let occurrences = delimiter_occurrences(&text, &delimiter, match_mode == 1);
                let picked = if instance > 0 {
                    occurrences.get((instance - 1) as usize).copied()
                } else {
                    occurrences
                        .len()
                        .checked_sub((-instance) as usize)
                        .and_then(|index| occurrences.get(index).copied())
                };
                match picked {
                    Some(char_index) => {
                        let chars: Vec<char> = text.chars().collect();
                        let delimiter_len = delimiter.chars().count();
                        let result = if name == "TEXTBEFORE" {
                            chars[..char_index].iter().collect()
                        } else {
                            chars[(char_index + delimiter_len).min(chars.len())..]
                                .iter()
                                .collect()
                        };
                        Ok(Value::Text(result))
                    }
                    None if args.len() >= 6 => Ok(arg_value(args, 5)),
                    None => fail(ExcelError::NotAvailable),
                }
            }
            "VALUE" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                match parse_value_text(&text) {
                    Ok(number) => Ok(Value::finite(number)),
                    Err(error) => fail(error),
                }
            }
            "NUMBERVALUE" => {
                let text = match arg_value(args, 0).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                let decimal = match args.get(1) {
                    Some(_) => match arg_value(args, 1).to_text() {
                        Ok(text) => text,
                        Err(error) => return fail(error),
                    },
                    None => ".".to_owned(),
                };
                let group = match args.get(2) {
                    Some(_) => match arg_value(args, 2).to_text() {
                        Ok(text) => text,
                        Err(error) => return fail(error),
                    },
                    None => ",".to_owned(),
                };
                match parse_numbervalue_text(&text, &decimal, &group) {
                    Ok(number) => Ok(Value::finite(number)),
                    Err(error) => fail(error),
                }
            }
            "TIME" => {
                let hour = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let minute = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                let second = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                match time_fraction(hour, minute, second) {
                    Ok(fraction) => Ok(Value::finite(fraction)),
                    Err(error) => fail(error),
                }
            }
            "HOUR" | "MINUTE" | "SECOND" => {
                let serial = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0),
                    Err(error) => return fail(error),
                };
                if serial < 0.0 {
                    return fail(ExcelError::Num);
                }
                let total = ((serial - serial.floor()) * 86_400.0).round() as i64 % 86_400;
                let value = match name {
                    "HOUR" => total / 3600,
                    "MINUTE" => (total % 3600) / 60,
                    _ => total % 60,
                };
                Ok(Value::Number(value as f64))
            }
            "TODAY" | "NOW" => {
                let Some(seconds) = current_epoch_seconds() else {
                    return fail(ExcelError::Value);
                };
                let days = seconds.div_euclid(86_400);
                let (year, month, day) = civil_from_days(days);
                let serial = date_to_serial(year, month, day, self.date_1904) as f64;
                if name == "TODAY" {
                    Ok(Value::Number(serial))
                } else {
                    let fraction = seconds.rem_euclid(86_400) as f64 / 86_400.0;
                    Ok(Value::finite(serial + fraction))
                }
            }
            "TEXT" => {
                let value = arg_value(args, 0);
                if let Value::Error(error) = value {
                    return fail(error);
                }
                let format = match arg_value(args, 1).to_text() {
                    Ok(text) => text,
                    Err(error) => return fail(error),
                };
                Ok(Value::Text(format_text(&value, &format, self.date_1904)))
            }
            "COUNTBLANK" | "COUNTA" => {
                let mut count = 0usize;
                for arg in args {
                    match arg {
                        Arg::Value(value) => {
                            if is_blank_value(value) == (name == "COUNTBLANK") {
                                count += 1;
                            }
                        }
                        Arg::Range { values, .. } => {
                            count += values
                                .iter()
                                .filter(|value| is_blank_value(value) == (name == "COUNTBLANK"))
                                .count();
                        }
                    }
                }
                Ok(Value::Number(count as f64))
            }
            "DATE" => {
                let year = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(1900.0).trunc() as i64,
                    Err(error) => return fail(error),
                };
                let month = match arg_number(args, 1) {
                    Ok(value) => value.unwrap_or(1.0).trunc() as i64,
                    Err(error) => return fail(error),
                };
                let day = match arg_number(args, 2) {
                    Ok(value) => value.unwrap_or(1.0).trunc() as i64,
                    Err(error) => return fail(error),
                };
                let year = if (0..1900).contains(&year) {
                    year + 1900
                } else {
                    year
                };
                if !(1900..=9999).contains(&year) {
                    return fail(ExcelError::Num);
                }
                let total_months = (year - 1900) * 12 + (month - 1);
                let normalized_year = 1900 + total_months.div_euclid(12);
                let normalized_month = total_months.rem_euclid(12) + 1;
                let days = days_from_civil(normalized_year, normalized_month, 1) + (day - 1);
                let (result_year, result_month, result_day) = civil_from_days(days);
                let serial = date_to_serial(result_year, result_month, result_day, self.date_1904);
                Ok(Value::Number(serial as f64))
            }
            "YEAR" | "MONTH" | "DAY" => {
                let serial = match arg_number(args, 0) {
                    Ok(value) => value.unwrap_or(0.0).trunc() as i64,
                    Err(error) => return fail(error),
                };
                if serial < 0 {
                    return fail(ExcelError::Num);
                }
                let (year, month, day) = serial_to_date(serial, self.date_1904);
                Ok(Value::Number(match name {
                    "YEAR" => year,
                    "MONTH" => month,
                    _ => day,
                } as f64))
            }
            other => Err(FormulaError::Unknown(format!("function {other}"))),
        }
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    (year + if month <= 2 { 1 } else { 0 }, month, day)
}

fn date_to_serial(year: i64, month: i64, day: i64, date_1904: bool) -> i64 {
    let days = days_from_civil(year, month, day);
    if date_1904 {
        return days - days_from_civil(1904, 1, 1);
    }
    let epoch = days_from_civil(1899, 12, 30);
    let serial = days - epoch;
    if serial <= 60 { serial - 1 } else { serial }
}

fn serial_to_date(serial: i64, date_1904: bool) -> (i64, i64, i64) {
    if date_1904 {
        return civil_from_days(days_from_civil(1904, 1, 1) + serial);
    }
    if serial == 60 {
        return (1900, 2, 29);
    }
    let epoch = days_from_civil(1899, 12, 30);
    let days = if serial < 60 {
        epoch + serial + 1
    } else {
        epoch + serial
    };
    civil_from_days(days)
}

fn is_blank_value(value: &Value) -> bool {
    matches!(value, Value::Text(text) if text.is_empty())
}

fn wildcard_search_position(
    haystack: &str,
    pattern: &str,
    start: usize,
    case_insensitive: bool,
) -> Option<usize> {
    let chars: Vec<char> = haystack.chars().collect();
    if start == 0 || start > chars.len() + 1 {
        return None;
    }
    let (haystack_chars, pattern) = if case_insensitive {
        (
            haystack.to_lowercase().chars().collect::<Vec<char>>(),
            pattern.to_lowercase(),
        )
    } else {
        (chars.clone(), pattern.to_owned())
    };
    let start_index = start - 1;
    for index in start_index..chars.len() {
        for end in index + 1..=chars.len() {
            let candidate: String = haystack_chars[index..end].iter().collect();
            if wildcard_match(&pattern, &candidate) {
                return Some(index + 1);
            }
        }
    }
    None
}

fn delimiter_occurrences(text: &str, delimiter: &str, case_insensitive: bool) -> Vec<usize> {
    let chars: Vec<char> = text.chars().collect();
    let delim: Vec<char> = delimiter.chars().collect();
    if delim.is_empty() || delim.len() > chars.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for index in 0..=chars.len() - delim.len() {
        let matches = (0..delim.len()).all(|offset| {
            let left = chars[index + offset];
            let right = delim[offset];
            if case_insensitive {
                left.to_lowercase().eq(right.to_lowercase())
            } else {
                left == right
            }
        });
        if matches {
            out.push(index);
        }
    }
    out
}

fn parse_value_text(text: &str) -> Result<f64, ExcelError> {
    let mut cleaned = text.trim().to_owned();
    if cleaned.is_empty() {
        return Err(ExcelError::Value);
    }
    let percent = cleaned.ends_with('%');
    if percent {
        cleaned.pop();
    }
    let cleaned: String = cleaned
        .chars()
        .filter(|ch| !matches!(ch, ',' | '$' | '¥' | '￥') && !ch.is_whitespace())
        .collect();
    let number = cleaned.parse::<f64>().map_err(|_| ExcelError::Value)?;
    Ok(if percent { number / 100.0 } else { number })
}

fn parse_numbervalue_text(text: &str, decimal: &str, group: &str) -> Result<f64, ExcelError> {
    let mut cleaned = text.trim().to_owned();
    if cleaned.is_empty() {
        return Err(ExcelError::Value);
    }
    let percent = cleaned.ends_with('%');
    if percent {
        cleaned.pop();
    }
    let cleaned: String = cleaned.chars().filter(|ch| !ch.is_whitespace()).collect();
    let cleaned = if group.is_empty() {
        cleaned
    } else {
        cleaned.replace(group, "")
    };
    let cleaned = if decimal.is_empty() || decimal == "." {
        cleaned
    } else {
        cleaned.replace(decimal, ".")
    };
    let number = cleaned.parse::<f64>().map_err(|_| ExcelError::Value)?;
    Ok(if percent { number / 100.0 } else { number })
}

fn time_fraction(hour: f64, minute: f64, second: f64) -> Result<f64, ExcelError> {
    let total = hour.trunc() * 3600.0 + minute.trunc() * 60.0 + second.trunc();
    if total < 0.0 || !total.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(total.rem_euclid(86_400.0) / 86_400.0)
}

fn current_epoch_seconds() -> Option<i64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs() as i64)
}

fn split_format_sections(format: &str) -> Vec<String> {
    let mut sections = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut in_brackets = false;
    for ch in format.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            '[' if !in_quotes => {
                in_brackets = true;
                current.push(ch);
            }
            ']' if !in_quotes => {
                in_brackets = false;
                current.push(ch);
            }
            ';' if !in_quotes && !in_brackets => {
                sections.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    sections.push(current);
    sections
}

fn strip_format_brackets(section: &str) -> String {
    let mut out = String::new();
    let mut in_quotes = false;
    let mut in_brackets = false;
    for ch in section.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                if !in_brackets {
                    out.push(ch);
                }
            }
            '[' if !in_quotes => in_brackets = true,
            ']' if !in_quotes => in_brackets = false,
            _ if !in_brackets => out.push(ch),
            _ => {}
        }
    }
    out
}

fn format_condition(section: &str) -> Option<(String, f64)> {
    let trimmed = section.trim_start();
    let rest = trimmed.strip_prefix('[')?;
    let end = rest.find(']')?;
    let content = &rest[..end];
    let (operator, value) = if let Some(value) = content.strip_prefix(">=") {
        (">=", value)
    } else if let Some(value) = content.strip_prefix("<=") {
        ("<=", value)
    } else if let Some(value) = content.strip_prefix("<>") {
        ("<>", value)
    } else if let Some(value) = content.strip_prefix('>') {
        (">", value)
    } else if let Some(value) = content.strip_prefix('<') {
        ("<", value)
    } else {
        let value = content.strip_prefix('=')?;
        ("=", value)
    };
    let threshold = value.trim().parse::<f64>().ok()?;
    Some((operator.to_owned(), threshold))
}

fn condition_matches(operator: &str, threshold: f64, value: f64) -> bool {
    match operator {
        "=" => (value - threshold).abs() < 1e-9,
        "<>" => (value - threshold).abs() >= 1e-9,
        ">" => value > threshold,
        "<" => value < threshold,
        ">=" => value >= threshold,
        "<=" => value <= threshold,
        _ => false,
    }
}

fn select_format_section(sections: &[String], value: &Value) -> String {
    if sections.is_empty() {
        return String::new();
    }
    match value {
        Value::Number(number) => {
            let has_condition = sections
                .iter()
                .any(|section| format_condition(section).is_some());
            if has_condition {
                if let Some(section) = sections.iter().find(|section| {
                    format_condition(section).is_some_and(|(operator, threshold)| {
                        condition_matches(&operator, threshold, *number)
                    })
                }) {
                    return section.clone();
                }
                if let Some(section) = sections
                    .iter()
                    .find(|section| format_condition(section).is_none())
                {
                    return section.clone();
                }
                return sections[0].clone();
            }
            if sections.len() >= 2 && *number < 0.0 {
                return sections[1].clone();
            }
            if sections.len() >= 3 && *number == 0.0 {
                return sections[2].clone();
            }
            sections[0].clone()
        }
        Value::Text(_) if sections.len() >= 4 => sections[3].clone(),
        _ => sections[0].clone(),
    }
}

fn format_code_only(section: &str) -> String {
    let mut out = String::new();
    let mut in_quotes = false;
    let mut in_brackets = false;
    for ch in section.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '[' if !in_quotes => in_brackets = true,
            ']' if !in_quotes => in_brackets = false,
            _ if !in_quotes && !in_brackets => out.push(ch),
            _ => {}
        }
    }
    out
}

fn extract_ampm(format: &str) -> (String, Option<bool>) {
    let chars: Vec<char> = format.chars().collect();
    let mut out = String::new();
    let mut in_quotes = false;
    let mut style = None;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '"' {
            in_quotes = !in_quotes;
            out.push(ch);
            index += 1;
            continue;
        }
        if !in_quotes {
            let remaining: String = chars[index..].iter().collect();
            let upper = remaining.to_ascii_uppercase();
            if upper.starts_with("AM/PM") {
                style = Some(true);
                index += 5;
                continue;
            }
            if upper.starts_with("A/P") {
                style = Some(false);
                index += 3;
                continue;
            }
        }
        out.push(ch);
        index += 1;
    }
    (out, style)
}

fn apply_scaling(format: &str) -> (String, f64) {
    let chars: Vec<char> = format.chars().collect();
    let mut in_quotes = false;
    let mut last_digit: Option<usize> = None;
    for (index, ch) in chars.iter().enumerate() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '0' | '#' | '?' if !in_quotes => last_digit = Some(index),
            _ => {}
        }
    }
    let Some(last_digit) = last_digit else {
        return (format.to_owned(), 1.0);
    };
    let mut in_quotes = false;
    let mut scaling = 0usize;
    let mut remove = vec![false; chars.len()];
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if !in_quotes && index > last_digit && *ch == ',' {
            scaling += 1;
            remove[index] = true;
        }
    }
    if scaling == 0 {
        return (format.to_owned(), 1.0);
    }
    let cleaned: String = chars
        .iter()
        .enumerate()
        .filter(|(index, _)| !remove[*index])
        .map(|(_, ch)| *ch)
        .collect();
    (cleaned, 1000f64.powi(scaling as i32))
}

fn split_literals_and_code(format: &str) -> (String, String, String) {
    let mut code = String::new();
    let mut prefix = String::new();
    let mut suffix = String::new();
    let mut literal = String::new();
    let mut in_quotes = false;
    let mut seen_placeholder = false;
    let flush =
        |literal: &mut String, seen_placeholder: bool, prefix: &mut String, suffix: &mut String| {
            if literal.is_empty() {
                return;
            }
            if seen_placeholder {
                suffix.push_str(literal);
            } else {
                prefix.push_str(literal);
            }
            literal.clear();
        };
    for ch in format.chars() {
        if ch == '"' {
            if in_quotes {
                flush(&mut literal, seen_placeholder, &mut prefix, &mut suffix);
            }
            in_quotes = !in_quotes;
            continue;
        }
        if in_quotes {
            literal.push(ch);
            continue;
        }
        if matches!(ch, '0' | '#' | '?') {
            seen_placeholder = true;
            code.push(ch);
        } else {
            code.push(ch);
        }
    }
    flush(&mut literal, seen_placeholder, &mut prefix, &mut suffix);
    (code, prefix, suffix)
}

fn format_text_number(number: f64, format: &str) -> String {
    let (code, prefix, suffix) = split_literals_and_code(format);
    let has_placeholder = code.chars().any(|ch| matches!(ch, '0' | '#' | '?'));
    if !has_placeholder {
        return format!("{prefix}{suffix}");
    }
    let parsed = crate::parse_number_format(&code);
    let formatted = crate::format_number(&number.to_string(), &parsed);
    format!("{prefix}{formatted}{suffix}")
}

fn format_text(value: &Value, format: &str, date_1904: bool) -> String {
    let sections = split_format_sections(format);
    let selected = select_format_section(&sections, value);
    let selected = strip_format_brackets(&selected);
    if matches!(value, Value::Text(_)) && selected.contains('@') {
        return value.to_cell_string();
    }
    let (selected, ampm) = extract_ampm(&selected);
    let code = format_code_only(&selected);
    let lowered = code.to_ascii_lowercase();
    let is_date = ampm.is_some()
        || lowered
            .chars()
            .any(|ch| matches!(ch, 'y' | 'm' | 'd' | 'h' | 's'));
    let is_scientific = !is_date && (code.contains('E') || code.contains('e'));
    match value {
        Value::Number(number) => {
            if is_date {
                if *number < 0.0 {
                    return "#NUM!".to_owned();
                }
                let serial = number.trunc() as i64;
                let fraction = number - number.trunc();
                let (year, month, day) = serial_to_date(serial, date_1904);
                let total_seconds = ((fraction * 86400.0).round() as i64).rem_euclid(86400);
                let mut hour = total_seconds / 3600;
                let suffix = ampm.map(|long| {
                    let suffix = if hour < 12 {
                        if long { "AM" } else { "A" }
                    } else if long {
                        "PM"
                    } else {
                        "P"
                    };
                    hour %= 12;
                    if hour == 0 {
                        hour = 12;
                    }
                    suffix
                });
                let mut out = format_datetime(
                    year,
                    month,
                    day,
                    hour,
                    (total_seconds % 3600) / 60,
                    total_seconds % 60,
                    &selected,
                );
                if let Some(suffix) = suffix {
                    out.push_str(suffix);
                }
                out
            } else if is_scientific {
                format_scientific(*number, &selected)
            } else {
                let (scaled_format, divisor) = apply_scaling(&selected);
                let value = if divisor == 1.0 {
                    *number
                } else {
                    *number / divisor
                };
                format_text_number(value, &scaled_format)
            }
        }
        Value::Text(text) => {
            if selected.contains('@') || selected.is_empty() {
                text.clone()
            } else {
                format_text_number(0.0, &selected)
            }
        }
        Value::Bool(value) => {
            if *value {
                "TRUE".to_owned()
            } else {
                "FALSE".to_owned()
            }
        }
        Value::Error(error) => error.as_str().to_owned(),
    }
}

enum DateTimeSegment {
    Literal(char),
    Field(char, usize),
}

fn format_datetime(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    format: &str,
) -> String {
    let chars: Vec<char> = format.chars().collect();
    let mut segments = Vec::new();
    let mut index = 0usize;
    let mut in_quotes = false;
    let mut in_brackets = false;
    while index < chars.len() {
        let raw = chars[index];
        if raw == '"' {
            in_quotes = !in_quotes;
            index += 1;
            continue;
        }
        if raw == '[' && !in_quotes {
            in_brackets = true;
            index += 1;
            continue;
        }
        if raw == ']' && !in_quotes {
            in_brackets = false;
            index += 1;
            continue;
        }
        if in_brackets {
            index += 1;
            continue;
        }
        let ch = raw.to_ascii_lowercase();
        if !in_quotes && matches!(ch, 'y' | 'm' | 'd' | 'h' | 's') {
            let start = index;
            while index < chars.len() && chars[index].to_ascii_lowercase() == ch {
                index += 1;
            }
            segments.push(DateTimeSegment::Field(ch, index - start));
        } else {
            segments.push(DateTimeSegment::Literal(raw));
            index += 1;
        }
    }
    let has_time = segments
        .iter()
        .any(|segment| matches!(segment, DateTimeSegment::Field('h' | 's', _)));
    let mut out = String::new();
    for (position, segment) in segments.iter().enumerate() {
        match *segment {
            DateTimeSegment::Literal(ch) => out.push(ch),
            DateTimeSegment::Field('y', len) => {
                if len >= 4 {
                    out.push_str(&format!("{year:04}"));
                } else {
                    out.push_str(&format!("{:02}", year.rem_euclid(100)));
                }
            }
            DateTimeSegment::Field('m', len) => {
                let prev_field =
                    segments[..position]
                        .iter()
                        .rev()
                        .find_map(|segment| match segment {
                            DateTimeSegment::Field(ch, _) => Some(*ch),
                            DateTimeSegment::Literal(_) => None,
                        });
                let next_field =
                    segments[position + 1..]
                        .iter()
                        .find_map(|segment| match segment {
                            DateTimeSegment::Field(ch, _) => Some(*ch),
                            DateTimeSegment::Literal(_) => None,
                        });
                let is_minute = has_time
                    && (matches!(prev_field, Some('h' | 's'))
                        || matches!(next_field, Some('h' | 's')));
                let value = if is_minute { minute } else { month };
                if len >= 2 {
                    out.push_str(&format!("{value:02}"));
                } else {
                    out.push_str(&value.to_string());
                }
            }
            DateTimeSegment::Field('d', len) => {
                if len >= 2 {
                    out.push_str(&format!("{day:02}"));
                } else {
                    out.push_str(&day.to_string());
                }
            }
            DateTimeSegment::Field('h', len) => {
                if len >= 2 {
                    out.push_str(&format!("{hour:02}"));
                } else {
                    out.push_str(&hour.to_string());
                }
            }
            DateTimeSegment::Field('s', len) => {
                if len >= 2 {
                    out.push_str(&format!("{second:02}"));
                } else {
                    out.push_str(&second.to_string());
                }
            }
            DateTimeSegment::Field(_, _) => {}
        }
    }
    out
}

fn format_scientific(number: f64, format: &str) -> String {
    let e_position = format.find(['E', 'e']).unwrap_or(format.len());
    let mantissa_format = &format[..e_position];
    let exponent_format = format.get(e_position + 1..).unwrap_or("");
    let uppercase = format
        .get(e_position..)
        .is_some_and(|suffix| suffix.starts_with('E'));
    let decimals = crate::parse_number_format(mantissa_format).decimals;
    let mut exponent = if number == 0.0 {
        0
    } else {
        number.abs().log10().floor() as i32
    };
    let mut mantissa = if number == 0.0 {
        0.0
    } else {
        number / 10f64.powi(exponent)
    };
    let rounded = format!("{mantissa:.decimals$}")
        .parse::<f64>()
        .unwrap_or(mantissa);
    if rounded.abs() >= 10.0 {
        mantissa /= 10.0;
        exponent += 1;
    }
    let mut text = format!("{mantissa:.decimals$}");
    if text.starts_with('-') && text[1..].chars().all(|ch| ch == '0' || ch == '.') {
        text.remove(0);
    }
    let exponent_width = exponent_format
        .chars()
        .filter(|ch| *ch == '0')
        .count()
        .max(1);
    let sign = if exponent < 0 {
        "-"
    } else if exponent_format.starts_with('+') {
        "+"
    } else {
        ""
    };
    let e_char = if uppercase { 'E' } else { 'e' };
    format!(
        "{text}{e_char}{sign}{:0width$}",
        exponent.abs(),
        width = exponent_width
    )
}

/// Result of evaluating an array-capable formula.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayResult {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// Row-major values.
    pub values: Vec<Value>,
}

impl ArrayResult {
    fn scalar(value: Value) -> Self {
        Self {
            rows: 1,
            cols: 1,
            values: vec![value],
        }
    }

    fn from_arg(arg: Arg) -> Self {
        match arg {
            Arg::Value(value) => Self::scalar(value),
            Arg::Range { rows, cols, values } => Self { rows, cols, values },
        }
    }
}

fn parser_for<'a>(tokens: Vec<Token>, ctx: &Context<'a>) -> Parser<'a> {
    Parser {
        tokens,
        pos: 0,
        values: ctx.values,
        formulas: ctx.formulas,
        sheets: ctx.sheets,
        sheet_order: ctx.sheet_order,
        date_1904: ctx.date_1904,
        sheet_key: ctx.sheet.map(str::to_ascii_uppercase),
        visiting: Vec::new(),
    }
}

fn eval_scalar_tokens(tokens: Vec<Token>, ctx: &Context<'_>) -> Result<Value, FormulaError> {
    let mut parser = parser_for(tokens, ctx);
    let value = parser.parse_expr()?;
    if parser.pos != parser.tokens.len() {
        return Err(FormulaError::Parse("trailing tokens".to_owned()));
    }
    Ok(value)
}

fn matching_paren(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::LParen | Token::LBrace => depth += 1,
            Token::RParen | Token::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_outer_parens(mut tokens: &[Token]) -> &[Token] {
    loop {
        if tokens.len() >= 2
            && matches!(tokens.first(), Some(Token::LParen))
            && matching_paren(tokens, 0) == Some(tokens.len() - 1)
        {
            tokens = &tokens[1..tokens.len() - 1];
        } else {
            return tokens;
        }
    }
}

fn operator_precedence(op: &str) -> u8 {
    match op {
        "=" | "<>" | "<" | ">" | "<=" | ">=" => 1,
        "&" => 2,
        "+" | "-" => 3,
        "*" | "/" => 4,
        "^" => 5,
        _ => 0,
    }
}

fn split_top_level_operator(tokens: &[Token]) -> Option<(usize, String)> {
    let mut depth = 0usize;
    let mut best: Option<(usize, String, u8)> = None;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::LParen | Token::LBrace => {
                depth += 1;
                continue;
            }
            Token::RParen | Token::RBrace => {
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        if depth != 0 {
            continue;
        }
        let Token::Op(op) = token else {
            continue;
        };
        let precedence = operator_precedence(op);
        if precedence == 0 {
            continue;
        }
        if index == 0 {
            continue;
        }
        if matches!(
            tokens.get(index - 1),
            Some(
                Token::Op(_)
                    | Token::Comma
                    | Token::Semicolon
                    | Token::LParen
                    | Token::LBrace
                    | Token::Colon
                    | Token::Bang
            )
        ) {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(_, _, best_prec)| precedence <= *best_prec)
        {
            best = Some((index, op.clone(), precedence));
        }
    }
    best.map(|(index, op, _)| (index, op))
}

fn split_top_level_args(tokens: &[Token]) -> Vec<&[Token]> {
    let mut args = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::LParen | Token::LBrace => depth += 1,
            Token::RParen | Token::RBrace => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                args.push(&tokens[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    args.push(&tokens[start..]);
    args
}

fn value_type_tag(value: &Value) -> u8 {
    match value {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
    }
}

fn apply_binary_value(op: &str, left: &Value, right: &Value) -> Value {
    match op {
        "=" | "<>" | "<" | ">" | "<=" | ">=" => match compare_values(left, right) {
            Ok(ordering) => Value::Bool(match op {
                "=" => ordering == Ordering::Equal,
                "<>" => ordering != Ordering::Equal,
                "<" => ordering == Ordering::Less,
                ">" => ordering == Ordering::Greater,
                "<=" => ordering != Ordering::Greater,
                ">=" => ordering != Ordering::Less,
                _ => false,
            }),
            Err(error) => Value::Error(error),
        },
        "&" => match (left.to_text(), right.to_text()) {
            (Ok(a), Ok(b)) => Value::Text(format!("{a}{b}")),
            (Err(error), _) | (_, Err(error)) => Value::Error(error),
        },
        "+" | "-" | "*" | "/" | "^" => match (left.to_number(), right.to_number()) {
            (Ok(a), Ok(b)) => match op {
                "+" => Value::finite(a + b),
                "-" => Value::finite(a - b),
                "*" => Value::finite(a * b),
                "/" => {
                    if b == 0.0 {
                        Value::Error(ExcelError::DivisionByZero)
                    } else {
                        Value::finite(a / b)
                    }
                }
                _ => Value::finite(a.powf(b)),
            },
            (Err(error), _) | (_, Err(error)) => Value::Error(error),
        },
        _ => Value::Error(ExcelError::Value),
    }
}

fn apply_binary_arrays(op: &str, left: ArrayResult, right: ArrayResult) -> ArrayResult {
    let left_scalar = left.rows == 1 && left.cols == 1;
    let right_scalar = right.rows == 1 && right.cols == 1;
    let (rows, cols) = if left_scalar {
        (right.rows, right.cols)
    } else if right_scalar || (left.rows == right.rows && left.cols == right.cols) {
        (left.rows, left.cols)
    } else {
        return ArrayResult::scalar(Value::Error(ExcelError::Value));
    };
    let mut values = Vec::with_capacity(rows.saturating_mul(cols));
    for row in 0..rows {
        for col in 0..cols {
            let left_value = if left_scalar {
                &left.values[0]
            } else {
                &left.values[row * left.cols + col]
            };
            let right_value = if right_scalar {
                &right.values[0]
            } else {
                &right.values[row * right.cols + col]
            };
            values.push(apply_binary_value(op, left_value, right_value));
        }
    }
    ArrayResult { rows, cols, values }
}

fn transpose_array(array: ArrayResult) -> ArrayResult {
    let mut values = Vec::with_capacity(array.values.len());
    for col in 0..array.cols {
        for row in 0..array.rows {
            values.push(array.values[row * array.cols + col].clone());
        }
    }
    ArrayResult {
        rows: array.cols,
        cols: array.rows,
        values,
    }
}

fn array_scalar_arg(
    args: &[&[Token]],
    index: usize,
    ctx: &Context<'_>,
    default: f64,
) -> Result<f64, FormulaError> {
    let Some(tokens) = args.get(index) else {
        return Ok(default);
    };
    if tokens.is_empty() {
        return Ok(default);
    }
    let value = eval_scalar_tokens(tokens.to_vec(), ctx)?;
    match value.to_number() {
        Ok(number) => Ok(number),
        Err(error) => Err(FormulaError::Parse(format!(
            "array argument is not numeric: {}",
            error.as_str()
        ))),
    }
}

fn is_array_function(name: &str) -> bool {
    matches!(name, "SEQUENCE" | "FILTER" | "SORT" | "UNIQUE")
}

fn eval_array_function(
    name: &str,
    args: &[&[Token]],
    ctx: &Context<'_>,
) -> Result<ArrayResult, FormulaError> {
    match name {
        "SEQUENCE" => {
            if args.is_empty() {
                return Err(FormulaError::Parse("SEQUENCE needs rows".to_owned()));
            }
            let rows = array_scalar_arg(args, 0, ctx, 1.0)?.trunc();
            let cols = array_scalar_arg(args, 1, ctx, 1.0)?.trunc();
            let start = array_scalar_arg(args, 2, ctx, 1.0)?;
            let step = array_scalar_arg(args, 3, ctx, 1.0)?;
            if rows < 1.0 || cols < 1.0 {
                return Ok(ArrayResult::scalar(Value::Error(ExcelError::Value)));
            }
            let rows = rows as usize;
            let cols = cols as usize;
            if rows.saturating_mul(cols) > 1_000_000 {
                return Ok(ArrayResult::scalar(Value::Error(ExcelError::Num)));
            }
            let mut values = Vec::with_capacity(rows * cols);
            for index in 0..rows * cols {
                values.push(Value::finite(start + index as f64 * step));
            }
            Ok(ArrayResult { rows, cols, values })
        }
        "FILTER" => {
            if args.len() < 2 {
                return Err(FormulaError::Parse(
                    "FILTER needs array and include".to_owned(),
                ));
            }
            let array = eval_array_expr(args[0], ctx)?;
            let include = eval_array_expr(args[1], ctx)?;
            let if_empty = args
                .get(2)
                .map(|tokens| eval_scalar_tokens(tokens.to_vec(), ctx))
                .transpose()?;
            let row_filter = include.rows == array.rows && include.cols == 1;
            let col_filter = include.rows == 1 && include.cols == array.cols;
            if !row_filter && !col_filter {
                return Ok(ArrayResult::scalar(Value::Error(ExcelError::Value)));
            }
            if row_filter {
                let mut values = Vec::new();
                let mut kept = 0usize;
                for row in 0..array.rows {
                    let flag = include.values[row].truthy().unwrap_or(false);
                    if !flag {
                        continue;
                    }
                    kept += 1;
                    values
                        .extend_from_slice(&array.values[row * array.cols..(row + 1) * array.cols]);
                }
                if kept == 0 {
                    return Ok(ArrayResult::scalar(
                        if_empty.unwrap_or(Value::Error(ExcelError::Calc)),
                    ));
                }
                return Ok(ArrayResult {
                    rows: kept,
                    cols: array.cols,
                    values,
                });
            }
            let mut values = Vec::new();
            let mut kept = 0usize;
            for col in 0..array.cols {
                let flag = include.values[col].truthy().unwrap_or(false);
                if !flag {
                    continue;
                }
                kept += 1;
                for row in 0..array.rows {
                    values.push(array.values[row * array.cols + col].clone());
                }
            }
            if kept == 0 {
                return Ok(ArrayResult::scalar(
                    if_empty.unwrap_or(Value::Error(ExcelError::Calc)),
                ));
            }
            Ok(ArrayResult {
                rows: array.rows,
                cols: kept,
                values,
            })
        }
        "SORT" => {
            if args.is_empty() {
                return Err(FormulaError::Parse("SORT needs an array".to_owned()));
            }
            let array = eval_array_expr(args[0], ctx)?;
            let sort_index = array_scalar_arg(args, 1, ctx, 1.0)?.trunc() as isize;
            let sort_order = array_scalar_arg(args, 2, ctx, 1.0)?.trunc() as isize;
            let by_col = array_scalar_arg(args, 3, ctx, 0.0)? != 0.0;
            if by_col {
                let transposed = transpose_array(array);
                let sorted = sort_array_rows(transposed, sort_index, sort_order);
                return Ok(transpose_array(sorted));
            }
            Ok(sort_array_rows(array, sort_index, sort_order))
        }
        "UNIQUE" => {
            if args.is_empty() {
                return Err(FormulaError::Parse("UNIQUE needs an array".to_owned()));
            }
            let array = eval_array_expr(args[0], ctx)?;
            let by_col = array_scalar_arg(args, 1, ctx, 0.0)? != 0.0;
            let exactly_once = array_scalar_arg(args, 2, ctx, 0.0)? != 0.0;
            if by_col {
                let transposed = transpose_array(array);
                let unique = unique_array_rows(transposed, exactly_once);
                return Ok(transpose_array(unique));
            }
            Ok(unique_array_rows(array, exactly_once))
        }
        _ => Err(FormulaError::Unknown(format!("function {name}"))),
    }
}

fn sort_array_rows(array: ArrayResult, sort_index: isize, sort_order: isize) -> ArrayResult {
    if sort_index < 1 || sort_index as usize > array.cols {
        return ArrayResult::scalar(Value::Error(ExcelError::Value));
    }
    let column = sort_index as usize - 1;
    let mut rows: Vec<Vec<Value>> = (0..array.rows)
        .map(|row| array.values[row * array.cols..(row + 1) * array.cols].to_vec())
        .collect();
    rows.sort_by(|left, right| {
        let ordering = compare_values(&left[column], &right[column]).unwrap_or(Ordering::Equal);
        if sort_order < 0 {
            ordering.reverse()
        } else {
            ordering
        }
    });
    let values = rows.into_iter().flatten().collect();
    ArrayResult {
        rows: array.rows,
        cols: array.cols,
        values,
    }
}

fn unique_array_rows(array: ArrayResult, exactly_once: bool) -> ArrayResult {
    let mut keys: Vec<String> = Vec::with_capacity(array.rows);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in 0..array.rows {
        let key = array.values[row * array.cols..(row + 1) * array.cols]
            .iter()
            .map(|value| format!("{}:{}", value_type_tag(value), value.to_cell_string()))
            .collect::<Vec<_>>()
            .join("\u{1f}");
        *counts.entry(key.clone()).or_insert(0) += 1;
        keys.push(key);
    }
    let mut seen = BTreeSet::new();
    let mut values = Vec::new();
    let mut kept = 0usize;
    for (row, key) in keys.iter().enumerate() {
        if exactly_once {
            if counts.get(key).copied().unwrap_or(0) != 1 {
                continue;
            }
        } else if !seen.insert(key.clone()) {
            continue;
        }
        kept += 1;
        values.extend_from_slice(&array.values[row * array.cols..(row + 1) * array.cols]);
    }
    ArrayResult {
        rows: kept,
        cols: array.cols,
        values,
    }
}

fn eval_array_expr(tokens: &[Token], ctx: &Context<'_>) -> Result<ArrayResult, FormulaError> {
    let tokens = strip_outer_parens(tokens);
    if tokens.is_empty() {
        return Err(FormulaError::Parse("empty formula".to_owned()));
    }
    if let Some((index, op)) = split_top_level_operator(tokens) {
        let left = eval_array_expr(&tokens[..index], ctx)?;
        let right = eval_array_expr(&tokens[index + 1..], ctx)?;
        return Ok(apply_binary_arrays(&op, left, right));
    }
    if matches!(tokens.first(), Some(Token::LBrace))
        && matching_paren(tokens, 0) == Some(tokens.len() - 1)
    {
        let mut parser = parser_for(tokens.to_vec(), ctx);
        parser.next();
        let (rows, cols, values) = parser.parse_array_body()?;
        if parser.pos == parser.tokens.len() {
            return Ok(ArrayResult { rows, cols, values });
        }
    }
    {
        let mut parser = parser_for(tokens.to_vec(), ctx);
        let range = if let Some(range) = parser.try_parse_whole_range_arg()? {
            Some(range)
        } else if let Some(range) = parser.try_parse_external_range_arg()? {
            Some(range)
        } else {
            parser.try_parse_range_arg()?
        };
        if let Some(range) = range
            && parser.pos == parser.tokens.len()
        {
            return Ok(ArrayResult::from_arg(range));
        }
    }
    if let (Some(Token::Ident(name)), Some(Token::LParen)) = (tokens.first(), tokens.get(1))
        && matching_paren(tokens, 1) == Some(tokens.len() - 1)
        && is_array_function(name)
    {
        let inner = &tokens[2..tokens.len() - 1];
        let args = split_top_level_args(inner);
        return eval_array_function(name, &args, ctx);
    }
    let value = eval_scalar_tokens(tokens.to_vec(), ctx)?;
    Ok(ArrayResult::scalar(value))
}

/// Evaluates a formula that may produce an array of values, preserving its
/// row/column shape.
pub fn evaluate_array_result(text: &str, ctx: &Context<'_>) -> Result<ArrayResult, FormulaError> {
    let formula = text.trim_start_matches('=');
    let tokens = tokenize(formula)?;
    eval_array_expr(&tokens, ctx)
}

/// Returns true when a formula uses a `TEXT` format with an explicit color
/// token such as `[Red]` or `[Color3]`. The color is stripped by the text
/// formatter and reported as a conversion loss by the XLSX reader.
#[must_use]
pub fn text_uses_color_format(formula: &str) -> bool {
    let upper = formula.to_ascii_uppercase();
    if !upper.contains("TEXT(") {
        return false;
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '[' {
            let start = index + 1;
            if let Some(offset) = chars[start..].iter().position(|ch| *ch == ']') {
                let token: String = chars[start..start + offset].iter().collect();
                let token = token.trim().to_ascii_uppercase();
                let named = matches!(
                    token.as_str(),
                    "BLACK" | "BLUE" | "CYAN" | "GREEN" | "MAGENTA" | "RED" | "WHITE" | "YELLOW"
                );
                let indexed = token.starts_with("COLOR")
                    && token[5..].chars().all(|ch| ch.is_ascii_digit())
                    && token.len() > 5;
                if named || indexed {
                    return true;
                }
                index = start + offset + 1;
                continue;
            }
        }
        index += 1;
    }
    false
}

/// Evaluates a formula to a typed value (`Number`, `Text`, `Bool`, or Excel `Error`).
pub fn evaluate_value(text: &str, ctx: &Context<'_>) -> Result<Value, FormulaError> {
    let formula = text.trim_start_matches('=');
    let tokens = tokenize(formula)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        values: ctx.values,
        formulas: ctx.formulas,
        sheets: ctx.sheets,
        sheet_order: ctx.sheet_order,
        date_1904: ctx.date_1904,
        sheet_key: ctx.sheet.map(str::to_ascii_uppercase),
        visiting: Vec::new(),
    };
    let value = parser.parse_expr()?;
    if parser.pos != parser.tokens.len() {
        return Err(FormulaError::Parse("trailing tokens".to_owned()));
    }
    Ok(value)
}

/// Evaluates a formula that may produce an array of values (array constant or
/// range at the top level); scalar expressions return a single value.
pub fn evaluate_array_value(text: &str, ctx: &Context<'_>) -> Result<Vec<Value>, FormulaError> {
    evaluate_array_result(text, ctx).map(|result| result.values)
}

/// Evaluates a formula in the context of the sheet grid (numeric result).
pub fn evaluate(text: &str, ctx: &Context<'_>) -> Result<f64, FormulaError> {
    match evaluate_value(text, ctx)? {
        Value::Number(value) if value.is_finite() => Ok(value),
        Value::Number(_) => Err(FormulaError::Unknown("non-finite result".to_owned())),
        Value::Bool(value) => Ok(if value { 1.0 } else { 0.0 }),
        Value::Text(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(0.0)
            } else {
                trimmed
                    .parse::<f64>()
                    .map_err(|_| FormulaError::Unknown(format!("non-numeric cell {text}")))
            }
        }
        Value::Error(error) => Err(FormulaError::Unknown(format!(
            "excel error {}",
            error.as_str()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(
        values: &'a BTreeMap<CellPos, String>,
        formulas: &'a BTreeMap<CellPos, String>,
    ) -> Context<'a> {
        Context {
            values,
            formulas,
            sheets: None,
            sheet_order: None,
            sheet: None,
            date_1904: false,
        }
    }

    #[test]
    fn evaluates_arithmetic_and_functions() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "2".to_owned());
        values.insert((1, 0), "3".to_owned());
        values.insert((2, 0), "4".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=1+2*3", &c), Ok(7.0));
        assert_eq!(evaluate("=SUM(A1:A3)", &c), Ok(9.0));
        assert_eq!(evaluate("=AVERAGE(A1:A3)", &c), Ok(3.0));
        assert_eq!(evaluate("=MAX(A1:A3)", &c), Ok(4.0));
        assert_eq!(evaluate("=MIN(A1:A3)", &c), Ok(2.0));
        assert_eq!(evaluate("=COUNT(A1:A3)", &c), Ok(3.0));
        assert_eq!(evaluate("=ROUND(2.567,2)", &c), Ok(2.57));
        assert_eq!(evaluate("=IF(1>0,10,20)", &c), Ok(10.0));
        assert_eq!(evaluate("=IF(1<0,10,20)", &c), Ok(20.0));
    }

    #[test]
    fn evaluates_math_and_logic_functions() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "2".to_owned());
        values.insert((1, 0), "3".to_owned());
        values.insert((2, 0), "4".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=ABS(-3.5)", &c), Ok(3.5));
        assert_eq!(evaluate("=INT(2.9)", &c), Ok(2.0));
        assert_eq!(evaluate("=MOD(10,3)", &c), Ok(1.0));
        assert_eq!(evaluate("=ROUNDUP(2.31,1)", &c), Ok(2.4));
        assert_eq!(evaluate("=ROUNDDOWN(2.39,1)", &c), Ok(2.3));
        assert_eq!(evaluate("=TRUNC(2.99)", &c), Ok(2.0));
        assert_eq!(evaluate("=SIGN(-5)", &c), Ok(-1.0));
        assert_eq!(evaluate("=SIGN(0)", &c), Ok(0.0));
        assert_eq!(evaluate("=SQRT(9)", &c), Ok(3.0));
        assert_eq!(evaluate("=POWER(2,10)", &c), Ok(1024.0));
        assert_eq!(evaluate("=EXP(0)", &c), Ok(1.0));
        assert_eq!(evaluate("=LN(1)", &c), Ok(0.0));
        assert_eq!(evaluate("=LOG10(100)", &c), Ok(2.0));
        let pi_val = evaluate("=PI()", &c);
        assert!(pi_val.is_ok(), "PI error: {pi_val:?}");
        assert_eq!(evaluate("=AND(1,1)", &c), Ok(1.0));
        assert_eq!(evaluate("=AND(1,0)", &c), Ok(0.0));
        assert_eq!(evaluate("=OR(0,1)", &c), Ok(1.0));
        assert_eq!(evaluate("=NOT(0)", &c), Ok(1.0));
        assert_eq!(evaluate("=MEDIAN(A1:A3)", &c), Ok(3.0));
        assert_eq!(evaluate("=PRODUCT(A1:A3)", &c), Ok(24.0));
        assert_eq!(evaluate("=FLOOR(7,3)", &c), Ok(6.0));
        assert_eq!(evaluate("=CEILING(7,3)", &c), Ok(9.0));
        assert_eq!(evaluate("=COUNTIF(A1:A3,3)", &c), Ok(1.0));
        assert_eq!(evaluate("=SUMIF(A1:A3,4)", &c), Ok(4.0));
        assert_eq!(evaluate("=AVERAGEIF(A1:A3,2)", &c), Ok(2.0));
        assert_eq!(evaluate("=LARGE(A1:A3,2)", &c), Ok(3.0));
        assert_eq!(evaluate("=SMALL(A1:A3,1)", &c), Ok(2.0));
        assert_eq!(evaluate("=SIN(0)", &c), Ok(0.0));
        assert_eq!(evaluate("=COS(0)", &c), Ok(1.0));
        assert_eq!(evaluate("=TAN(0)", &c), Ok(0.0));
        assert_eq!(evaluate("=DEGREES(PI())", &c), Ok(180.0));
        assert_eq!(evaluate("=RADIANS(180)", &c), Ok(std::f64::consts::PI));
        assert!(evaluate("=SQRT(-1)", &c).is_err());
        assert!(evaluate("=MOD(1,0)", &c).is_err());
        assert!(evaluate("=LN(0)", &c).is_err());
    }

    #[test]
    fn supports_absolute_references_and_scalar_sum() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "2".to_owned());
        values.insert((1, 0), "3".to_owned());
        values.insert((2, 0), "4".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=$A$1+1", &c), Ok(3.0));
        assert_eq!(evaluate("=A$2+$A3", &c), Ok(7.0));
        assert_eq!(evaluate("=SUM(A1:A3,10)", &c), Ok(19.0));
        assert_eq!(evaluate("=SUM(1,2,3)", &c), Ok(6.0));
    }

    #[test]
    fn supports_text_criteria_and_lookup_functions() {
        let mut values = BTreeMap::new();
        for row in 0..5 {
            values.insert((row, 0), (row + 1).to_string());
            values.insert((row, 2), ((row + 1) * 10).to_string());
        }
        values.insert((0, 1), "one".to_owned());
        values.insert((1, 1), "two".to_owned());
        values.insert((2, 1), "three".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=COUNTIF(A1:A5,\">2\")", &c), Ok(3.0));
        assert_eq!(evaluate("=SUMIF(A1:A5,\">3\")", &c), Ok(9.0));
        assert_eq!(
            evaluate("=SUMIFS(C1:C5,A1:A5,\">1\",A1:A5,\"<5\")", &c),
            Ok(90.0)
        );
        assert_eq!(
            evaluate("=COUNTIFS(A1:A5,\">1\",A1:A5,\"<5\")", &c),
            Ok(3.0)
        );
        assert_eq!(evaluate("=AVERAGEIFS(C1:C5,A1:A5,\">3\")", &c), Ok(45.0));
        assert_eq!(evaluate("=VLOOKUP(2,A1:C3,3,FALSE)", &c), Ok(20.0));
        assert_eq!(evaluate("=INDEX(C1:C3,2)", &c), Ok(20.0));
        assert_eq!(evaluate("=MATCH(2,A1:A3,0)", &c), Ok(2.0));
        assert_eq!(evaluate("=IFERROR(1/0,42)", &c), Ok(42.0));
        assert_eq!(evaluate("=IFERROR(2/1,42)", &c), Ok(2.0));
    }

    #[test]
    fn reports_formula_errors_instead_of_infinity() {
        let values = BTreeMap::new();
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert!(evaluate("=1/0", &c).is_err(), "division by zero must fail");
        assert!(evaluate("=0/0", &c).is_err(), "0/0 must fail");
        assert!(
            evaluate("=\"a\"+1", &c).is_err(),
            "text arithmetic must fail"
        );
    }

    #[test]
    fn value_api_handles_text_and_error_results() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "2".to_owned());
        values.insert((1, 0), "3".to_owned());
        values.insert((2, 0), "4".to_owned());
        values.insert((3, 0), "#N/A".to_owned());
        values.insert((0, 1), "apple".to_owned());
        values.insert((1, 1), "banana".to_owned());
        values.insert((2, 1), "apple".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(
            evaluate_value("=1/0", &c),
            Ok(Value::Error(ExcelError::DivisionByZero))
        );
        assert_eq!(
            evaluate_value("=1/0", &c).unwrap().to_cell_string(),
            "#DIV/0!"
        );
        assert_eq!(
            evaluate_value("=\"a\"+1", &c),
            Ok(Value::Error(ExcelError::Value))
        );
        assert_eq!(
            evaluate_value("=VLOOKUP(99,A1:B3,2,FALSE)", &c),
            Ok(Value::Error(ExcelError::NotAvailable))
        );
        assert_eq!(
            evaluate_value("=IFERROR(1/0,\"x\")", &c),
            Ok(Value::Text("x".to_owned()))
        );
        assert_eq!(
            evaluate_value("=IFERROR(VLOOKUP(99,A1:B3,2,FALSE),\"none\")", &c),
            Ok(Value::Text("none".to_owned()))
        );
        assert_eq!(
            evaluate_value("=COUNTIF(B1:B3,\"apple\")", &c),
            Ok(Value::Number(2.0))
        );
        assert_eq!(evaluate("=COUNTIF(B1:B3,\"apple\")", &c), Ok(2.0));
        assert_eq!(evaluate("=SUMIF(B1:B3,\"apple\",A1:A3)", &c), Ok(6.0));
        assert_eq!(
            evaluate_value("=VLOOKUP(3,A1:B3,2,FALSE)", &c),
            Ok(Value::Text("banana".to_owned()))
        );
        assert_eq!(
            evaluate_value("=VLOOKUP(2.5,A1:B3,2,TRUE)", &c),
            Ok(Value::Text("apple".to_owned()))
        );
        assert_eq!(
            evaluate_value("=INDEX(B1:B3,2)", &c),
            Ok(Value::Text("banana".to_owned()))
        );
        assert_eq!(
            evaluate_value("=MATCH(\"apple\",B1:B3,0)", &c),
            Ok(Value::Number(1.0))
        );
        assert_eq!(
            evaluate_value("=\"a\"&\"b\"", &c),
            Ok(Value::Text("ab".to_owned()))
        );
        assert_eq!(
            evaluate_value("=LEFT(\"pagella\",3)", &c),
            Ok(Value::Text("pag".to_owned()))
        );
        assert_eq!(
            evaluate_value("=RIGHT(\"pagella\",2)", &c),
            Ok(Value::Text("la".to_owned()))
        );
        assert_eq!(
            evaluate_value("=MID(\"pagella\",2,3)", &c),
            Ok(Value::Text("age".to_owned()))
        );
        assert_eq!(
            evaluate_value("=LEN(\"中文a\")", &c),
            Ok(Value::Number(3.0))
        );
        assert_eq!(evaluate_value("=1>0", &c), Ok(Value::Bool(true)));
        assert_eq!(evaluate("=1>0", &c), Ok(1.0));
        assert_eq!(
            evaluate_value("=(1/0)+1", &c),
            Ok(Value::Error(ExcelError::DivisionByZero))
        );
        assert_eq!(
            evaluate_value("=SUM(A1:A4)", &c),
            Ok(Value::Error(ExcelError::NotAvailable))
        );
        assert_eq!(
            evaluate_value("=(1/0)>0", &c),
            Ok(Value::Error(ExcelError::DivisionByZero))
        );
    }

    #[test]
    fn supports_scientific_notation_and_wildcard_criteria() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "apple".to_owned());
        values.insert((1, 0), "apricot".to_owned());
        values.insert((2, 0), "banana".to_owned());
        values.insert((0, 1), "2".to_owned());
        values.insert((1, 1), "3".to_owned());
        values.insert((2, 1), "4".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=1E3+1", &c), Ok(1001.0));
        assert_eq!(evaluate("=1.5E-2*100", &c), Ok(1.5));
        assert_eq!(evaluate("=COUNTIF(A1:A3,\"ap*\")", &c), Ok(2.0));
        assert_eq!(evaluate("=COUNTIF(A1:A3,\"?anana\")", &c), Ok(1.0));
        assert_eq!(evaluate("=SUMIF(A1:A3,\"ap*\",B1:B3)", &c), Ok(5.0));
        assert_eq!(evaluate("=COUNTIF(A1:A3,\"<>ap*\")", &c), Ok(1.0));
    }

    #[test]
    fn supports_new_date_and_lookup_functions() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "2".to_owned());
        values.insert((1, 0), "3".to_owned());
        values.insert((2, 0), "4".to_owned());
        values.insert((0, 1), "10".to_owned());
        values.insert((1, 1), "20".to_owned());
        values.insert((2, 1), "30".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=SUMPRODUCT(A1:A3,B1:B3)", &c), Ok(200.0));
        assert_eq!(
            evaluate_value("=IFS(A1>5,\"big\",A1>1,\"mid\",TRUE,\"small\")", &c),
            Ok(Value::Text("mid".to_owned()))
        );
        assert_eq!(evaluate("=XLOOKUP(3,A1:A3,B1:B3)", &c), Ok(20.0));
        assert_eq!(
            evaluate_value("=XLOOKUP(9,A1:A3,B1:B3,\"none\")", &c),
            Ok(Value::Text("none".to_owned()))
        );
        assert_eq!(evaluate("=DATE(2026,12,31)", &c), Ok(46387.0));
        assert_eq!(evaluate("=YEAR(46387)", &c), Ok(2026.0));
        assert_eq!(evaluate("=MONTH(46387)", &c), Ok(12.0));
        assert_eq!(evaluate("=DAY(46387)", &c), Ok(31.0));
        assert_eq!(evaluate("=DATE(2026,13,1)", &c), Ok(46388.0));
    }

    #[test]
    fn evaluates_cross_sheet_references_and_detects_cycles() {
        let mut sheet1_values = BTreeMap::new();
        sheet1_values.insert((0, 0), "2".to_owned());
        let sheet1_formulas = BTreeMap::new();
        let mut sheet2_values = BTreeMap::new();
        sheet2_values.insert((0, 0), "5".to_owned());
        sheet2_values.insert((1, 0), "7".to_owned());
        let mut sheet2_formulas = BTreeMap::new();
        sheet2_formulas.insert((0, 1), "A1*2".to_owned());
        let mut spaced_values = BTreeMap::new();
        spaced_values.insert((0, 0), "9".to_owned());
        let mut sheets = BTreeMap::new();
        sheets.insert(
            "SHEET2".to_owned(),
            SheetData {
                values: sheet2_values,
                formulas: sheet2_formulas,
            },
        );
        sheets.insert(
            "SHEET 2".to_owned(),
            SheetData {
                values: spaced_values,
                formulas: BTreeMap::new(),
            },
        );
        let c = Context {
            values: &sheet1_values,
            formulas: &sheet1_formulas,
            sheets: Some(&sheets),
            sheet_order: None,
            sheet: Some("Sheet1"),
            date_1904: false,
        };
        assert_eq!(evaluate("=Sheet2!A1+1", &c), Ok(6.0));
        assert_eq!(evaluate("=SUM(Sheet2!A1:A2)", &c), Ok(12.0));
        assert_eq!(evaluate("=Sheet2!B1+1", &c), Ok(11.0));
        assert_eq!(evaluate("='Sheet 2'!A1", &c), Ok(9.0));
        assert_eq!(evaluate("=SUM('Sheet 2'!A1:A1)", &c), Ok(9.0));

        let cycle_values = BTreeMap::new();
        let mut cycle_formulas = BTreeMap::new();
        cycle_formulas.insert((0, 0), "=Sheet2!A1".to_owned());
        let other_values = BTreeMap::new();
        let mut other_formulas = BTreeMap::new();
        other_formulas.insert((0, 0), "=Sheet1!A1".to_owned());
        let mut cycle_sheets = BTreeMap::new();
        cycle_sheets.insert(
            "SHEET1".to_owned(),
            SheetData {
                values: cycle_values.clone(),
                formulas: cycle_formulas.clone(),
            },
        );
        cycle_sheets.insert(
            "SHEET2".to_owned(),
            SheetData {
                values: other_values.clone(),
                formulas: other_formulas.clone(),
            },
        );
        let cycle = Context {
            values: &cycle_values,
            formulas: &cycle_formulas,
            sheets: Some(&cycle_sheets),
            sheet_order: None,
            sheet: Some("Sheet1"),
            date_1904: false,
        };
        assert_eq!(evaluate("=A1", &cycle), Err(FormulaError::Circular));
    }

    #[test]
    fn detects_circular_references() {
        let values = BTreeMap::new();
        let mut formulas = BTreeMap::new();
        formulas.insert((0, 0), "=B1".to_owned());
        formulas.insert((0, 1), "=A1".to_owned());
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=A1", &c), Err(FormulaError::Circular));
    }

    #[test]
    fn supports_text_countblank_array_constants_and_3d_ranges() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "1".to_owned());
        values.insert((1, 0), "2".to_owned());
        values.insert((2, 0), "3".to_owned());
        values.insert((1, 1), "".to_owned());
        values.insert((2, 1), "0".to_owned());
        values.insert((3, 1), "x".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(
            evaluate_value("=TEXT(1234.567,\"#,##0.00\")", &c),
            Ok(Value::Text("1,234.57".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(0.125,\"0.00%\")", &c),
            Ok(Value::Text("12.50%".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(46387,\"yyyy-mm-dd\")", &c),
            Ok(Value::Text("2026-12-31".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(46387,\"yyyy/m/d\")", &c),
            Ok(Value::Text("2026/12/31".to_owned()))
        );
        assert_eq!(evaluate("=COUNTBLANK(B1:B4)", &c), Ok(2.0));
        assert_eq!(evaluate("=COUNTA(B1:B4)", &c), Ok(2.0));
        assert_eq!(evaluate("=SUM({1,2,3})", &c), Ok(6.0));
        assert_eq!(evaluate("=SUMPRODUCT({1,2},{3,4})", &c), Ok(11.0));
        assert_eq!(evaluate("=MAX({1,5,3})", &c), Ok(5.0));
        assert_eq!(evaluate("={1,2,3}", &c), Ok(1.0));
        assert_eq!(
            evaluate_value("=TEXT(\"abc\",\"@\")", &c),
            Ok(Value::Text("abc".to_owned()))
        );
    }

    #[test]
    fn supports_3d_ranges_external_refs_and_1904_dates() {
        let mut sheet1_values = BTreeMap::new();
        sheet1_values.insert((0, 0), "1".to_owned());
        sheet1_values.insert((0, 1), "10".to_owned());
        let mut sheet2_values = BTreeMap::new();
        sheet2_values.insert((0, 0), "2".to_owned());
        sheet2_values.insert((0, 1), "20".to_owned());
        let mut sheet3_values = BTreeMap::new();
        sheet3_values.insert((0, 0), "3".to_owned());
        sheet3_values.insert((0, 1), "30".to_owned());
        let mut sheets = BTreeMap::new();
        sheets.insert(
            "SHEET1".to_owned(),
            SheetData {
                values: sheet1_values.clone(),
                formulas: BTreeMap::new(),
            },
        );
        sheets.insert(
            "SHEET2".to_owned(),
            SheetData {
                values: sheet2_values,
                formulas: BTreeMap::new(),
            },
        );
        sheets.insert(
            "SHEET3".to_owned(),
            SheetData {
                values: sheet3_values,
                formulas: BTreeMap::new(),
            },
        );
        let order = vec![
            "SHEET1".to_owned(),
            "SHEET2".to_owned(),
            "SHEET3".to_owned(),
        ];
        let formulas = BTreeMap::new();
        let c = Context {
            values: &sheet1_values,
            formulas: &formulas,
            sheets: Some(&sheets),
            sheet_order: Some(&order),
            sheet: Some("Sheet1"),
            date_1904: false,
        };
        assert_eq!(evaluate("=SUM(Sheet1:Sheet3!A1)", &c), Ok(6.0));
        assert_eq!(evaluate("=SUM(Sheet1:Sheet3!A1:B1)", &c), Ok(66.0));
        assert_eq!(evaluate("=AVERAGE(Sheet1:Sheet2!A1)", &c), Ok(1.5));
        assert_eq!(
            evaluate_value("=Sheet1:Sheet3!A1", &c),
            Ok(Value::Error(ExcelError::Value))
        );
        assert_eq!(
            evaluate_value("=[Book1.xlsx]Sheet1!A1+1", &c),
            Ok(Value::Error(ExcelError::Ref))
        );
        assert_eq!(
            evaluate_value("=SUM([Book1.xlsx]Sheet1!A1:A3)", &c),
            Ok(Value::Error(ExcelError::Ref))
        );
        let empty = BTreeMap::new();
        let date_1904 = Context {
            values: &empty,
            formulas: &empty,
            sheets: None,
            sheet_order: None,
            sheet: None,
            date_1904: true,
        };
        assert_eq!(evaluate("=DATE(1904,1,1)", &date_1904), Ok(0.0));
        assert_eq!(evaluate("=DATE(2026,12,31)", &date_1904), Ok(44925.0));
        assert_eq!(evaluate("=YEAR(44925)", &date_1904), Ok(2026.0));
        assert_eq!(evaluate("=MONTH(44925)", &date_1904), Ok(12.0));
        assert_eq!(evaluate("=DAY(44925)", &date_1904), Ok(31.0));
        assert_eq!(
            evaluate_value("=TEXT(44925,\"yyyy-mm-dd\")", &date_1904),
            Ok(Value::Text("2026-12-31".to_owned()))
        );
    }
    #[test]
    fn supports_text_time_scientific_text_functions_and_whole_column_ranges() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "1".to_owned());
        values.insert((1, 0), "2".to_owned());
        values.insert((2, 0), "text".to_owned());
        values.insert((0, 1), "4".to_owned());
        values.insert((0, 2), "5".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        assert_eq!(
            evaluate_value("=TEXT(0.5,\"hh:mm\")", &c),
            Ok(Value::Text("12:00".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(0.75,\"hh:mm:ss\")", &c),
            Ok(Value::Text("18:00:00".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(12345,\"0.00E+00\")", &c),
            Ok(Value::Text("1.23E+04".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TRIM(\"  a   b  \")", &c),
            Ok(Value::Text("a b".to_owned()))
        );
        assert_eq!(
            evaluate_value("=UPPER(\"aBc\")", &c),
            Ok(Value::Text("ABC".to_owned()))
        );
        assert_eq!(
            evaluate_value("=LOWER(\"aBc\")", &c),
            Ok(Value::Text("abc".to_owned()))
        );
        assert_eq!(
            evaluate_value("=CONCAT(\"a\",\"b\",1)", &c),
            Ok(Value::Text("ab1".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXTJOIN(\",\",TRUE,\"a\",\"\",\"b\")", &c),
            Ok(Value::Text("a,b".to_owned()))
        );
        assert_eq!(
            evaluate_value("=SUBSTITUTE(\"a-b-c\",\"-\",\"+\")", &c),
            Ok(Value::Text("a+b+c".to_owned()))
        );
        assert_eq!(
            evaluate_value("=SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)", &c),
            Ok(Value::Text("a-b+c".to_owned()))
        );
        assert_eq!(evaluate("=FIND(\"b\",\"abc\")", &c), Ok(2.0));
        assert_eq!(evaluate("=SEARCH(\"B\",\"abc\")", &c), Ok(2.0));
        assert_eq!(
            evaluate_value("=FIND(\"z\",\"abc\")", &c),
            Ok(Value::Error(ExcelError::Value))
        );
        assert_eq!(evaluate("=SUM(A:A)", &c), Ok(3.0));
        assert_eq!(evaluate("=COUNT(A:A)", &c), Ok(2.0));
        assert_eq!(evaluate("=SUM(1:1)", &c), Ok(10.0));
    }

    #[test]
    fn supports_dynamic_arrays_text_conditions_wildcards_and_datetime() {
        let mut values = BTreeMap::new();
        values.insert((0, 0), "3".to_owned());
        values.insert((1, 0), "1".to_owned());
        values.insert((2, 0), "2".to_owned());
        values.insert((0, 1), "30".to_owned());
        values.insert((1, 1), "10".to_owned());
        values.insert((2, 1), "20".to_owned());
        values.insert((0, 2), "1".to_owned());
        values.insert((1, 2), "0".to_owned());
        values.insert((2, 2), "1".to_owned());
        values.insert((3, 0), "1".to_owned());
        values.insert((4, 0), "2".to_owned());
        values.insert((5, 0), "1".to_owned());
        let formulas = BTreeMap::new();
        let c = ctx(&values, &formulas);
        let number = |value: f64| Value::Number(value);
        assert_eq!(
            evaluate_array_value("=SEQUENCE(3)", &c),
            Ok(vec![number(1.0), number(2.0), number(3.0)])
        );
        assert_eq!(
            evaluate_array_value("=SEQUENCE(2,2,10,5)", &c),
            Ok(vec![number(10.0), number(15.0), number(20.0), number(25.0)])
        );
        assert_eq!(
            evaluate_array_value("=FILTER(A1:A3,C1:C3)", &c),
            Ok(vec![number(3.0), number(2.0)])
        );
        assert_eq!(
            evaluate_array_value("=FILTER(A1:A3,A1:A3>1)", &c),
            Ok(vec![number(3.0), number(2.0)])
        );
        assert_eq!(
            evaluate_array_value("=SORT(A1:B3,1,1)", &c),
            Ok(vec![
                number(1.0),
                number(10.0),
                number(2.0),
                number(20.0),
                number(3.0),
                number(30.0)
            ])
        );
        assert_eq!(
            evaluate_array_value("=SORT(A1:B3,2,-1)", &c),
            Ok(vec![
                number(3.0),
                number(30.0),
                number(2.0),
                number(20.0),
                number(1.0),
                number(10.0)
            ])
        );
        assert_eq!(
            evaluate_array_value("=UNIQUE(A4:A6)", &c),
            Ok(vec![number(1.0), number(2.0)])
        );
        assert_eq!(
            evaluate_value("=TEXT(0.5,\"hh:mm AM/PM\")", &c),
            Ok(Value::Text("12:00 PM".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(0.75,\"h:mm AM/PM\")", &c),
            Ok(Value::Text("6:00 PM".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(0.0,\"h:mm AM/PM\")", &c),
            Ok(Value::Text("12:00 AM".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(1234567,\"#,##0,\"\"K\"\"\")", &c),
            Ok(Value::Text("1,235K".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(150,\"[>100]\"\"big\"\";\"\"small\"\"\")", &c),
            Ok(Value::Text("big".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(50,\"[>100]\"\"big\"\";\"\"small\"\"\")", &c),
            Ok(Value::Text("small".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXT(0.5,\"[Red]hh:mm\")", &c),
            Ok(Value::Text("12:00".to_owned()))
        );
        assert_eq!(evaluate("=FIND(\"a*\",\"abc\")", &c), Ok(1.0));
        assert_eq!(evaluate("=SEARCH(\"a*\",\"abc\")", &c), Ok(1.0));
        assert_eq!(evaluate("=SEARCH(\"b?\",\"abc\")", &c), Ok(2.0));
        assert_eq!(evaluate("=SEARCH(\"~*\",\"a*b\")", &c), Ok(2.0));
        assert_eq!(
            evaluate_value("=SEARCH(\"z*\",\"abc\")", &c),
            Ok(Value::Error(ExcelError::Value))
        );
        assert_eq!(
            evaluate_value("=EXACT(\"a\",\"A\")", &c),
            Ok(Value::Bool(false))
        );
        assert_eq!(
            evaluate_value("=REPT(\"ab\",3)", &c),
            Ok(Value::Text("ababab".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXTBEFORE(\"a-b-c\",\"-\",2)", &c),
            Ok(Value::Text("a-b".to_owned()))
        );
        assert_eq!(
            evaluate_value("=TEXTAFTER(\"a-b-c\",\"-\",2)", &c),
            Ok(Value::Text("c".to_owned()))
        );
        assert_eq!(evaluate("=VALUE(\"1,234.5\")", &c), Ok(1234.5));
        assert_eq!(
            evaluate("=NUMBERVALUE(\"1.234,5\",\",\",\".\")", &c),
            Ok(1234.5)
        );
        let time = evaluate("=TIME(12,30,0)", &c).expect("TIME");
        assert!((time - 0.520_833_333_333_333_3).abs() < 1e-9, "TIME {time}");
        assert_eq!(evaluate("=HOUR(TIME(12,30,45))", &c), Ok(12.0));
        assert_eq!(evaluate("=MINUTE(TIME(12,30,45))", &c), Ok(30.0));
        assert_eq!(evaluate("=SECOND(TIME(12,30,45))", &c), Ok(45.0));
        let today = evaluate("=TODAY()", &c).expect("TODAY");
        let now = evaluate("=NOW()", &c).expect("NOW");
        assert!(today > 40000.0, "TODAY serial {today}");
        assert!(now >= today, "NOW {now} before TODAY {today}");
    }
}
