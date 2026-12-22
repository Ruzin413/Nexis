//! CMaps: which codes a string holds, and the character or text of a code.

use std::collections::HashMap;

use crate::object::Object;
use crate::parse::{Parser, Token};

const MAX_CODE_SPACES: usize = 100;

/// A map from codes, with ranges kept as ranges so that a few bytes in the
/// file cannot fill the memory.
#[derive(Clone, Debug)]
pub struct RangeMap<V> {
    single: HashMap<u32, V>,
    ranges: Vec<(u32, u32, V)>,
}

impl<V> Default for RangeMap<V> {
    fn default() -> Self {
        Self {
            single: HashMap::new(),
            ranges: Vec::new(),
        }
    }
}

impl<V> RangeMap<V> {
    pub fn insert(&mut self, code: u32, value: V) {
        self.single.insert(code, value);
    }

    pub fn insert_range(&mut self, first: u32, last: u32, value: V) {
        if first == last {
            self.insert(first, value);
        } else if first < last {
            self.ranges.push((first, last, value));
        }
    }

    /// Must be called after the last insertion.
    pub fn finish(&mut self) {
        self.ranges.sort_by_key(|(first, ..)| *first);
    }

    /// The value for `code` and its distance from the start of its range.
    pub fn get(&self, code: u32) -> Option<(u32, &V)> {
        if let Some(value) = self.single.get(&code) {
            return Some((0, value));
        }
        let end = self.ranges.partition_point(|(first, ..)| *first <= code);
        // Ranges should not overlap; look at a few in case they do.
        let near = self.ranges[..end].iter().rev().take(8);
        let mut near = near.filter(|(_, last, _)| code <= *last);
        near.next().map(|(first, _, value)| (code - first, value))
    }
}

/// The `/Encoding` of a composite font: splits strings into codes and gives
/// the character number (CID) of each.
#[derive(Clone, Debug, Default)]
pub struct CodeMap {
    /// Code length in bytes, first and last code.
    spaces: Vec<(usize, u32, u32)>,
    /// `None`: codes are CIDs.
    cids: Option<RangeMap<u32>>,
}

impl CodeMap {
    /// Two-byte codes that are the CIDs.
    pub fn identity() -> Self {
        Self::default()
    }

    /// Takes the next code off `bytes`, which must not be empty.
    pub fn next(&self, bytes: &mut &[u8]) -> (u32, usize) {
        let mut code = 0;
        for length in 1..=bytes.len().min(4) {
            code = code << 8 | u32::from(bytes[length - 1]);
            let matches = |&&(size, first, last): &&(usize, u32, u32)| {
                size == length
                    && (0..size as u32).all(|i| {
                        let byte = |n: u32| n >> (8 * i) & 0xFF;
                        (byte(first)..=byte(last)).contains(&byte(code))
                    })
            };
            if self.spaces.iter().find(matches).is_some() {
                *bytes = &bytes[length..];
                return (code, length);
            }
        }
        let shortest = self.spaces.iter().map(|(size, ..)| *size).min();
        let length = shortest.unwrap_or(2).clamp(1, bytes.len());
        let code = bytes[..length]
            .iter()
            .fold(0, |n, &b| n << 8 | u32::from(b));
        *bytes = &bytes[length..];
        (code, length)
    }

    pub fn cid(&self, code: u32) -> u32 {
        match &self.cids {
            None => code,
            Some(cids) => cids
                .get(code)
                .map_or(0, |(offset, first)| first.saturating_add(offset)),
        }
    }

    pub fn parse(data: &[u8]) -> Self {
        let mut spaces = Vec::new();
        let mut cids = RangeMap::default();
        sections(data, |section, operands| match (section, operands) {
            (Section::CodeSpace, [Object::String(first), Object::String(last)]) => {
                if (1..=4).contains(&first.len()) && spaces.len() < MAX_CODE_SPACES {
                    spaces.push((first.len(), code_of(first), code_of(last)));
                }
            }
            (Section::CidChar, [Object::String(code), cid]) => {
                if let Some(cid) = cid.as_int().and_then(|cid| u32::try_from(cid).ok()) {
                    cids.insert(code_of(code), cid);
                }
            }
            (Section::CidRange, [Object::String(first), Object::String(last), cid]) => {
                if let Some(cid) = cid.as_int().and_then(|cid| u32::try_from(cid).ok()) {
                    cids.insert_range(code_of(first), code_of(last), cid);
                }
            }
            _ => {}
        });
        cids.finish();
        Self {
            spaces,
            cids: Some(cids),
        }
    }
}

/// A `/ToUnicode` CMap.
#[derive(Clone, Debug, Default)]
pub struct ToUnicode(RangeMap<String>);

