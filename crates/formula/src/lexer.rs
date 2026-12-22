//! Formula tokenizer.

use crate::ast::BinaryOp;
use crate::parser::ParseError;
use crate::tables::closing;
use crate::value::ErrorKind;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    /// Number text as written, parsed later.
    Number(String),
    Text(String),
    Error(ErrorKind),
    /// Identifier, cell reference, column letters or `$`-prefixed row number.
    Word(String),
    /// A sheet name followed by `!`.
    Sheet(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Semicolon,
    /// `#` right after a reference: the cells it spilled into.
    Hash,
    /// `[…]`, without the outer brackets: a part of a table.
    Brackets(String),
    /// `@`, implicit intersection.
    At,
    Colon,
    Percent,
    Op(BinaryOp),
    End,
}

fn word_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c, '_' | '\\' | '$')
        || (!c.is_ascii() && c.is_alphanumeric())
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '\\' | '$' | '.')
        || (!c.is_ascii() && !c.is_whitespace())
}

fn err<T>(message: &str, position: usize) -> Result<T, ParseError> {
    Err(ParseError {
        message: message.to_string(),
        position,
    })
}

pub(crate) fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, ParseError> {
    let mut out = Vec::new();
    let mut chars = src.char_indices().peekable();
    while let Some(&(pos, c)) = chars.peek() {
        let next_is = |want: char| src[pos + c.len_utf8()..].starts_with(want);
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                chars.next();
            }
            '[' => {
                let rest = &src[pos + 1..];
                let Some(end) = closing(rest) else {
                    return err("expected ]", pos);
                };
                out.push((Tok::Brackets(rest[..end].to_string()), pos));
                while chars.next_if(|&(p, _)| p <= pos + 1 + end).is_some() {}
            }
            '"' => {
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some((_, '"')) => {
                            if chars.peek().is_some_and(|&(_, c)| c == '"') {
                                chars.next();
                                s.push('"');
                            } else {
                                break;
                            }
                        }
                        Some((_, c)) => s.push(c),
                        None => return err("unterminated text", pos),
                    }
                }
                out.push((Tok::Text(s), pos));
            }
            '\'' => {
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some((_, '\'')) => {
                            if chars.peek().is_some_and(|&(_, c)| c == '\'') {
                                chars.next();
                                s.push('\'');
                            } else {
                                break;
                            }
                        }
                        Some((_, c)) => s.push(c),
                        None => return err("unterminated sheet name", pos),
                    }
                }
                if !matches!(chars.next(), Some((_, '!'))) || s.is_empty() {
                    return err("expected ! after quoted sheet name", pos);
                }
                out.push((Tok::Sheet(s), pos));
            }
            '#' => {
                let rest = &src[pos..];
                let Some(kind) = ErrorKind::ALL.into_iter().find(|e| {
                    rest.get(..e.as_str().len())
                        .is_some_and(|p| p.eq_ignore_ascii_case(e.as_str()))
                }) else {
                    if matches!(out.last(), Some((Tok::Word(_), _))) {
                        chars.next();
                        out.push((Tok::Hash, pos));
                        continue;
                    }
                    return err("unknown error value", pos);
                };
                for _ in 0..kind.as_str().len() {
                    chars.next();
                }
                out.push((Tok::Error(kind), pos));
            }
            '0'..='9' | '.'
                if c != '.' || src[pos + 1..].starts_with(|d: char| d.is_ascii_digit()) =>
            {
                let b = src.as_bytes();
                let mut i = pos;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i < b.len() && b[i] == b'.' {
                    i += 1;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                    let mut j = i + 1;
                    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
                        j += 1;
                    }
                    if j < b.len() && b[j].is_ascii_digit() {
                        while j < b.len() && b[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                while chars.peek().is_some_and(|&(p, _)| p < i) {
                    chars.next();
                }
                out.push((Tok::Number(src[pos..i].to_string()), pos));
            }
            c if word_start(c) => {
                let mut end = pos;
                while let Some(&(p, c)) = chars.peek() {
                    if !word_char(c) {
                        break;
                    }
                    end = p + c.len_utf8();
                    chars.next();
                }
                let word = src[pos..end].to_string();
                if chars.peek().is_some_and(|&(_, c)| c == '!') {
                    chars.next();
                    out.push((Tok::Sheet(word), pos));
                } else {
                    out.push((Tok::Word(word), pos));
                }
            }
            _ => {
                chars.next();
                let tok = match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    ',' => Tok::Comma,
                    ';' => Tok::Semicolon,
                    '@' => Tok::At,
                    ':' => Tok::Colon,
                    '%' => Tok::Percent,
                    '+' => Tok::Op(BinaryOp::Add),
                    '-' => Tok::Op(BinaryOp::Sub),
                    '*' => Tok::Op(BinaryOp::Mul),
                    '/' => Tok::Op(BinaryOp::Div),
                    '^' => Tok::Op(BinaryOp::Pow),
                    '&' => Tok::Op(BinaryOp::Concat),
                    '=' => Tok::Op(BinaryOp::Eq),
                    '<' if next_is('=') => {
                        chars.next();
                        Tok::Op(BinaryOp::Le)
                    }
                    '<' if next_is('>') => {
                        chars.next();
                        Tok::Op(BinaryOp::Ne)
                    }
                    '<' => Tok::Op(BinaryOp::Lt),
                    '>' if next_is('=') => {
                        chars.next();
                        Tok::Op(BinaryOp::Ge)
                    }
                    '>' => Tok::Op(BinaryOp::Gt),
                    _ => return err("unexpected character", pos),
                };
                out.push((tok, pos));
            }
        }
    }
    out.push((Tok::End, src.len()));
    Ok(out)
}
