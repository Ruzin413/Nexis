//! PDF objects as they stand in a file.
//!
//! `ed_pdf::Object` is made for writing: it has no generation numbers, its
//! names must be UTF-8 and its streams hold uncompressed data. Files break all
//! three, so the reader has its own type.

use std::sync::Arc;

/// An indirect reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    pub number: u32,
    pub generation: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A name without the leading slash and with `#xx` decoded. Usually but
    /// not always UTF-8.
    Name(Vec<u8>),
    /// A literal or hexadecimal string.
    String(Vec<u8>),
    Array(Vec<Object>),
    Dict(Dict),
    Stream(Stream),
    Reference(Reference),
}

impl Object {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::Real(value) if value.fract() == 0.0 && value.abs() < 1e15 => Some(*value as i64),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(*value as f64),
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn as_string(&self) -> Option<&[u8]> {
        match self {
            Self::String(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Object]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The dictionary, also that of a stream.
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) => Some(dict),
            Self::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    pub fn as_stream(&self) -> Option<&Stream> {
        match self {
            Self::Stream(stream) => Some(stream),
            _ => None,
        }
    }

    pub fn as_reference(&self) -> Option<Reference> {
        match self {
            Self::Reference(reference) => Some(*reference),
            _ => None,
        }
    }

    pub(crate) fn name(name: &str) -> Self {
        Self::Name(name.as_bytes().to_vec())
    }

    pub(crate) fn reference(number: u32) -> Self {
        Self::Reference(Reference {
            number,
            generation: 0,
        })
    }

    pub(crate) fn numbers(values: &[f64]) -> Self {
        Self::Array(values.iter().map(|value| Self::Real(*value)).collect())
    }

    pub(crate) fn is_name(&self, name: &str) -> bool {
        self.as_name() == Some(name.as_bytes())
    }
}

/// A dictionary, in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict {
    pub entries: Vec<(Vec<u8>, Object)>,
}

impl Dict {
    /// The value of `key`. Of a repeated key the last one counts.
    pub fn get(&self, key: &str) -> Option<&Object> {
        self.get_bytes(key.as_bytes())
    }

    pub fn get_bytes(&self, key: &[u8]) -> Option<&Object> {
        let entry = self.entries.iter().rev().find(|(name, _)| name == key);
        entry.map(|(_, value)| value)
    }

    pub(crate) fn set(&mut self, key: &str, value: Object) {
        self.remove(key);
        self.entries.push((key.as_bytes().to_vec(), value));
    }

    pub(crate) fn remove(&mut self, key: &str) {
        self.entries.retain(|(name, _)| name != key.as_bytes());
    }

    pub(crate) fn is_type(&self, name: &str) -> bool {
        self.get("Type").is_some_and(|value| value.is_name(name))
    }
}

/// Where the data of a stream is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Source {
    #[default]
    File,
    /// In the file, encrypted for the object with this number.
    Protected {
        number: u32,
        generation: u32,
    },
    /// In memory, until the document is saved.
    Memory(Arc<Vec<u8>>),
}

/// A stream. The data stays in the file; `Document::decode` reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub dict: Dict,
    /// Where the encoded data starts in the file.
    pub offset: usize,
    /// Length of the encoded data.
    pub length: usize,
    pub(crate) source: Source,
}

impl Stream {
    /// A stream that is not in the file yet.
    pub(crate) fn new(dict: Dict, data: Vec<u8>) -> Self {
        Self {
            dict,
            offset: 0,
            length: data.len(),
            source: Source::Memory(Arc::new(data)),
        }
    }
}
