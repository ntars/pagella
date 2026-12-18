//! PDF object parser built on [`Lexer`].

use crate::error::PdfError;
use crate::lexer::{Lexer, Token};
use crate::object::{Dict, Object};

/// Maximum nesting depth for arrays and dictionaries.
const MAX_DEPTH: usize = 200;

/// Parses one PDF object from the lexer.
pub fn parse_object(lexer: &mut Lexer<'_>) -> Result<Object, PdfError> {
    let token = lexer.next_token();
    parse_from_token(lexer, token, 0)
}

/// Continues parsing an object whose first token has already been read.
///
/// Used by content-stream interpretation, where operands and operators share
/// one token stream.
pub fn parse_from_token(
    lexer: &mut Lexer<'_>,
    token: Token,
    depth: usize,
) -> Result<Object, PdfError> {
    if depth > MAX_DEPTH {
        return Err(PdfError::Syntax("object nesting too deep".to_owned()));
    }
    match token {
        Token::Integer(value) => {
            if value >= 0 && value <= i64::from(u32::MAX) {
                if let Token::Integer(generation) = lexer.peek_n(0) {
                    if (0..=i64::from(u16::MAX)).contains(&generation)
                        && matches!(lexer.peek_n(1), Token::Keyword(ref keyword) if keyword == "R")
                    {
                        lexer.next_token();
                        lexer.next_token();
                        return Ok(Object::Reference((value as u32, generation as u16)));
                    }
                }
            }
            Ok(Object::Integer(value))
        }
        Token::Real(value) => Ok(Object::Real(value)),
        Token::Name(name) => Ok(Object::Name(name)),
        Token::String(bytes) => Ok(Object::String(bytes)),
        Token::Bool(value) => Ok(Object::Bool(value)),
        Token::Null => Ok(Object::Null),
        Token::ArrayOpen => {
            let mut items = Vec::new();
            loop {
                let next = lexer.peek();
                match next {
                    Token::ArrayClose => {
                        lexer.next_token();
                        break;
                    }
                    Token::Eof => return Err(PdfError::UnexpectedEof),
                    Token::DictClose => {
                        lexer.next_token();
                        return Err(PdfError::Syntax("unexpected `>>` inside array".to_owned()));
                    }
                    _ => {
                        let token = lexer.next_token();
                        items.push(parse_from_token(lexer, token, depth + 1)?);
                    }
                }
            }
            Ok(Object::Array(items))
        }
        Token::DictOpen => {
            let mut dict = Dict::new();
            loop {
                let key = lexer.next_token();
                match key {
                    Token::DictClose => break,
                    Token::Eof => return Err(PdfError::UnexpectedEof),
                    Token::Name(name) => {
                        let value_token = lexer.next_token();
                        if matches!(value_token, Token::Eof) {
                            return Err(PdfError::UnexpectedEof);
                        }
                        let value = parse_from_token(lexer, value_token, depth + 1)?;
                        dict.insert(name, value);
                    }
                    Token::Keyword(keyword) if keyword == "endobj" || keyword == "stream" => {
                        return Err(PdfError::Syntax(format!(
                            "unexpected `{keyword}` inside dictionary"
                        )));
                    }
                    _ => {
                        // Lenient: skip unexpected token inside dictionary.
                    }
                }
            }
            Ok(Object::Dict(dict))
        }
        Token::Keyword(keyword) => Err(PdfError::Syntax(format!(
            "unexpected keyword `{keyword}` where an object was expected"
        ))),
        Token::ArrayClose => Err(PdfError::Syntax("unexpected `]`".to_owned())),
        Token::DictClose => Err(PdfError::Syntax("unexpected `>>`".to_owned())),
        Token::Eof => Err(PdfError::UnexpectedEof),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &[u8]) -> Result<Object, PdfError> {
        let mut lexer = Lexer::new(input);
        parse_object(&mut lexer)
    }

    #[test]
    fn parses_dict_with_reference() {
        let object = parse(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>").unwrap();
        let dict = object.as_dict().unwrap();
        assert_eq!(dict.get_name("Type"), Some("Page"));
        assert_eq!(dict.get("Parent"), Some(&Object::Reference((2, 0))));
        let media = dict.get_array("MediaBox").unwrap();
        assert_eq!(media.len(), 4);
        assert_eq!(media[2], Object::Integer(595));
    }

    #[test]
    fn parses_nested_arrays_and_strings() {
        let object = parse(b"[1 2.5 (hi) /N [true false null] <</K 1>>]").unwrap();
        let items = object.as_array().unwrap();
        assert_eq!(items[0], Object::Integer(1));
        assert_eq!(items[1], Object::Real(2.5));
        assert_eq!(items[2], Object::String(b"hi".to_vec()));
        assert_eq!(items[3], Object::Name("N".to_owned()));
        assert_eq!(items[4].as_array().unwrap().len(), 3);
        assert_eq!(items[5].as_dict().unwrap().get_int("K"), Some(1));
    }

    #[test]
    fn integer_followed_by_integer_is_not_a_ref() {
        let object = parse(b"1 2").unwrap();
        assert_eq!(object, Object::Integer(1));
    }

    #[test]
    fn eof_is_an_error() {
        assert_eq!(parse(b""), Err(PdfError::UnexpectedEof));
        assert_eq!(parse(b"["), Err(PdfError::UnexpectedEof));
    }
}
