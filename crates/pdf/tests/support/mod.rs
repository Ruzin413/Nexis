//! Independent structural checker for PDF files produced by `ed-pdf`.
//! It follows `startxref`, validates every cross-reference offset, inflates
//! every stream and checks stream lengths.

#![allow(dead_code)]

use std::ops::Range;

pub struct CheckedPdf {
    pub objects: Vec<CheckedObject>,
    pub root: u32,
    pub info: Option<u32>,
    pub size: usize,
}

pub struct CheckedObject {
    pub number: u32,
    /// Object body between `N 0 obj\n` and `endobj` (without the final newline).
    pub body: Vec<u8>,
    pub stream: Option<CheckedStream>,
}

pub struct CheckedStream {
    pub dict: String,
    pub compressed: Vec<u8>,
    pub inflated: Vec<u8>,
}

impl CheckedPdf {
    pub fn object(&self, number: u32) -> &CheckedObject {
        &self.objects[(number - 1) as usize]
    }

    pub fn stream(&self, number: u32) -> &CheckedStream {
        self.object(number)
            .stream
            .as_ref()
            .expect("object is a stream")
    }

    pub fn inflated_text(&self, number: u32) -> String {
        String::from_utf8(self.stream(number).inflated.clone()).expect("stream is UTF-8")
    }

    pub fn pages(&self) -> Vec<&CheckedObject> {
        self.objects
            .iter()
            .filter(|object| body_text(object).contains("/Type /Page /Parent"))
            .collect()
    }

    pub fn objects_with_text(&self, needle: &str) -> Vec<&CheckedObject> {
        self.objects
            .iter()
            .filter(|object| body_text(object).contains(needle))
            .collect()
    }
}

pub fn body_text(object: &CheckedObject) -> String {
    String::from_utf8_lossy(&object.body).into_owned()
}

pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(haystack.len());
    }
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

fn skip_ws(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\n' | b'\r' | b'\t') {
        index += 1;
    }
    index
}

fn parse_usize(bytes: &[u8], index: usize) -> (usize, usize) {
    let mut end = index;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    assert!(end > index, "expected digits");
    let value = std::str::from_utf8(&bytes[index..end])
        .unwrap()
        .parse()
        .unwrap();
    (value, end)
}

