//! Writes objects, and changes as an incremental update: the original bytes
//! stay as they are and what is new follows them.

use std::io::Write;

use ed_pdf::crypt::md5;

use crate::document::Document;
use crate::object::{Dict, Object, Reference};
use crate::xref::{self, Entry};

fn is_regular(byte: u8) -> bool {
    byte.is_ascii_graphic() && !b"()<>[]{}/%#".contains(&byte)
}

fn write_name(out: &mut Vec<u8>, name: &[u8]) {
    out.push(b'/');
    for &byte in name {
        if is_regular(byte) {
            out.push(byte);
        } else {
            let _ = write!(out, "#{byte:02X}");
        }
    }
}

pub fn write_dict(out: &mut Vec<u8>, dict: &Dict) {
    out.extend(b"<<");
    for (key, value) in &dict.entries {
        write_name(out, key);
        out.push(b' ');
        write_object(out, value);
        out.push(b'\n');
    }
    out.extend(b">>");
}

/// Writes an object; of a stream only the dictionary.
pub fn write_object(out: &mut Vec<u8>, object: &Object) {
    match object {
        Object::Null => out.extend(b"null"),
        Object::Bool(value) => out.extend(value.to_string().as_bytes()),
        Object::Int(value) => out.extend(value.to_string().as_bytes()),
        Object::Real(value) => {
            // Exponents are not allowed.
            let text = if value.is_finite() {
                format!("{value:.6}")
            } else {
                "0".to_owned()
            };
            let text = if text.contains('.') {
                text.trim_end_matches('0').trim_end_matches('.')
            } else {
                &text
            };
            out.extend(if text == "-0" { b"0" } else { text.as_bytes() });
        }
        Object::Name(name) => write_name(out, name),
        Object::String(bytes) => {
            if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                out.push(b'(');
                for &byte in bytes {
                    if b"()\\".contains(&byte) {
                        out.push(b'\\');
                    }
                    out.push(byte);
                }
                out.push(b')');
            } else {
                out.push(b'<');
                for byte in bytes {
                    let _ = write!(out, "{byte:02X}");
                }
                out.push(b'>');
            }
        }
        Object::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                write_object(out, item);
            }
            out.push(b']');
        }
        Object::Dict(dict) => write_dict(out, dict),
        Object::Stream(stream) => write_dict(out, &stream.dict),
        Object::Reference(Reference { number, generation }) => {
            let _ = write!(out, "{number} {generation} R");
        }
    }
}

/// What a cross-reference table says of a file.
struct Table {
    /// Object number, position and generation, by number.
    rows: Vec<(u32, usize, u32)>,
}

impl Table {
    /// The rows in groups of numbers that follow one another.
    fn groups(&self) -> impl Iterator<Item = &[(u32, usize, u32)]> {
        self.rows.chunk_by(|a, b| b.0 == a.0 + 1)
    }

    fn write_plain(&self, out: &mut Vec<u8>, trailer: &Dict) {
        out.extend(b"xref\n");
        for group in self.groups() {
            let _ = writeln!(out, "{} {}", group[0].0, group.len());
            for (number, start, generation) in group {
                let kind = if *number == 0 { 'f' } else { 'n' };
                let _ = writeln!(out, "{start:010} {generation:05} {kind} ");
            }
        }
        out.extend(b"trailer\n");
        write_dict(out, trailer);
    }

    fn write_stream(&self, out: &mut Vec<u8>, trailer: &Dict, number: u32) {
        let mut data = Vec::new();
        let mut index = Vec::new();
        for group in self.groups() {
            index.extend([group[0].0, group.len() as u32].map(|v| Object::Int(v.into())));
            for (number, start, generation) in group {
                data.push(u8::from(*number != 0));
                data.extend(&(*start as u64).to_be_bytes()[2..]);
                data.extend(&generation.to_be_bytes()[2..]);
            }
        }
        let mut dict = trailer.clone();
        dict.set("Type", Object::name("XRef"));
        dict.set("W", Object::Array([1, 6, 2].map(Object::Int).to_vec()));
        dict.set("Index", Object::Array(index));
        dict.set("Length", Object::Int(data.len() as i64));
        let _ = writeln!(out, "{number} 0 obj");
        write_dict(out, &dict);
        out.extend(b"\nstream\n");
        out.extend(data);
        out.extend(b"\nendstream\nendobj");
    }
}