impl ToUnicode {
    pub fn parse(data: &[u8]) -> Self {
        let mut map = RangeMap::default();
        sections(data, |section, operands| match (section, operands) {
            (Section::BfChar, [Object::String(code), Object::String(text)]) => {
                map.insert(code_of(code), utf16(text));
            }
            (Section::BfRange, [Object::String(first), Object::String(last), target]) => {
                let (first, last) = (code_of(first), code_of(last));
                match target {
                    Object::String(text) => map.insert_range(first, last, utf16(text)),
                    Object::Array(texts) => {
                        for (code, text) in (first..=last).zip(texts) {
                            if let Object::String(text) = text {
                                map.insert(code, utf16(text));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        });
        map.finish();
        Self(map)
    }

    pub fn get(&self, code: u32) -> Option<String> {
        let (offset, text) = self.0.get(code)?;
        let mut text = text.clone();
        if offset > 0 {
            let last = text.pop()? as u32;
            text.push(char::from_u32(last.checked_add(offset)?)?);
        }
        // Some writers map codes without text to NUL.
        (!text.is_empty() && text != "\0").then_some(text)
    }
}

fn code_of(bytes: &[u8]) -> u32 {
    let bytes = bytes.iter().take(4);
    bytes.fold(0, |code, &byte| code << 8 | u32::from(byte))
}

fn utf16(bytes: &[u8]) -> String {
    if let [byte] = bytes {
        return (*byte as char).to_string();
    }
    let units = bytes
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_be_bytes(unit));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    CodeSpace,
    CidChar,
    CidRange,
    BfChar,
    BfRange,
}

/// Calls `entry` for each line of the `begin... end...` sections.
fn sections(data: &[u8], mut entry: impl FnMut(Section, &[Object])) {
    let mut parser = Parser::new(data, 0);
    let mut section = None;
    let mut operands = Vec::new();
    loop {
        match parser.token() {
            Token::End => return,
            Token::Keyword(word) => {
                section = match word {
                    b"begincodespacerange" => Some(Section::CodeSpace),
                    b"begincidchar" => Some(Section::CidChar),
                    b"begincidrange" => Some(Section::CidRange),
                    b"beginbfchar" => Some(Section::BfChar),
                    b"beginbfrange" => Some(Section::BfRange),
                    _ => None,
                };
                operands.clear();
            }
            token => {
                let object = parser.object_from(token, 0);
                let (Some(section), Ok(object)) = (section, object) else {
                    continue;
                };
                operands.push(object);
                let count = match section {
                    Section::CidRange | Section::BfRange => 3,
                    _ => 2,
                };
                if operands.len() == count {
                    entry(section, &operands);
                    operands.clear();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // PDF 32000-1, 9.10.3, example 2.
    #[test]
    fn to_unicode() {
        let map = ToUnicode::parse(
            b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
            /CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def\n\
            1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
            2 beginbfrange <0000> <005E> <0020>\n\
            <005F> <0061> [<00660066> <00660069> <00660066006C>] endbfrange\n\
            2 beginbfchar <3A51> <D840DC3E> <0070> <0915094D> endbfchar endcmap",
        );
        let get = |code| map.get(code).unwrap_or_default();
        assert_eq!(get(0), " ");
        assert_eq!(get(0x21), "A");
        assert_eq!(get(0x5E), "~");
        assert_eq!(get(0x5F), "ff");
        assert_eq!(get(0x61), "ffl");
        assert_eq!(get(0x3A51), "\u{2003E}");
        assert_eq!(get(0x70), "क्");
        assert_eq!(map.get(0x62), None);
    }

    #[test]
    fn mixed_code_lengths() {
        let map = CodeMap::parse(
            b"2 begincodespacerange <00> <80> <8140> <9FFC> endcodespacerange\n\
            1 begincidrange <20> <7E> 231 endcidrange 1 begincidchar <8140> 633 endcidchar",
        );
        let mut bytes = &b"\x21\x81\x40\x81\x01\x20"[..];
        let mut cids = Vec::new();
        while !bytes.is_empty() {
            let (code, length) = map.next(&mut bytes);
            cids.push((map.cid(code), length));
        }
        // 81 01 is in no code space and falls back to one-byte codes.
        assert_eq!(cids, [(232, 1), (633, 2), (0, 1), (0, 1), (231, 1)]);
    }

    proptest! {
        #[test]
        fn random_input_does_not_panic(
            data in proptest::collection::vec(any::<u8>(), 0..200),
            words in "(beginbfrange|begincidrange|begincodespacerange|<[0-9a-f]{0,9}>|\\[|\\]|[0-9]{1,10}| ){0,40}",
        ) {
            for source in [&data, words.as_bytes()] {
                let (codes, text) = (CodeMap::parse(source), ToUnicode::parse(source));
                let mut rest = data.as_slice();
                while !rest.is_empty() {
                    let (code, _) = codes.next(&mut rest);
                    codes.cid(code);
                    text.get(code);
                }
            }
        }
    }
}