pub fn extract_int(text: &str, key: &str) -> Option<i64> {
    let start = text.find(key)? + key.len();
    let rest = text[start..].trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

pub fn extract_ref(text: &str, key: &str) -> Option<(u32, u32)> {
    let start = text.find(key)? + key.len();
    let rest = text[start..].trim_start();
    let mut parts = rest.split_whitespace();
    let number: u32 = parts.next()?.parse().ok()?;
    let generation: u32 = parts.next()?.parse().ok()?;
    if parts.next()? != "R" {
        return None;
    }
    Some((number, generation))
}

pub fn check_pdf(bytes: &[u8]) -> CheckedPdf {
    assert!(bytes.starts_with(b"%PDF-1.7\n"), "header must be PDF 1.7");
    assert_eq!(&bytes[9..15], b"%\xE2\xE3\xCF\xD3\n", "binary comment line");

    let startxref = rfind(bytes, b"startxref").expect("startxref");
    let mut cursor = skip_ws(bytes, startxref + b"startxref".len());
    let (xref_offset, after_offset) = parse_usize(bytes, cursor);
    cursor = skip_ws(bytes, after_offset);
    assert!(
        bytes[cursor..].starts_with(b"%%EOF"),
        "file must end with %%EOF"
    );
    assert!(bytes[cursor + 5..].iter().all(|b| b.is_ascii_whitespace()));

    assert!(xref_offset < bytes.len());
    assert!(
        bytes[xref_offset..].starts_with(b"xref\n"),
        "startxref must point at xref"
    );
    let mut p = xref_offset + b"xref\n".len();
    let line_end = p + find(&bytes[p..], b"\n").expect("xref subsection line");
    let header = std::str::from_utf8(&bytes[p..line_end]).unwrap();
    let mut parts = header.split_whitespace();
    assert_eq!(parts.next(), Some("0"), "xref starts at object 0");
    let count: usize = parts.next().expect("xref count").parse().unwrap();
    assert_eq!(parts.next(), None, "one xref subsection");
    p = line_end + 1;
    let entries_start = p;

    assert_eq!(
        &bytes[entries_start..entries_start + 20],
        b"0000000000 65535 f \n",
        "object 0 must be the free head"
    );

    let mut objects = Vec::new();
    for number in 1..count {
        let entry_start = entries_start + number * 20;
        let entry = &bytes[entry_start..entry_start + 20];
        let text = std::str::from_utf8(entry).expect("xref entry is ASCII");
        assert_eq!(text.len(), 20);
        assert_eq!(&text[10..11], " ");
        assert_eq!(&text[11..16], "00000");
        assert_eq!(&text[16..20], " n \n");
        let offset: usize = text[0..10].parse().unwrap();
        assert!(offset < xref_offset, "object offset before xref");
        let prefix = format!("{number} 0 obj\n");
        assert!(
            bytes[offset..].starts_with(prefix.as_bytes()),
            "xref entry {number} offset {offset} does not point at `{number} 0 obj`"
        );
        let body_start = offset + prefix.len();
        let after = &bytes[body_start..];
        let stream_marker = b">>\nstream\n";
        let endobj_marker = b"\nendobj";
        let stream_pos = find(after, stream_marker);
        let endobj_pos = find(after, endobj_marker).expect("endobj");
        match stream_pos {
            Some(s) if s < endobj_pos => {
                let dict_end = s + 2;
                let dict = String::from_utf8_lossy(&after[..dict_end]).into_owned();
                assert!(dict.starts_with("<<") && dict.ends_with(">>"));
                assert!(
                    dict.contains("/Filter /FlateDecode"),
                    "stream uses FlateDecode"
                );
                let length = extract_int(&dict, "/Length ").expect("stream /Length");
                assert!(length >= 0);
                let data_start = body_start + s + stream_marker.len();
                let data_end = data_start + length as usize;
                assert!(data_end <= bytes.len());
                let compressed = bytes[data_start..data_end].to_vec();
                let endstream = b"\nendstream\nendobj";
                assert!(
                    bytes[data_end..].starts_with(endstream),
                    "object {number}: /Length must span exactly to endstream"
                );
                let inflated = miniz_oxide::inflate::decompress_to_vec_zlib(&compressed)
                    .unwrap_or_else(|error| panic!("object {number}: inflate failed: {error:?}"));
                if let Some(length1) = extract_int(&dict, "/Length1 ") {
                    assert_eq!(
                        inflated.len(),
                        length1 as usize,
                        "object {number}: inflated font length must equal /Length1"
                    );
                }
                objects.push(CheckedObject {
                    number: number as u32,
                    body: bytes[body_start..data_end + b"\nendstream".len()].to_vec(),
                    stream: Some(CheckedStream {
                        dict,
                        compressed,
                        inflated,
                    }),
                });
            }
            _ => {
                objects.push(CheckedObject {
                    number: number as u32,
                    body: bytes[body_start..body_start + endobj_pos].to_vec(),
                    stream: None,
                });
            }
        }
    }

    let mut t = entries_start + count * 20;
    assert!(bytes[t..].starts_with(b"trailer\n"), "trailer follows xref");
    t += b"trailer\n".len();
    let trailer = std::str::from_utf8(&bytes[t..startxref]).unwrap().trim();
    assert!(trailer.starts_with("<<") && trailer.ends_with(">>"));
    let size = extract_int(trailer, "/Size ").expect("/Size") as usize;
    assert_eq!(size, count, "trailer /Size matches xref entry count");
    let (root, root_gen) = extract_ref(trailer, "/Root ").expect("/Root");
    assert_eq!(root_gen, 0);
    assert!(root >= 1 && root < count as u32);
    let info = extract_ref(trailer, "/Info ").map(|(number, generation)| {
        assert_eq!(generation, 0);
        assert!(number >= 1 && number < count as u32);
        number
    });

    CheckedPdf {
        objects,
        root,
        info,
        size: count,
    }
}

/// Decodes a PDF literal string, including the enclosing parentheses.
pub fn decode_literal_string(input: &[u8]) -> Vec<u8> {
    assert_eq!(input.first(), Some(&b'('));
    assert_eq!(input.last(), Some(&b')'));
    let body = &input[1..input.len() - 1];
    let mut out = Vec::new();
    let mut i = 0;
    while i < body.len() {
        match body[i] {
            b'\\' => {
                i += 1;
                match body[i] {
                    b'n' => {
                        out.push(b'\n');
                        i += 1;
                    }
                    b'r' => {
                        out.push(b'\r');
                        i += 1;
                    }
                    b't' => {
                        out.push(b'\t');
                        i += 1;
                    }
                    b'b' => {
                        out.push(0x08);
                        i += 1;
                    }
                    b'f' => {
                        out.push(0x0C);
                        i += 1;
                    }
                    b'(' | b')' | b'\\' => {
                        out.push(body[i]);
                        i += 1;
                    }
                    b'0'..=b'7' => {
                        let mut value = 0u32;
                        let mut digits = 0;
                        while i < body.len() && digits < 3 && (b'0'..=b'7').contains(&body[i]) {
                            value = value * 8 + u32::from(body[i] - b'0');
                            i += 1;
                            digits += 1;
                        }
                        out.push(value as u8);
                    }
                    other => {
                        out.push(other);
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

pub fn decode_name(input: &str) -> String {
    let bytes = input
        .strip_prefix('/')
        .expect("name starts with slash")
        .as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let value = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
            out.push(u8::from_str_radix(value, 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Parsed form of an object written by `encode_object` (the subset used in
/// proptests, without streams).
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Name(String),
    String(Vec<u8>),
    HexString(Vec<u8>),
    Array(Vec<Parsed>),
    Dict(Vec<(String, Parsed)>),
    Reference(u32),
}

/// Independent recursive parser for our object serialization. Returns the
/// parsed object and the number of bytes consumed.
pub fn parse_object(input: &[u8]) -> (Parsed, usize) {
    let (parsed, end) = parse_at(input, 0);
    (parsed, end)
}

fn parse_at(input: &[u8], start: usize) -> (Parsed, usize) {
    let i = skip_ws(input, start);
    let rest = &input[i..];
    if rest.starts_with(b"null") {
        return (Parsed::Null, i + 4);
    }
    if rest.starts_with(b"true") {
        return (Parsed::Bool(true), i + 4);
    }
    if rest.starts_with(b"false") {
        return (Parsed::Bool(false), i + 5);
    }
    if rest.starts_with(b"<<") {
        let mut j = i + 2;
        let mut entries = Vec::new();
        loop {
            j = skip_ws(input, j);
            if input[j..].starts_with(b">>") {
                return (Parsed::Dict(entries), j + 2);
            }
            assert_eq!(input[j], b'/');
            let (key, next) = parse_name_at(input, j);
            j = skip_ws(input, next);
            let (value, after) = parse_at(input, j);
            entries.push((key, value));
            j = after;
        }
    }
    if rest.starts_with(b"<") {
        let mut j = i + 1;
        let mut out = Vec::new();
        while input[j] != b'>' {
            let pair = std::str::from_utf8(&input[j..j + 2]).unwrap();
            out.push(u8::from_str_radix(pair, 16).unwrap());
            j += 2;
        }
        return (Parsed::HexString(out), j + 1);
    }
    if rest.starts_with(b"(") {
        let mut j = i + 1;
        let mut depth = 1usize;
        while depth > 0 {
            match input[j] {
                b'\\' => j += 2,
                b'(' => {
                    depth += 1;
                    j += 1;
                }
                b')' => {
                    depth -= 1;
                    j += 1;
                }
                _ => j += 1,
            }
        }
        return (Parsed::String(decode_literal_string(&input[i..j])), j);
    }
    if rest.starts_with(b"[") {
        let mut j = i + 1;
        let mut items = Vec::new();
        loop {
            j = skip_ws(input, j);
            if input[j] == b']' {
                return (Parsed::Array(items), j + 1);
            }
            let (value, after) = parse_at(input, j);
            items.push(value);
            j = after;
        }
    }
    if rest.starts_with(b"/") {
        let (name, end) = parse_name_at(input, i);
        return (Parsed::Name(name), end);
    }
    // number or reference
    let mut j = i;
    while j < input.len() && matches!(input[j], b'0'..=b'9' | b'+' | b'-' | b'.') {
        j += 1;
    }
    assert!(j > i, "expected number");
    let token = std::str::from_utf8(&input[i..j]).unwrap();
    if token.contains('.') {
        return (Parsed::Real(token.parse().unwrap()), j);
    }
    // A whole number beyond i64 can only come from a real.
    let Ok(value) = token.parse::<i64>() else {
        return (Parsed::Real(token.parse().unwrap()), j);
    };
    if value >= 1 && value <= u32::MAX as i64 {
        let after_num = skip_ws(input, j);
        let mut k = after_num;
        while k < input.len() && input[k].is_ascii_digit() {
            k += 1;
        }
        if k > after_num && std::str::from_utf8(&input[after_num..k]).unwrap() == "0" {
            let after_gen = skip_ws(input, k);
            if input[after_gen..].starts_with(b"R") {
                return (Parsed::Reference(value as u32), after_gen + 1);
            }
        }
    }
    (Parsed::Int(value), j)
}

fn parse_name_at(input: &[u8], start: usize) -> (String, usize) {
    let mut j = start + 1;
    while j < input.len() {
        let byte = input[j];
        let delimiter = matches!(
            byte,
            b' ' | b'\n'
                | b'\r'
                | b'\t'
                | b'('
                | b')'
                | b'<'
                | b'>'
                | b'['
                | b']'
                | b'{'
                | b'}'
                | b'/'
                | b'%'
        );
        if delimiter {
            break;
        }
        j += 1;
    }
    let raw = std::str::from_utf8(&input[start..j]).unwrap();
    (decode_name(raw), j)
}

pub fn range(start: usize, end: usize) -> Range<usize> {
    start..end
}
