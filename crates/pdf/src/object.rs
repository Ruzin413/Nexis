//! PDF objects and their serialization, following PDF 32000-1 chapter 7.3.

use crate::Error;

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// A PDF object. Streams hold uncompressed bytes and are written with
/// `/Filter /FlateDecode` and a `/Length` that matches the compressed data,
/// unless their dictionary names a `/Filter` the bytes are already encoded
/// with.
#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A name, stored decoded (without the leading slash).
    Name(String),
    /// A literal string, stored as raw bytes.
    String(Vec<u8>),
    /// A hexadecimal string, stored as raw bytes.
    HexString(Vec<u8>),
    Array(Vec<Object>),
    Dict(Vec<(String, Object)>),
    Stream(Stream),
    /// An indirect reference to object `n` generation 0.
    Reference(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    /// Extra entries for the stream dictionary. `/Length` and `/Filter` are
    /// added when the object is written.
    pub dict: Vec<(String, Object)>,
    /// Uncompressed stream bytes.
    pub data: Vec<u8>,
}

impl Stream {
    pub fn new(data: Vec<u8>) -> Self {
        Self {
            dict: Vec::new(),
            data,
        }
    }

    pub fn with_dict(dict: Vec<(String, Object)>, data: Vec<u8>) -> Self {
        Self { dict, data }
    }
}

/// Serializes one object into a fresh buffer.
pub fn encode_object(object: &Object) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    write_object(object, &mut out)?;
    Ok(out)
}

/// Appends the serialized form of `object` to `out`.
pub fn write_object(object: &Object, out: &mut Vec<u8>) -> Result<(), Error> {
    match object {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Bool(true) => out.extend_from_slice(b"true"),
        Object::Bool(false) => out.extend_from_slice(b"false"),
        Object::Int(value) => out.extend_from_slice(value.to_string().as_bytes()),
        Object::Real(value) => out.extend_from_slice(format_real(*value)?.as_bytes()),
        Object::Name(name) => write_name(name, out),
        Object::String(bytes) => write_literal_string(bytes, out),
        Object::HexString(bytes) => write_hex_string(bytes, out),
        Object::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                write_object(item, out)?;
            }
            out.push(b']');
        }
        Object::Dict(entries) => write_dict(entries, out)?,
        Object::Stream(stream) => {
            let (data, is_flate) = pack(stream, 6);
            write_stream(&stream.dict, &data, is_flate, out)?;
        }
        Object::Reference(number) => {
            out.extend_from_slice(number.to_string().as_bytes());
            out.extend_from_slice(b" 0 R");
        }
    }
    Ok(())
}

/// The data of a stream, compressed unless it has a filter already or is
/// metadata, which programs look for without reading the file, and whether it
/// was compressed here.
pub(crate) fn pack(stream: &Stream, level: u8) -> (Vec<u8>, bool) {
    let metadata = Object::Name("Metadata".to_string());
    let stays =
        |(key, value): &(String, Object)| key == "Filter" || key == "Type" && *value == metadata;
    if stream.dict.iter().any(stays) {
        (stream.data.clone(), false)
    } else {
        let data = miniz_oxide::deflate::compress_to_vec_zlib(&stream.data, level);
        (data, true)
    }
}

pub(crate) fn write_stream(
    dict: &[(String, Object)],
    data: &[u8],
    is_flate: bool,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    out.extend_from_slice(b"<< /Length ");
    out.extend_from_slice(data.len().to_string().as_bytes());
    if is_flate {
        out.extend_from_slice(b" /Filter /FlateDecode");
    }
    for (key, value) in dict {
        out.push(b' ');
        write_name(key, out);
        out.push(b' ');
        write_object(value, out)?;
    }
    out.extend_from_slice(b" >>\nstream\n");
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    Ok(())
}

fn write_dict(entries: &[(String, Object)], out: &mut Vec<u8>) -> Result<(), Error> {
    out.extend_from_slice(b"<<");
    for (key, value) in entries {
        out.push(b' ');
        write_name(key, out);
        out.push(b' ');
        write_object(value, out)?;
    }
    if !entries.is_empty() {
        out.push(b' ');
    }
    out.extend_from_slice(b">>");
    Ok(())
}

/// Writes a name, escaping whitespace, delimiters and non-ASCII bytes as
/// `#xx` as required by PDF 32000-1 7.3.5.
pub fn write_name(name: &str, out: &mut Vec<u8>) {
    out.push(b'/');
    for &byte in name.as_bytes() {
        let escape = byte == b'#'
            || !(0x21..=0x7E).contains(&byte)
            || matches!(
                byte,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
            );
        if escape {
            out.push(b'#');
            out.push(HEX[usize::from(byte >> 4)]);
            out.push(HEX[usize::from(byte & 0x0F)]);
        } else {
            out.push(byte);
        }
    }
}

