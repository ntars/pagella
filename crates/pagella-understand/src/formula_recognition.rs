//! Heuristic linear-formula normalization to LaTeX for OCR formula blocks.

use std::fmt;

/// Errors from linear formula recognition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormulaRecognitionError {
    /// Input contains no non-whitespace characters.
    Empty,
    /// Parentheses or braces are unbalanced.
    UnbalancedDelimiters,
}

impl fmt::Display for FormulaRecognitionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("formula text is empty"),
            Self::UnbalancedDelimiters => formatter.write_str("unbalanced formula delimiters"),
        }
    }
}

impl std::error::Error for FormulaRecognitionError {}

fn find_matching(chars: &[char], open_index: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, &character) in chars.iter().enumerate().skip(open_index) {
        match character {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level_comma(chars: &[char]) -> Option<usize> {
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;
    for (index, &character) in chars.iter().enumerate() {
        match character {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            ',' if paren_depth == 0 && brace_depth == 0 => return Some(index),
            _ => {}
        }
    }
    None
}

fn greek_or_operator(character: char) -> Option<&'static str> {
    Some(match character {
        'α' => "\\alpha",
        'β' => "\\beta",
        'γ' => "\\gamma",
        'δ' => "\\delta",
        'ε' => "\\epsilon",
        'θ' => "\\theta",
        'λ' => "\\lambda",
        'μ' => "\\mu",
        'π' => "\\pi",
        'σ' => "\\sigma",
        'φ' => "\\phi",
        'ω' => "\\omega",
        'Δ' => "\\Delta",
        'Σ' => "\\Sigma",
        'Ω' => "\\Omega",
        '×' => "\\times",
        '÷' => "\\div",
        '≤' => "\\le",
        '≥' => "\\ge",
        '≠' => "\\ne",
        '∞' => "\\infty",
        '∑' => "\\sum",
        '∏' => "\\prod",
        '∫' => "\\int",
        _ => return None,
    })
}

fn push_command(output: &mut String, command: &str, next: Option<char>) {
    output.push_str(command);
    if next.is_some_and(|character| character.is_ascii_alphanumeric()) {
        output.push(' ');
    }
}

fn convert_chars(chars: &[char]) -> Result<String, FormulaRecognitionError> {
    let mut output = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let remaining = &chars[index..];
        let rest: String = remaining.iter().collect();
        if rest.starts_with("sqrt(") {
            let open = index + 4;
            let close =
                find_matching(chars, open).ok_or(FormulaRecognitionError::UnbalancedDelimiters)?;
            let inner = convert_chars(&chars[open + 1..close])?;
            output.push_str("\\sqrt{");
            output.push_str(&inner);
            output.push('}');
            index = close + 1;
            continue;
        }
        if rest.starts_with("frac(") {
            let open = index + 4;
            let close =
                find_matching(chars, open).ok_or(FormulaRecognitionError::UnbalancedDelimiters)?;
            let inner_chars = &chars[open + 1..close];
            let comma = split_top_level_comma(inner_chars)
                .ok_or(FormulaRecognitionError::UnbalancedDelimiters)?;
            let numerator = convert_chars(&inner_chars[..comma])?;
            let denominator = convert_chars(&inner_chars[comma + 1..])?;
            output.push_str("\\frac{");
            output.push_str(numerator.trim());
            output.push_str("}{");
            output.push_str(denominator.trim());
            output.push('}');
            index = close + 1;
            continue;
        }
        let character = chars[index];
        if character == '(' || character == ')' || character == '{' || character == '}' {
            return Err(FormulaRecognitionError::UnbalancedDelimiters);
        }
        if let Some(command) = greek_or_operator(character) {
            push_command(&mut output, command, chars.get(index + 1).copied());
        } else {
            output.push(character);
        }
        index += 1;
    }
    Ok(output)
}

/// Normalizes OCR linear formula text into a LaTeX-like string.
///
/// Supports `sqrt(...)`, `frac(a,b)`, common Greek letters and operators, and
/// preserves `^`, `_`, and existing LaTeX commands. Whitespace-only input is
/// rejected; unmatched parentheses/braces produce an error.
pub fn recognize_formula(text: &str) -> Result<String, FormulaRecognitionError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(FormulaRecognitionError::Empty);
    }
    let chars: Vec<char> = trimmed.chars().collect();
    convert_chars(&chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_sqrt_frac_and_greek_symbols() {
        assert_eq!(recognize_formula("sqrt(x+1)").expect("sqrt"), "\\sqrt{x+1}");
        assert_eq!(
            recognize_formula("frac(a+b, c)").expect("frac"),
            "\\frac{a+b}{c}"
        );
        assert_eq!(
            recognize_formula("α^2 + β_1").expect("greek"),
            "\\alpha^2 + \\beta_1"
        );
        assert_eq!(
            recognize_formula("x × y ≤ ∞").expect("operators"),
            "x \\times y \\le \\infty"
        );
        assert_eq!(recognize_formula("x^2").expect("power"), "x^2");
    }

    #[test]
    fn rejects_empty_and_unbalanced_formulas() {
        assert_eq!(
            recognize_formula("   "),
            Err(FormulaRecognitionError::Empty)
        );
        assert_eq!(
            recognize_formula("sqrt(x"),
            Err(FormulaRecognitionError::UnbalancedDelimiters)
        );
        assert_eq!(
            recognize_formula("(x+1"),
            Err(FormulaRecognitionError::UnbalancedDelimiters)
        );
        assert_eq!(
            recognize_formula("frac(a)"),
            Err(FormulaRecognitionError::UnbalancedDelimiters)
        );
    }
}
