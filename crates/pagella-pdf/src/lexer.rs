//! PDF lexer: tokens for objects and content streams.

use std::collections::VecDeque;

/// A lexical token. Numbers, names, strings and keywords are distinguished;
/// `true`, `false` and `null` become dedicated variants.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// Integer number.
    Integer(i64),
    /// Real number.
    Real(f64),
    /// Name without the leading slash, with `#xx` escapes decoded.
    Name(String),
    /// String bytes (literal unescaped, hex decoded).
    String(Vec<u8>),
    /// `[`
    ArrayOpen,
    /// `]`
    ArrayClose,
    /// `<<`
    DictOpen,
    /// `>>`
    DictClose,
    /// `true` or `false`.
    Bool(bool),
    /// `null`.
    Null,
    /// Any other keyword or content-stream operator.
    Keyword(String),
    /// End-of-input sentinel.
    Eof,
}

/// A streaming lexer with multi-token lookahead.
pub struct Lexer<'a> {
    input: &'a [u8],
    pos: usize,
    peeked: VecDeque<Token>,
}

impl<'a> Lexer<'a> {
    /// Creates a lexer over a byte slice.
    #[must_use]
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            pos: 0,
            peeked: VecDeque::new(),
        }
    }

    /// Returns the full input slice.
    #[must_use]
    pub fn input(&self) -> &'a [u8] {
        self.input
    }

    /// Returns the current byte offset (including consumed lookahead).
    #[must_use]
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Repositions the lexer and drops lookahead.
    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.input.len());
        self.peeked.clear();
    }

    /// Skips whitespace and comments from the current raw position.
    pub fn skip_whitespace(&mut self) {
        while self.pos < self.input.len() {
            let byte = self.input[self.pos];
            if is_whitespace(byte) {
                self.pos += 1;
            } else if byte == b'%' {
                while self.pos < self.input.len() && !matches!(self.input[self.pos], b'\n' | b'\r') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    /// Peeks the token `n` positions ahead (0 is the next token).
    pub fn peek_n(&mut self, n: usize) -> Token {
        while self.peeked.len() <= n {
            let token = self.next_raw();
            self.peeked.push_back(token);
        }
        self.peeked[n].clone()
    }

    /// Peeks the next token.
    pub fn peek(&mut self) -> Token {
        self.peek_n(0)
    }

    /// Consumes and returns the next token.
    pub fn next_token(&mut self) -> Token {
        if let Some(token) = self.peeked.pop_front() {
            token
        } else {
            self.next_raw()
        }
    }

    fn next_raw(&mut self) -> Token {
        self.skip_whitespace();
        let len = self.input.len();
        if self.pos >= len {
            return Token::Eof;
        }
        let byte = self.input[self.pos];

        match byte {
            b'[' => {
                self.pos += 1;
                Token::ArrayOpen
            }
            b']' => {
                self.pos += 1;
                Token::ArrayClose
            }
            b'<' => {
                if self.input.get(self.pos + 1) == Some(&b'<') {
                    self.pos += 2;
                    Token::DictOpen
                } else {
                    self.read_hex_string()
                }
            }
            b'>' => {
                if self.input.get(self.pos + 1) == Some(&b'>') {
                    self.pos += 2;
                    Token::DictClose
                } else {
                    self.pos += 1;
                    Token::Keyword(">".to_owned())
                }
            }
            b'(' => self.read_literal_string(),
            b'/' => self.read_name(),
            b'{' | b'}' | b')' => {
                self.pos += 1;
                Token::Keyword((byte as char).to_string())
            }
            _ => self.read_word(),
        }
    }

    fn read_hex_string(&mut self) -> Token {
        self.pos += 1;
        let mut digits = Vec::new();
        while self.pos < self.input.len() && self.input[self.pos] != b'>' {
            let byte = self.input[self.pos];
            if byte.is_ascii_hexdigit() {
                digits.push(byte);
            }
            self.pos += 1;
        }
        if self.pos < self.input.len() {
            self.pos += 1;
        }
        let mut out = Vec::with_capacity(digits.len() / 2);
        let mut index = 0;
        while index < digits.len() {
            let high = hex_value(digits[index]);
            let low = digits
                .get(index + 1)
                .map_or(0, |digit| hex_value(*digit));
            out.push((high << 4) | low);
            index += 2;
        }
        Token::String(out)
    }

    fn read_literal_string(&mut self) -> Token {
        self.pos += 1;
        let mut depth = 1usize;
        let mut out = Vec::new();
        while self.pos < self.input.len() && depth > 0 {
            let byte = self.input[self.pos];
            match byte {
                b'\\' => {
                    self.pos += 1;
                    if self.pos >= self.input.len() {
                        break;
                    }
                    let escaped = self.input[self.pos];
                    self.pos += 1;
                    match escaped {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'(' => out.push(b'('),
                        b')' => out.push(b')'),
                        b'\\' => out.push(b'\\'),
                        b'\r' => {
                            if self.input.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut value = u32::from(escaped - b'0');
                            for _ in 0..2 {
                                if let Some(digit @ b'0'..=b'7') = self.input.get(self.pos).copied() {
                                    value = value * 8 + u32::from(digit - b'0');
                                    self.pos += 1;
                                } else {
                                    break;
                                }
                            }
                            out.push((value & 0xff) as u8);
                        }
                        other => out.push(other),
                    }
                }
                b'(' => {
                    depth += 1;
                    out.push(byte);
                    self.pos += 1;
                }
                b')' => {
                    depth -= 1;
                    if depth > 0 {
                        out.push(byte);
                    }
                    self.pos += 1;
                }
                b'\r' => {
                    if self.input.get(self.pos + 1) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    out.push(b'\n');
                    self.pos += 1;
                }
                _ => {
                    out.push(byte);
                    self.pos += 1;
                }
            }
        }
        Token::String(out)
    }

    fn read_name(&mut self) -> Token {
        self.pos += 1;
        let mut out = Vec::new();
        while self.pos < self.input.len() {
            let byte = self.input[self.pos];
            if is_whitespace(byte) || is_delimiter(byte) {
                break;
            }
            if byte == b'#' && self.pos + 2 < self.input.len() {
                let high = self.input[self.pos + 1];
                let low = self.input[self.pos + 2];
                if high.is_ascii_hexdigit() && low.is_ascii_hexdigit() {
                    out.push((hex_value(high) << 4) | hex_value(low));
                    self.pos += 3;
                    continue;
                }
            }
            out.push(byte);
            self.pos += 1;
        }
        Token::Name(String::from_utf8_lossy(&out).into_owned())
    }

    fn read_word(&mut self) -> Token {
        let start = self.pos;
        while self.pos < self.input.len() {
            let byte = self.input[self.pos];
            if is_whitespace(byte) || is_delimiter(byte) {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            self.pos += 1;
            return Token::Keyword((self.input[start] as char).to_string());
        }
        let word = &self.input[start..self.pos];
        match word {
            b"true" => Token::Bool(true),
            b"false" => Token::Bool(false),
            b"null" => Token::Null,
            _ => {
                if word.first().copied().is_some_and(is_number_start) {
                    if let Ok(text) = std::str::from_utf8(word) {
                        if !text.contains('.') && !text.contains('e') && !text.contains('E') {
                            if let Ok(value) = text.parse::<i64>() {
                                return Token::Integer(value);
                            }
                        }
                        if let Ok(value) = text.parse::<f64>() {
                            if value.is_finite() {
                                return Token::Real(value);
                            }
                        }
                    }
                }
                Token::Keyword(String::from_utf8_lossy(word).into_owned())
            }
        }
    }
}

/// Tokenizes a complete byte slice into a vector ending with [`Token::Eof`].
#[must_use]
pub fn tokenize(input: &[u8]) -> Vec<Token> {
    let mut lexer = Lexer::new(input);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token();
        let is_eof = token == Token::Eof;
        tokens.push(token);
        if is_eof {
            break;
        }
    }
    tokens
}

fn is_whitespace(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_number_start(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_basic_objects() {
        let tokens = tokenize(b"<< /Type /Catalog /Pages 2 0 R >>");
        assert!(tokens.contains(&Token::DictOpen));
        assert!(tokens.contains(&Token::Name("Catalog".to_owned())));
        assert!(tokens.contains(&Token::Integer(2)));
        assert_eq!(tokens.last(), Some(&Token::Eof));
    }

    #[test]
    fn lexes_strings_and_names() {
        let tokens = tokenize(b"(a (b) c) <48656c6c6f> /A#20B");
        assert_eq!(
            tokens,
            vec![
                Token::String(b"a (b) c".to_vec()),
                Token::String(b"Hello".to_vec()),
                Token::Name("A B".to_owned()),
                Token::Eof
            ]
        );
    }

    #[test]
    fn lexes_escapes() {
        let tokens = tokenize(br"(line\nnext \(x\) \101)");
        assert_eq!(
            tokens,
            vec![
                Token::String(b"line\nnext (x) A".to_vec()),
                Token::Eof
            ]
        );
    }

    #[test]
    fn malformed_input_does_not_panic() {
        let _ = tokenize(b"<< /Type /Page (unterminated");
        let _ = tokenize(&[0xff; 64]);
        let _ = tokenize(b"/");
    }
}