impl Document {
    /// The file with all changes. The bytes of the original come first and
    /// unchanged; without changes nothing follows them.
    pub fn save(&self) -> Vec<u8> {
        let mut out = self.data().to_vec();
        if self.changed().is_empty() {
            return out;
        }
        if !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        let previous = if self.was_rebuilt() {
            None
        } else {
            xref::last_section(self.data())
        };
        let mut rows = vec![(0, 0, 65535)];
        let mut write = |out: &mut Vec<u8>, number: u32, object: &Object| {
            let generation = self.generation(number);
            rows.push((number, out.len(), generation));
            let _ = writeln!(out, "{number} {generation} obj");
            self.write_whole(out, object, number, generation);
            out.extend(b"\nendobj\n");
        };
        for (number, object) in self.changed() {
            write(&mut out, *number, object);
        }
        let mut kept = Vec::new();
        if previous.is_none() {
            // The table is missing or wrong, so the new one lists all.
            for number in self.numbers() {
                if self.changed().contains_key(&number) {
                    continue;
                }
                match self.entry(number) {
                    Some(Entry::InStream { .. }) => {
                        if let Ok(object) = self.object(number) {
                            write(&mut out, number, &object);
                        }
                    }
                    Some(Entry::InFile { start, .. }) => {
                        kept.push((number, start, self.generation(number)));
                    }
                    _ => {}
                }
            }
        }
        rows.extend(kept);
        rows.sort_unstable();

        let mut trailer = Dict::default();
        for key in ["Root", "Info", "Encrypt"] {
            if let Some(value) = self.trailer().get(key) {
                trailer.set(key, value.clone());
            }
        }
        let new_id = md5(&[&out.len().to_le_bytes()[..], &out[self.data().len()..]].concat());
        let new_id = Object::String(new_id.to_vec());
        let id = self.lookup(self.trailer(), "ID").ok();
        let first = id.and_then(|id| id.as_array()?.first().cloned());
        let first = first.unwrap_or_else(|| new_id.clone());
        trailer.set("ID", Object::Array(vec![first, new_id]));
        if let Some((offset, _)) = previous {
            trailer.set("Prev", Object::Int(offset as i64));
        }

        let start = out.len();
        let highest = rows.last().map_or(0, |row| row.0);
        let size = self.trailer().get("Size").and_then(Object::as_int);
        let size = size.unwrap_or(0).max(i64::from(highest) + 1);
        // A file with cross-reference streams must go on with them.
        if previous.is_some_and(|(_, is_stream)| is_stream) {
            let number = self.new_number();
            rows.push((number, start, 0));
            trailer.set("Size", Object::Int(size.max(i64::from(number) + 1)));
            Table { rows }.write_stream(&mut out, &trailer, number);
        } else {
            trailer.set("Size", Object::Int(size));
            Table { rows }.write_plain(&mut out, &trailer);
        }
        let _ = write!(out, "\nstartxref\n{start}\n%%EOF\n");
        out
    }

    fn write_whole(&self, out: &mut Vec<u8>, object: &Object, number: u32, generation: u32) {
        let mut object = object.clone();
        let mut data = None;
        if let Object::Stream(stream) = &mut object {
            let mut own = self.raw(stream).into_owned();
            if let Some(security) = self.security() {
                own = security.encrypt_stream(&stream.dict, number, generation, &own);
            }
            stream.dict.set("Length", Object::Int(own.len() as i64));
            data = Some(own);
        }
        if let Some(security) = self.security() {
            security.close_object(&mut object, number, generation);
        }
        write_object(out, &object);
        if let Some(data) = data {
            out.extend(b"\nstream\n");
            out.extend(data);
            out.extend(b"\nendstream");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Parser;

    #[test]
    fn objects_read_back_as_they_were() {
        let mut dict = Dict::default();
        dict.set("A#/ b", Object::Name(b"\xff(x)".to_vec()));
        dict.set("S", Object::String(b"a(b\\c) ".to_vec()));
        dict.set("T", Object::String(vec![0xfe, 0xff, 9, 0]));
        dict.set(
            "N",
            Object::Array(vec![Object::Real(-0.25), Object::Int(-7), Object::Null]),
        );
        let mut out = Vec::new();
        write_object(&mut out, &Object::Dict(dict.clone()));
        assert_eq!(Parser::new(&out, 0).object(), Ok(Object::Dict(dict)));

        for (value, text) in [
            (1.0, "1"),
            (0.1 + 0.2, "0.3"),
            (-1e-9, "0"),
            (1e10, "10000000000"),
            (f64::NAN, "0"),
        ] {
            let mut out = Vec::new();
            write_object(&mut out, &Object::Real(value));
            assert_eq!(String::from_utf8(out).unwrap(), text);
        }
    }
}
