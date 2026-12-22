//! Lexer and object parser, used for files and for content streams.

use crate::Error;
use crate::object::{Dict, Object, Reference};

const MAX_DEPTH: usize = 64;
/// Objects are larger in memory than in the file, up to 16 times.
const MAX_ITEMS: usize = 4_000_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Token<'a> {
    Int(i64),
    Real(f64),
    Name(Vec<u8>),
    String(Vec<u8>),
    ArrayStart,
    ArrayEnd,
    DictStart,
    DictEnd,
    Keyword(&'a [u8]),
    End,
}

pub fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

pub fn is_regular(byte: u8) -> bool {
    !is_space(byte) && !is_delimiter(byte)
}

pub fn hex_value(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

/// The first position of `needle` in `data` at or after `from`.
pub fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let tail = data.get(from..)?;
    let found = tail.windows(needle.len()).position(|part| part == needle);
    found.map(|index| from + index)
}

pub struct Parser<'a> {
    data: &'a [u8],
    pub pos: usize,
    items: usize,
}

impl<'a> Parser<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            items: 0,
        }
    }

    pub fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    pub fn error(&self, message: &'static str) -> Error {
        Error::Syntax {
            offset: self.pos,
            message,
        }
    }

    pub fn skip_space(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
                    self.pos += 1;
                }
            } else if is_space(byte) {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// Reads one token. Always advances unless it returns `End`.
    pub fn token(&mut self) -> Token<'a> {
        self.skip_space();
        let Some(byte) = self.peek() else {
            return Token::End;
        };
        let start = self.pos;
        self.pos += 1;
        match byte {
            b'/' => Token::Name(self.name()),
            b'(' => Token::String(self.literal_string()),
            b'[' => Token::ArrayStart,
            b']' => Token::ArrayEnd,
            b'<' if self.peek() == Some(b'<') => {
                self.pos += 1;
                Token::DictStart
            }
            b'<' => Token::String(self.hex_string()),
            b'>' if self.peek() == Some(b'>') => {
                self.pos += 1;
                Token::DictEnd
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                self.pos = start;
                self.number()
            }
            b'>' | b')' | b'{' | b'}' => Token::Keyword(&self.data[start..self.pos]),
            _ => {
                while self.peek().is_some_and(is_regular) {
                    self.pos += 1;
                }
                Token::Keyword(&self.data[start..self.pos])
            }
        }
    }

    fn name(&mut self) -> Vec<u8> {
        let mut name = Vec::new();
        while let Some(byte) = self.peek().filter(|&b| is_regular(b)) {
            self.pos += 1;
            let escaped = match (byte, self.data.get(self.pos..self.pos + 2)) {
                (b'#', Some(&[high, low])) => hex_value(high).zip(hex_value(low)),
                _ => None,
            };
            if let Some((high, low)) = escaped {
                self.pos += 2;
                name.push(high << 4 | low);
            } else {
                name.push(byte);
            }
        }
        name
    }

    fn number(&mut self) -> Token<'a> {
        let start = self.pos;
        let mut negative = false;
        while let Some(sign @ (b'+' | b'-')) = self.peek() {
            negative |= sign == b'-';
            self.pos += 1;
        }
        let first = self.pos;
        self.skip_digits();
        let mut digits = self.pos - first;
        let real = self.peek() == Some(b'.');
        if real {
            self.pos += 1;
            let fraction = self.pos;
            self.skip_digits();
            digits += self.pos - fraction;
        }
        if digits == 0 {
            return Token::Keyword(&self.data[start..self.pos]);
        }
        let text = std::str::from_utf8(&self.data[first..self.pos]).unwrap_or("0");
        if !real && let Ok(value) = text.parse::<i64>() {
            return Token::Int(if negative { -value } else { value });
        }
        let value = text.parse().unwrap_or(0f64).min(f64::from(f32::MAX));
        Token::Real(if negative { -value } else { value })
    }

    fn skip_digits(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    /// Reads up to the closing parenthesis, or to the end when it is missing.
    fn literal_string(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        while let Some(byte) = self.peek() {
            self.pos += 1;
            match byte {
                b'(' => {
                    depth += 1;
                    out.push(byte);
                }
                b')' if depth == 0 => break,
                b')' => {
                    depth -= 1;
                    out.push(byte);
                }
                b'\r' => {
                    self.skip_line_feed();
                    out.push(b'\n');
                }
                b'\\' => self.escape(&mut out),
                _ => out.push(byte),
            }
        }
        out
    }

    fn skip_line_feed(&mut self) {
        if self.peek() == Some(b'\n') {
            self.pos += 1;
        }
    }

    fn escape(&mut self, out: &mut Vec<u8>) {
        let Some(byte) = self.peek() else { return };
        self.pos += 1;
        match byte {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'b' => out.push(8),
            b'f' => out.push(0x0C),
            b'\n' => {}
            b'\r' => self.skip_line_feed(),
            b'0'..=b'7' => {
                let mut code = u32::from(byte - b'0');
                for _ in 0..2 {
                    let Some(digit) = self.peek().filter(|b| (b'0'..=b'7').contains(b)) else {
                        break;
                    };
                    self.pos += 1;
                    code = code * 8 + u32::from(digit - b'0');
                }
                out.push(code as u8);
            }
            _ => out.push(byte),
        }
    }

    fn hex_string(&mut self) -> Vec<u8> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b != b'>') {
            self.pos += 1;
        }
        let digits: Vec<u8> = self.data[start..self.pos]
            .iter()
            .filter_map(|&b| hex_value(b))
            .collect();
        self.pos = (self.pos + 1).min(self.data.len());
        digits
            .chunks(2)
            .map(|pair| pair[0] << 4 | pair.get(1).copied().unwrap_or(0))
            .collect()
    }

    pub fn object(&mut self) -> Result<Object, Error> {
        let token = self.token();
        self.object_from(token, 0)
    }

    /// Reads the object that starts with `token`, which was already read.
    pub fn object_from(&mut self, token: Token<'a>, depth: usize) -> Result<Object, Error> {
        // The limit is for one object, not for a whole content stream.
        self.items = if depth == 0 { 1 } else { self.items + 1 };
        if self.items > MAX_ITEMS {
            return Err(Error::LimitExceeded("an object has too many parts"));
        }
        if depth > MAX_DEPTH {
            return Err(self.error("objects are nested too deeply"));
        }
        Ok(match token {
            Token::Int(value) => self.reference(value).unwrap_or(Object::Int(value)),
            Token::Real(value) => Object::Real(value),
            Token::Name(name) => Object::Name(name),
            Token::String(bytes) => Object::String(bytes),
            Token::ArrayStart => {
                let mut items = Vec::new();
                loop {
                    match self.token() {
                        Token::ArrayEnd => break,
                        token => items.push(self.object_from(token, depth + 1)?),
                    }
                }
                Object::Array(items)
            }
            Token::DictStart => Object::Dict(self.dict(depth)?),
            Token::Keyword(b"null") => Object::Null,
            Token::Keyword(b"true") => Object::Bool(true),
            Token::Keyword(b"false") => Object::Bool(false),
            Token::Keyword(_) => return Err(self.error("unexpected word")),
            Token::ArrayEnd | Token::DictEnd => return Err(self.error("unexpected bracket")),
            Token::End => return Err(self.error("unexpected end")),
        })
    }

    fn dict(&mut self, depth: usize) -> Result<Dict, Error> {
        let mut dict = Dict::default();
        loop {
            let key = match self.token() {
                Token::DictEnd => return Ok(dict),
                Token::Name(name) => name,
                // Not allowed here; drop it and keep the rest.
                token => {
                    self.object_from(token, depth + 1)?;
                    continue;
                }
            };
            match self.token() {
                Token::DictEnd => {
                    dict.entries.push((key, Object::Null));
                    return Ok(dict);
                }
                token => {
                    let value = self.object_from(token, depth + 1)?;
                    dict.entries.push((key, value));
                }
            }
        }
    }

    /// Reads `generation R` after an object number.
    fn reference(&mut self, number: i64) -> Option<Object> {
        let number = u32::try_from(number).ok()?;
        let start = self.pos;
        if let Token::Int(generation) = self.token()
            && let Ok(generation) = u32::try_from(generation)
            && self.token() == Token::Keyword(b"R")
        {
            return Some(Object::Reference(Reference { number, generation }));
        }
        self.pos = start;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &[u8]) -> Object {
        Parser::new(text, 0).object().unwrap()
    }

    #[test]
    fn numbers() {
        for (text, value) in [("0", 0), ("+17", 17), ("-98", -98), ("0012", 12)] {
            assert_eq!(parse(text.as_bytes()), Object::Int(value));
        }
        for (text, value) in [
            ("34.5", 34.5),
            ("-3.62", -3.62),
            ("4.", 4.0),
            ("-.002", -0.002),
            ("99999999999999999999", 1e20),
        ] {
            assert_eq!(parse(text.as_bytes()), Object::Real(value));
        }
    }

    // The examples of PDF 32000-1, 7.3.4 and 7.3.5.
    #[test]
    fn strings() {
        for (text, value) in [
            (&b"(a (nested) string)"[..], &b"a (nested) string"[..]),
            (b"(two\\\r\nparts \\\nhere)", b"twoparts here"),
            (b"(line\r\nend\rend)", b"line\nend\nend"),
            (b"(\\245\\307 \\0053 \\53 \\q\\))", b"\xA5\xC7 \x053 + q)"),
            (b"<4E6F76 20\n73686D6F7A>", b"Nov shmoz"),
            (b"<901FA>", b"\x90\x1F\xA0"),
            (b"()", b""),
        ] {
            assert_eq!(parse(text), Object::String(value.to_vec()));
        }
    }

    #[test]
    fn names() {
        for (text, value) in [
            (
                "/A;Name_With-Various***Characters?",
                "A;Name_With-Various***Characters?",
            ),
            ("/Lime#20Green", "Lime Green"),
            ("/paired#28#29parentheses", "paired()parentheses"),
            ("/A#42", "AB"),
            ("/50#", "50#"),
            ("/", ""),
        ] {
            assert_eq!(
                parse(text.as_bytes()),
                Object::Name(value.as_bytes().to_vec())
            );
        }
    }

    #[test]
    fn containers() {
        let object = parse(b"<</A[1 0 R 2 3 true null]%c\n/B<</C(x)>>/D>>");
        let dict = object.as_dict().unwrap();
        assert_eq!(
            dict.get("A").unwrap().as_array().unwrap(),
            [
                Object::Reference(Reference {
                    number: 1,
                    generation: 0
                }),
                Object::Int(2),
                Object::Int(3),
                Object::Bool(true),
                Object::Null
            ]
        );
        let inner = dict.get("B").unwrap().as_dict().unwrap();
        assert_eq!(inner.get("C").unwrap().as_string(), Some(&b"x"[..]));
        assert_eq!(dict.get("D"), Some(&Object::Null));
    }

    #[test]
    fn deep_nesting_is_an_error() {
        assert!(Parser::new(&b"[".repeat(100_000), 0).object().is_err());
        assert!(Parser::new(&b"<</A".repeat(100_000), 0).object().is_err());
    }
}
