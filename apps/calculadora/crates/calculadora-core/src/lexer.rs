//! Text to tokens.

use crate::eval::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Number(f64),
    Name(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Percent,
    Bang,
    Open,
    Close,
    Comma,
}

/// Longest number text accepted, so a pasted megabyte of digits is a syntax error, not a stall.
const MAX_NUMBER: usize = 64;
/// Longest expression accepted.
pub const MAX_INPUT: usize = 2000;

pub fn tokenize(text: &str) -> Result<Vec<Token>, Error> {
    if text.chars().count() > MAX_INPUT {
        return Err(Error::TooLong);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\n' | '\u{a0}' | '\u{202f}' => i += 1,
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' | '−' | '–' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' | '×' | '·' | 'x' | 'X' if !is_name_start_after_number(c, &chars, i) => {
                tokens.push(Token::Star);
                i += 1;
            }
            '/' | '÷' | ':' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            '%' => {
                tokens.push(Token::Percent);
                i += 1;
            }
            '!' => {
                tokens.push(Token::Bang);
                i += 1;
            }
            '(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            ';' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            '√' => {
                tokens.push(Token::Name("sqrt".into()));
                i += 1;
            }
            'π' => {
                tokens.push(Token::Name("pi".into()));
                i += 1;
            }
            '0'..='9' | '.' | ',' => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_digit() || matches!(chars[i], '.' | ','))
                {
                    i += 1;
                }
                // A scientific exponent: 1e5, 2.5E-3.
                if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                    let mut j = i + 1;
                    if j < chars.len() && matches!(chars[j], '+' | '-') {
                        j += 1;
                    }
                    if j < chars.len() && chars[j].is_ascii_digit() {
                        while j < chars.len() && chars[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                if i - start > MAX_NUMBER {
                    return Err(Error::Syntax);
                }
                let word: String = chars[start..i].iter().collect();
                tokens.push(Token::Number(parse_number(&word)?));
            }
            c if c.is_alphabetic() => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
                tokens.push(Token::Name(word));
            }
            _ => return Err(Error::Syntax),
        }
    }
    Ok(tokens)
}

/// `x` is a times sign between numbers (`3x4`) but also the start of a name (`exp`). Only the
/// first reading applies after a digit or a closing parenthesis, and not before a letter.
fn is_name_start_after_number(c: char, chars: &[char], i: usize) -> bool {
    if !matches!(c, 'x' | 'X') {
        return false;
    }
    let after_value = i > 0 && (chars[i - 1].is_ascii_digit() || chars[i - 1] == ')');
    let before_letter = chars.get(i + 1).is_some_and(|n| n.is_alphabetic());
    !after_value || before_letter
}

/// A number as typed: `.` or `,` is the decimal mark; one that appears more than once is a
/// grouping mark and is dropped, except the last (`1,234.5`, `1.234,5`).
fn parse_number(word: &str) -> Result<f64, Error> {
    let (mantissa, exponent) = match word.find(['e', 'E']) {
        Some(at) => (&word[..at], Some(&word[at + 1..])),
        None => (word, None),
    };
    let marks: Vec<usize> = mantissa
        .char_indices()
        .filter(|(_, c)| matches!(c, '.' | ','))
        .map(|(i, _)| i)
        .collect();
    let mut clean = String::new();
    for (i, c) in mantissa.char_indices() {
        match c {
            '.' | ',' if Some(&i) == marks.last() => clean.push('.'),
            '.' | ',' => {}
            _ => clean.push(c),
        }
    }
    if clean == "." || clean.is_empty() {
        return Err(Error::Syntax);
    }
    if let Some(exponent) = exponent {
        clean.push('e');
        clean.push_str(exponent);
    }
    clean.parse::<f64>().map_err(|_| Error::Syntax)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> f64 {
        match tokenize(text).unwrap().as_slice() {
            [Token::Number(n)] => *n,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn decimal_marks() {
        assert_eq!(number("1.5"), 1.5);
        assert_eq!(number("1,5"), 1.5);
        assert_eq!(number(".5"), 0.5);
        assert_eq!(number("1,234.5"), 1234.5);
        assert_eq!(number("1.234,5"), 1234.5);
        assert_eq!(number("2e3"), 2000.0);
        assert_eq!(number("2.5E-3"), 0.0025);
    }

    #[test]
    fn bad_numbers() {
        assert_eq!(tokenize("."), Err(Error::Syntax));
        assert_eq!(tokenize(&"9".repeat(80)), Err(Error::Syntax));
        assert_eq!(tokenize("1 $ 2"), Err(Error::Syntax));
    }

    #[test]
    fn times_and_names() {
        assert_eq!(
            tokenize("3x4").unwrap(),
            vec![Token::Number(3.0), Token::Star, Token::Number(4.0)]
        );
        assert_eq!(tokenize("exp(1)").unwrap()[0], Token::Name("exp".into()));
        assert_eq!(tokenize("2 × 3").unwrap()[1], Token::Star);
        assert_eq!(tokenize("6 ÷ 3").unwrap()[1], Token::Slash);
        assert_eq!(tokenize("5 − 3").unwrap()[1], Token::Minus);
    }

    #[test]
    fn too_long_is_an_error() {
        assert_eq!(tokenize(&"1+".repeat(MAX_INPUT)), Err(Error::TooLong));
    }
}
