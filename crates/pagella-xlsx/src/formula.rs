//! Minimal Excel formula evaluation (W-01).
//!
//! Supports: numbers, cell references (`A1`), ranges (`A1:B3`), unary/binary
//! arithmetic (`+ - * / ^`), comparisons (`= <> < > <= >=`), parentheses,
//! and functions `SUM`, `AVERAGE`, `COUNT`, `MAX`, `MIN`, `ROUND`, `IF`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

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
    /// Raw cell values (numbers as strings).
    pub values: &'a BTreeMap<CellPos, String>,
    /// Formula text by cell.
    pub formulas: &'a BTreeMap<CellPos, String>,
}

fn parse_pos(text: &str) -> Option<CellPos> {
    let letters: String = text
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let digits: String = text
        .chars()
        .skip_while(|c| c.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() || digits.is_empty() {
        return None;
    }
    let mut col = 0usize;
    for ch in letters.chars() {
        col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row: usize = digits.parse().ok()?;
    Some((row.saturating_sub(1), col.saturating_sub(1)))
}

/// Token of the formula language.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
    Colon,
}

fn tokenize(text: &str) -> Result<Vec<Token>, FormulaError> {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == '.') {
                i += 1;
            }
            let value: f64 = bytes[start..i]
                .iter()
                .collect::<String>()
                .parse()
                .map_err(|_| FormulaError::Parse("bad number".to_owned()))?;
            out.push(Token::Number(value));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == '_' || bytes[i] == '$')
            {
                i += 1;
            }
            let ident: String = bytes[start..i].iter().collect();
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
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            ':' => {
                out.push(Token::Colon);
                i += 1;
            }
            '+' | '-' | '*' | '/' | '^' => {
                out.push(Token::Op(ch.to_string()));
                i += 1;
            }
            '<' | '>' => {
                if i + 1 < bytes.len() && bytes[i + 1] == '=' {
                    out.push(Token::Op(format!("{ch}=")));
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i + 1] == '>' && ch == '<' {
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

struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    ctx: &'a Context<'a>,
    visiting: Vec<CellPos>,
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

    fn parse_expr(&mut self) -> Result<f64, FormulaError> {
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<f64, FormulaError> {
        let mut left = self.parse_additive()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if !matches!(op.as_str(), "=" | "<>" | "<" | ">" | "<=" | ">=") {
                break;
            }
            self.next();
            let right = self.parse_additive()?;
            left = match op.as_str() {
                "=" => f64::from((left - right).abs() < 1e-12),
                "<>" => f64::from((left - right).abs() >= 1e-12),
                "<" => f64::from(left < right),
                ">" => f64::from(left > right),
                "<=" => f64::from(left <= right),
                ">=" => f64::from(left >= right),
                _ => 0.0,
            };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<f64, FormulaError> {
        let mut left = self.parse_multiplicative()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if op != "+" && op != "-" {
                break;
            }
            self.next();
            let right = self.parse_multiplicative()?;
            left = if op == "+" {
                left + right
            } else {
                left - right
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<f64, FormulaError> {
        let mut left = self.parse_power()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            if op != "*" && op != "/" {
                break;
            }
            self.next();
            let right = self.parse_power()?;
            left = if op == "*" {
                left * right
            } else {
                left / right
            };
        }
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<f64, FormulaError> {
        let base = self.parse_unary()?;
        if let Some(Token::Op(op)) = self.peek().cloned() {
            if op == "^" {
                self.next();
                let exponent = self.parse_power()?;
                return Ok(base.powf(exponent));
            }
        }
        Ok(base)
    }

    fn parse_unary(&mut self) -> Result<f64, FormulaError> {
        if let Some(Token::Op(op)) = self.peek().cloned() {
            if op == "-" {
                self.next();
                return Ok(-self.parse_unary()?);
            }
            if op == "+" {
                self.next();
                return self.parse_unary();
            }
        }
        self.parse_primary()
    }

    fn value_of(&mut self, pos: CellPos) -> Result<f64, FormulaError> {
        if self.visiting.contains(&pos) {
            return Err(FormulaError::Circular);
        }
        if let Some(formula) = self.ctx.formulas.get(&pos) {
            let tokens = tokenize(formula.trim_start_matches('='))?;
            let mut nested = Parser {
                tokens,
                pos: 0,
                ctx: self.ctx,
                visiting: {
                    let mut v = self.visiting.clone();
                    v.push(pos);
                    v
                },
            };
            return nested.parse_expr();
        }
        match self.ctx.values.get(&pos) {
            Some(text) => text
                .parse::<f64>()
                .map_err(|_| FormulaError::Unknown(format!("non-numeric cell {text}"))),
            None => Ok(0.0),
        }
    }

    fn expand_range(&self, start: &str, end: &str) -> Result<Vec<CellPos>, FormulaError> {
        let a = parse_pos(start).ok_or_else(|| FormulaError::Unknown(start.to_owned()))?;
        let b = parse_pos(end).ok_or_else(|| FormulaError::Unknown(end.to_owned()))?;
        let (r0, r1) = if a.0 <= b.0 { (a.0, b.0) } else { (b.0, a.0) };
        let (c0, c1) = if a.1 <= b.1 { (a.1, b.1) } else { (b.1, a.1) };
        let mut out = Vec::new();
        for r in r0..=r1 {
            for c in c0..=c1 {
                out.push((r, c));
            }
        }
        Ok(out)
    }

    fn parse_primary(&mut self) -> Result<f64, FormulaError> {
        let Some(token) = self.next() else {
            return Err(FormulaError::Parse("unexpected end".to_owned()));
        };
        match token {
            Token::Number(value) => Ok(value),
            Token::LParen => {
                let value = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(FormulaError::Parse("missing closing paren".to_owned()));
                }
                Ok(value)
            }
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    return self.parse_function(&name);
                }
                let pos = parse_pos(&name).ok_or_else(|| FormulaError::Unknown(name.clone()))?;
                self.value_of(pos)
            }
            other => Err(FormulaError::Parse(format!("unexpected token {other:?}"))),
        }
    }

    fn parse_function(&mut self, name: &str) -> Result<f64, FormulaError> {
        let mut args: Vec<f64> = Vec::new();
        let mut range_values: Vec<f64> = Vec::new();
        if !matches!(self.peek(), Some(Token::RParen)) {
            loop {
                // Check for a range argument A1:B3.
                if let (Some(Token::Ident(start)), Some(Token::Colon)) =
                    (self.peek().cloned(), self.tokens.get(self.pos + 1).cloned())
                {
                    self.next();
                    self.next();
                    let Some(Token::Ident(end)) = self.next() else {
                        return Err(FormulaError::Parse("bad range".to_owned()));
                    };
                    for pos in self.expand_range(&start, &end)? {
                        range_values.push(self.value_of(pos).unwrap_or(0.0));
                        args.push(self.value_of(pos).unwrap_or(0.0));
                    }
                } else {
                    args.push(self.parse_expr()?);
                }
                match self.next() {
                    Some(Token::Comma) => continue,
                    Some(Token::RParen) => break,
                    _ => return Err(FormulaError::Parse("bad function args".to_owned())),
                }
            }
        }
        match name {
            "SUM" => Ok(range_values.iter().sum()),
            "AVERAGE" => {
                if range_values.is_empty() {
                    Ok(0.0)
                } else {
                    Ok(range_values.iter().sum::<f64>() / range_values.len() as f64)
                }
            }
            "COUNT" => Ok(range_values.len() as f64),
            "MAX" => Ok(range_values
                .iter()
                .cloned()
                .fold(f64::NEG_INFINITY, f64::max)),
            "MIN" => Ok(range_values.iter().cloned().fold(f64::INFINITY, f64::min)),
            "ROUND" => {
                let digits = args.get(1).copied().unwrap_or(0.0) as i32;
                let factor = 10f64.powi(digits);
                Ok((args.first().copied().unwrap_or(0.0) * factor).round() / factor)
            }
            "IF" => {
                let condition = args.first().copied().unwrap_or(0.0);
                Ok(if condition != 0.0 {
                    args.get(1).copied().unwrap_or(0.0)
                } else {
                    args.get(2).copied().unwrap_or(0.0)
                })
            }
            other => Err(FormulaError::Unknown(format!("function {other}"))),
        }
    }
}

/// Evaluates a formula in the context of the sheet grid.
pub fn evaluate(text: &str, ctx: &Context<'_>) -> Result<f64, FormulaError> {
    let formula = text.trim_start_matches('=');
    let tokens = tokenize(formula)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        ctx,
        visiting: Vec::new(),
    };
    let value = parser.parse_expr()?;
    if parser.pos != parser.tokens.len() {
        return Err(FormulaError::Parse("trailing tokens".to_owned()));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(
        values: &'a BTreeMap<CellPos, String>,
        formulas: &'a BTreeMap<CellPos, String>,
    ) -> Context<'a> {
        Context { values, formulas }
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
    fn detects_circular_references() {
        let values = BTreeMap::new();
        let mut formulas = BTreeMap::new();
        formulas.insert((0, 0), "=B1".to_owned());
        formulas.insert((0, 1), "=A1".to_owned());
        let c = ctx(&values, &formulas);
        assert_eq!(evaluate("=A1", &c), Err(FormulaError::Circular));
    }
}