/// Writes a literal string, escaping delimiters, backslash and control bytes
/// as required by PDF 32000-1 7.3.4.2.
pub fn write_literal_string(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'(');
    for &byte in bytes {
        match byte {
            b'(' => out.extend_from_slice(b"\\("),
            b')' => out.extend_from_slice(b"\\)"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            0x20..=0x7E => out.push(byte),
            _ => {
                out.push(b'\\');
                out.push(b'0' + ((byte >> 6) & 0x07));
                out.push(b'0' + ((byte >> 3) & 0x07));
                out.push(b'0' + (byte & 0x07));
            }
        }
    }
    out.push(b')');
}

fn write_hex_string(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'<');
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)]);
        out.push(HEX[usize::from(byte & 0x0F)]);
    }
    out.push(b'>');
}

/// Formats a real number without exponent notation, rounded to six decimal
/// places and with trailing zeros removed.
pub fn format_real(value: f64) -> Result<String, Error> {
    format_real_places(value, 6)
}

/// Like [`format_real`] with a chosen number of decimal places.
pub(crate) fn format_real_places(value: f64, places: usize) -> Result<String, Error> {
    if !value.is_finite() {
        return Err(Error::NonFiniteNumber);
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    let mut text = format!("{value:.places$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" || text.is_empty() {
        text = "0".to_string();
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(object: &Object) -> String {
        String::from_utf8(encode_object(object).unwrap()).unwrap()
    }

    fn encode_name(name: &str) -> String {
        let mut out = Vec::new();
        write_name(name, &mut out);
        String::from_utf8(out).unwrap()
    }

    /// Minimal independent decoder for literal strings, from PDF 32000-1
    /// 7.3.4.2.
    fn decode_literal(input: &[u8]) -> Vec<u8> {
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
                b'(' | b')' => unreachable!("balanced parentheses are not tested here"),
                b => {
                    out.push(b);
                    i += 1;
                }
            }
        }
        out
    }

    /// Independent decoder for names, from PDF 32000-1 7.3.5.
    fn decode_name(input: &str) -> String {
        let bytes = input.strip_prefix('/').unwrap().as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let hi = (bytes[i + 1] as char).to_digit(16).unwrap() as u8;
                let lo = (bytes[i + 2] as char).to_digit(16).unwrap() as u8;
                out.push((hi << 4) | lo);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn string_escaping_matches_specification_examples() {
        assert_eq!(
            text(&Object::String(b"This is a string".to_vec())),
            "(This is a string)"
        );
        assert_eq!(
            text(&Object::String(
                b"Strings may contain newlines\nand such.".to_vec()
            )),
            r"(Strings may contain newlines\nand such.)"
        );
        let balanced = b"Strings may contain balanced parentheses ( ) and special characters (*!&}^% and so on).";
        let encoded = encode_object(&Object::String(balanced.to_vec())).unwrap();
        assert_eq!(
            encoded,
            br"(Strings may contain balanced parentheses \( \) and special characters \(*!&}^% and so on\).)"
                .to_vec()
        );
        assert_eq!(decode_literal(&encoded), balanced.to_vec());

        let controls = b"These \n two \r strings \t are \x08 equal.";
        let encoded = encode_object(&Object::String(controls.to_vec())).unwrap();
        assert_eq!(
            encoded,
            br"(These \n two \r strings \t are \b equal.)".to_vec()
        );
        assert_eq!(decode_literal(&encoded), controls.to_vec());

        assert_eq!(text(&Object::String(vec![b'(', b')', b'\\'])), r"(\(\)\\)");
        assert_eq!(text(&Object::String(vec![0, 0x0C, 0xFF])), r"(\000\f\377)");
        assert_eq!(text(&Object::String(b"a\r\nb".to_vec())), r"(a\r\nb)");
    }

    #[test]
    fn literal_strings_roundtrip_every_byte() {
        let bytes: Vec<u8> = (0..=255).collect();
        let encoded = encode_object(&Object::String(bytes.clone())).unwrap();
        assert!(encoded.iter().all(|b| b.is_ascii()));
        assert_eq!(decode_literal(&encoded), bytes);
    }

    #[test]
    fn name_escaping_matches_specification_examples() {
        assert_eq!(encode_name("Name"), "/Name");
        assert_eq!(
            encode_name("A;Name_With-Various***Characters?"),
            "/A;Name_With-Various***Characters?"
        );
        assert_eq!(encode_name("1.2"), "/1.2");
        assert_eq!(encode_name("$$"), "/$$");
        assert_eq!(encode_name("@pattern"), "/@pattern");
        assert_eq!(encode_name("Lime Green"), "/Lime#20Green");
        assert_eq!(
            encode_name("paired()parentheses"),
            "/paired#28#29parentheses"
        );
        assert_eq!(encode_name("The_Key_of_F#_Minor"), "/The_Key_of_F#23_Minor");

        assert_eq!(decode_name("/A#42"), "AB");
        assert_eq!(decode_name(&encode_name("Lime Green")), "Lime Green");
        assert_eq!(
            decode_name(&encode_name("The_Key_of_F#_Minor")),
            "The_Key_of_F#_Minor"
        );
        assert_eq!(decode_name(&encode_name("a/b%c[d]<e>")), "a/b%c[d]<e>");
        assert_eq!(encode_name("a/b%c[d]<e>"), "/a#2Fb#25c#5Bd#5D#3Ce#3E");
    }

    #[test]
    fn reals_never_use_exponent_form() {
        assert_eq!(format_real(0.0).unwrap(), "0");
        assert_eq!(format_real(-0.0).unwrap(), "0");
        assert_eq!(format_real(-12.5).unwrap(), "-12.5");
        assert_eq!(format_real(1.0 / 3.0).unwrap(), "0.333333");
        assert_eq!(format_real(595.280029296875).unwrap(), "595.280029");
        for value in [
            1e20,
            1e-20,
            f64::MAX,
            f64::MIN_POSITIVE,
            -1e100,
            123456.789012345,
        ] {
            let rendered = format_real(value).unwrap();
            assert!(
                !rendered.contains('e') && !rendered.contains('E'),
                "{rendered}"
            );
            assert!(rendered.parse::<f64>().is_ok(), "{rendered}");
        }
        assert_eq!(format_real(f64::NAN), Err(Error::NonFiniteNumber));
        assert_eq!(format_real(f64::INFINITY), Err(Error::NonFiniteNumber));
        assert_eq!(format_real(f64::NEG_INFINITY), Err(Error::NonFiniteNumber));
    }

    #[test]
    fn hex_strings_and_containers() {
        assert_eq!(text(&Object::HexString(vec![0x00, 0xAB, 0xFF])), "<00ABFF>");
        assert_eq!(text(&Object::Null), "null");
        assert_eq!(text(&Object::Bool(true)), "true");
        assert_eq!(text(&Object::Bool(false)), "false");
        assert_eq!(text(&Object::Int(-42)), "-42");
        assert_eq!(text(&Object::Reference(7)), "7 0 R");
        assert_eq!(text(&Object::Array(vec![])), "[]");
        assert_eq!(
            text(&Object::Array(vec![Object::Int(1), Object::Real(2.5)])),
            "[1 2.5]"
        );
        assert_eq!(text(&Object::Dict(vec![])), "<<>>");
        assert_eq!(
            text(&Object::Dict(vec![
                ("Type".to_string(), Object::Name("Catalog".to_string())),
                ("Count".to_string(), Object::Int(0)),
            ])),
            "<< /Type /Catalog /Count 0 >>"
        );
    }

    #[test]
    fn streams_are_zlib_compressed_with_matching_length() {
        let data = b"hello hello hello hello".to_vec();
        let encoded = encode_object(&Object::Stream(Stream::with_dict(
            vec![("Length1".to_string(), Object::Int(data.len() as i64))],
            data.clone(),
        )))
        .unwrap();
        let marker = b" /Length ";
        let start = find(&encoded, marker).unwrap() + marker.len();
        let end = start + encoded[start..].iter().position(|&b| b == b' ').unwrap();
        let length: usize = std::str::from_utf8(&encoded[start..end])
            .unwrap()
            .parse()
            .unwrap();
        assert!(find(&encoded, b" /Filter /FlateDecode").is_some());
        assert!(find(&encoded, b">>\nstream\n").is_some());
        let stream_start = find(&encoded, b"stream\n").unwrap() + b"stream\n".len();
        let compressed = &encoded[stream_start..stream_start + length];
        assert_eq!(&encoded[stream_start + length..], b"\nendstream");
        let inflated = miniz_oxide::inflate::decompress_to_vec_zlib(compressed).unwrap();
        assert_eq!(inflated, data);
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }
}
