//! Finds the objects of a file: cross-reference tables and streams, and a scan
//! of the whole file when those are missing or wrong.

use std::collections::{HashMap, HashSet};

use crate::filter::{self, Decoded};
use crate::object::{Dict, Object, Source, Stream};
use crate::parse::{Parser, Token, find, is_space};
use crate::{Error, Limits};

/// The largest object number a PDF file may use (PDF 32000-1, annex C).
pub const MAX_NUMBER: u32 = 8_388_607;
/// How far `N G obj` may stretch.
const HEADER_LENGTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Free,
    /// The object lies in `start..end` of the file.
    InFile {
        start: usize,
        end: usize,
    },
    InStream {
        stream: u32,
    },
}

pub type Entries = HashMap<u32, Entry>;

/// Where the last cross-reference section is, and whether it is a stream.
pub fn last_section(file: &[u8]) -> Option<(usize, bool)> {
    let start = file.windows(9).rposition(|part| part == b"startxref")?;
    let Token::Int(offset) = Parser::new(file, start + 9).token() else {
        return None;
    };
    let offset = usize::try_from(offset).ok()?;
    let is_stream = Parser::new(file, offset).token() != Token::Keyword(b"xref");
    Some((offset, is_stream))
}

/// The generation in the header of the object at `start`.
pub fn generation(file: &[u8], start: usize) -> u32 {
    let mut parser = Parser::new(file, start);
    parser.token();
    match parser.token() {
        Token::Int(generation) => generation.clamp(0, 65535) as u32,
        _ => 0,
    }
}

/// Entries and trailer as the file states them. Fails when they are damaged.
pub fn load(file: &[u8], limits: &Limits) -> Result<(Entries, Dict), Error> {
    let start = file
        .windows(9)
        .rposition(|part| part == b"startxref")
        .ok_or(Error::Damaged("the cross-reference table is missing"))?;
    let mut entries = Entries::new();
    let mut trailer = Dict::default();
    let mut visited = HashSet::new();
    // Sections may not overlap much, or reading them would take forever.
    let mut budget = file.len().saturating_mul(4);
    let mut decoded_budget = limits.object_stream_bytes;

    let mut next = match Parser::new(file, start + 9).token() {
        Token::Int(offset) => Some(offset),
        _ => return Err(Error::Damaged("the cross-reference table is missing")),
    };
    while let Some(offset) = next.and_then(|n| usize::try_from(n).ok()) {
        if !visited.insert(offset) {
            break;
        }
        let section = read_section(file, offset, &mut budget, &mut decoded_budget)?;
        add(&mut entries, section.used);
        // In a hybrid file the table marks as free what only the stream lists.
        if let Some(offset) = section.trailer.get("XRefStm").and_then(Object::as_int)
            && let Ok(offset) = usize::try_from(offset)
            && visited.insert(offset)
        {
            let hidden = read_section(file, offset, &mut budget, &mut decoded_budget)?;
            add(&mut entries, hidden.used);
            add(&mut entries, hidden.free);
        }
        add(&mut entries, section.free);
        next = section.trailer.get("Prev").and_then(Object::as_int);
        merge(&mut trailer, section.trailer);
    }

    let broken: Vec<u32> = entries
        .iter()
        .filter(|(number, entry)| match entry {
            Entry::InFile { start, .. } => !has_header(file, *start, **number),
            _ => false,
        })
        .map(|(number, _)| *number)
        .collect();
    if !broken.is_empty() {
        let found: HashMap<u32, usize> = scan(file).objects.into_iter().collect();
        for number in broken {
            match found.get(&number) {
                Some(&start) => entries.insert(number, Entry::InFile { start, end: 0 }),
                None => entries.insert(number, Entry::Free),
            };
        }
    }
    set_ends(&mut entries, file.len());
    Ok((entries, trailer))
}

fn add(entries: &mut Entries, new: Vec<(u32, Entry)>) {
    for (number, entry) in new {
        entries.entry(number).or_insert(entry);
    }
}

/// Adds the keys that `trailer` does not have yet.
fn merge(trailer: &mut Dict, older: Dict) {
    let known: HashSet<Vec<u8>> = trailer.entries.iter().map(|(k, _)| k.clone()).collect();
    let new = older
        .entries
        .into_iter()
        .filter(|(k, _)| !known.contains(k));
    trailer.entries.extend(new);
}

/// An object ends before the next one starts. Knowing that keeps the time to
/// read all objects proportional to the size of the file.
fn set_ends(entries: &mut Entries, file_length: usize) {
    let mut starts: Vec<usize> = entries
        .values()
        .filter_map(|entry| match entry {
            Entry::InFile { start, .. } => Some(*start),
            _ => None,
        })
        .collect();
    starts.sort_unstable();
    for entry in entries.values_mut() {
        if let Entry::InFile { start, end } = entry {
            let next = starts.partition_point(|other| other <= start);
            *end = starts.get(next).copied().unwrap_or(file_length);
        }
    }
}

/// Reads `N G obj` and returns N.
fn header(parser: &mut Parser) -> Option<u32> {
    let Token::Int(number) = parser.token() else {
        return None;
    };
    let Token::Int(_) = parser.token() else {
        return None;
    };
    let number = u32::try_from(number).ok()?;
    (parser.token() == Token::Keyword(b"obj")).then_some(number)
}

fn has_header(file: &[u8], start: usize, number: u32) -> bool {
    let end = start.saturating_add(HEADER_LENGTH).min(file.len());
    header(&mut Parser::new(&file[..end], start)) == Some(number)
}

/// Reads the indirect object in `start..end`. `length` turns a stream's
/// `/Length` into a number.
pub fn read_object(
    file: &[u8],
    start: usize,
    end: usize,
    length: impl FnOnce(&Object) -> Option<i64>,
) -> Result<Object, Error> {
    let end = end.min(file.len());
    let mut parser = Parser::new(&file[..end], start);
    if header(&mut parser).is_none() {
        return Err(parser.error("expected an object"));
    }
    let object = match parser.token() {
        // `1 0 obj endobj`
        Token::Keyword(b"endobj") => return Ok(Object::Null),
        token => parser.object_from(token, 0)?,
    };
    let Object::Dict(dict) = object else {
        return Ok(object);
    };
    if parser.token() != Token::Keyword(b"stream") {
        return Ok(Object::Dict(dict));
    }
    let mut offset = parser.pos;
    if file.get(offset) == Some(&b'\r') {
        offset += 1;
    }
    if file.get(offset) == Some(&b'\n') {
        offset += 1;
    }
    let stated = dict
        .get("Length")
        .and_then(length)
        .and_then(|length| usize::try_from(length).ok())
        .filter(|length| {
            offset
                .checked_add(*length)
                .is_some_and(|end| end <= file.len() && ends_stream(file, end))
        });
    let length = match stated {
        Some(length) => length,
        None => {
            let body = file.get(offset..end).unwrap_or_default();
            let body = match find(body, b"endstream", 0).or_else(|| find(body, b"endobj", 0)) {
                Some(length) => &body[..length],
                None => body,
            };
            let body = body.strip_suffix(b"\n").unwrap_or(body);
            body.strip_suffix(b"\r").unwrap_or(body).len()
        }
    };
    Ok(Object::Stream(Stream {
        dict,
        offset,
        length,
        source: Source::File,
    }))
}

fn ends_stream(file: &[u8], end: usize) -> bool {
    let rest = &file[end..];
    let space = rest.iter().take(8).take_while(|&&b| is_space(b)).count();
    rest[space..].starts_with(b"endstream")
}

struct Section {
    used: Vec<(u32, Entry)>,
    free: Vec<(u32, Entry)>,
    trailer: Dict,
}

fn read_section(
    file: &[u8],
    offset: usize,
    budget: &mut usize,
    decoded_budget: &mut usize,
) -> Result<Section, Error> {
    let mut parser = Parser::new(file, offset);
    let start = offset;
    let section = if parser.token() == Token::Keyword(b"xref") {
        read_table(&mut parser)?
    } else {
        let object = read_object(file, offset, file.len(), Object::as_int)?;
        let Object::Stream(stream) = object else {
            return Err(parser.error("expected a cross-reference table"));
        };
        parser.pos = stream.offset + stream.length;
        let data = decode_plain(file, &stream, *decoded_budget)?;
        *decoded_budget -= data.len();
        read_xref_stream(stream.dict, &data)?
    };
    *budget = budget
        .checked_sub(parser.pos.saturating_sub(start))
        .ok_or(Error::Damaged("cross-reference tables overlap"))?;
    Ok(section)
}

fn read_table(parser: &mut Parser) -> Result<Section, Error> {
    let mut section = Section {
        used: Vec::new(),
        free: Vec::new(),
        trailer: Dict::default(),
    };
    let wrong = "wrong cross-reference table";
    'table: loop {
        let mut number = match parser.token() {
            Token::Keyword(b"trailer") => break,
            Token::Int(first) => u32::try_from(first).map_err(|_| parser.error(wrong))?,
            _ => return Err(parser.error(wrong)),
        };
        let Token::Int(count) = parser.token() else {
            return Err(parser.error(wrong));
        };
        for index in 0..count {
            let offset = match parser.token() {
                Token::Int(offset) => offset,
                // The count is too large.
                Token::Keyword(b"trailer") => break 'table,
                _ => return Err(parser.error(wrong)),
            };
            let Token::Int(generation) = parser.token() else {
                return Err(parser.error(wrong));
            };
            let used = match parser.token() {
                Token::Keyword(b"n") => true,
                Token::Keyword(b"f") => false,
                _ => return Err(parser.error(wrong)),
            };
            // Some writers start the first section at 1 instead of 0.
            if index == 0 && number == 1 && !used && generation == 65535 && offset == 0 {
                number = 0;
            }
            if number <= MAX_NUMBER {
                match usize::try_from(offset) {
                    Ok(start) if used && start > 0 => {
                        section.used.push((number, Entry::InFile { start, end: 0 }));
                    }
                    _ => section.free.push((number, Entry::Free)),
                }
            }
            number = number.saturating_add(1);
        }
    }
    match parser.object()? {
        Object::Dict(dict) => section.trailer = dict,
        _ => return Err(parser.error("wrong trailer")),
    }
    Ok(section)
}

fn read_xref_stream(dict: Dict, data: &[u8]) -> Result<Section, Error> {
    const WRONG: Error = Error::Damaged("wrong cross-reference stream");
    if !dict.is_type("XRef") {
        return Err(WRONG);
    }
    let ints = |key: &str| -> Option<Vec<usize>> {
        let items = dict.get(key)?.as_array()?;
        items
            .iter()
            .map(|item| usize::try_from(item.as_int()?).ok())
            .collect()
    };
    let widths = ints("W").ok_or(WRONG)?;
    let &[kind_width, first_width, second_width, ..] = widths.as_slice() else {
        return Err(WRONG);
    };
    if widths.iter().any(|&width| width > 8) || widths.len() > 16 {
        return Err(WRONG);
    }
    let row: usize = widths.iter().sum();
    if row == 0 {
        return Err(WRONG);
    }
    let size = dict.get("Size").and_then(Object::as_int).unwrap_or(0);
    let index = ints("Index").unwrap_or_else(|| vec![0, usize::try_from(size).unwrap_or(0)]);

    let mut section = Section {
        used: Vec::new(),
        free: Vec::new(),
        trailer: Dict::default(),
    };
    let mut rows = data.chunks_exact(row);
    let field = |bytes: &[u8]| bytes.iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
    for &[first, count] in index.as_chunks().0 {
        for (position, row) in rows.by_ref().take(count).enumerate() {
            let Some(number) = first
                .checked_add(position)
                .and_then(|number| u32::try_from(number).ok())
                .filter(|&number| number <= MAX_NUMBER)
            else {
                continue;
            };
            let (kind, rest) = row.split_at(kind_width);
            let first = field(&rest[..first_width]);
            debug_assert!(rest.len() >= first_width + second_width);
            // A missing type means 1; other types are to be read as null.
            match if kind_width == 0 { 1 } else { field(kind) } {
                1 if first > 0 => {
                    let start = usize::try_from(first).unwrap_or(usize::MAX);
                    section.used.push((number, Entry::InFile { start, end: 0 }));
                }
                2 => {
                    if let Ok(stream) = u32::try_from(first) {
                        section.used.push((number, Entry::InStream { stream }));
                    }
                }
                _ => section.free.push((number, Entry::Free)),
            }
        }
    }
    section.trailer = dict;
    Ok(section)
}

/// Decodes a stream whose dictionary has no references that matter.
fn decode_plain(file: &[u8], stream: &Stream, limit: usize) -> Result<Vec<u8>, Error> {
    let data = file
        .get(stream.offset..stream.offset.saturating_add(stream.length))
        .unwrap_or_default();
    let filters = filters(&stream.dict, "Filter", "DecodeParms", |o| Ok(o.clone()))?;
    match filter::decode(data, filters, limit)? {
        Decoded::Data(data) => Ok(data),
        Decoded::Image { .. } => Err(Error::Damaged("an image where data was expected")),
    }
}

/// The filter names of a stream with their settings.
pub fn filters(
    dict: &Dict,
    filter_key: &str,
    params_key: &str,
    resolve: impl Fn(&Object) -> Result<Object, Error>,
) -> Result<Vec<(Vec<u8>, Dict)>, Error> {
    let get = |key: &str| dict.get(key).map_or(Ok(Object::Null), &resolve);
    let list = |object: Object| match object {
        Object::Array(items) => items,
        other => vec![other],
    };
    let names = list(get(filter_key)?);
    let params = list(get(params_key)?);
    let mut filters = Vec::new();
    // One more than `decode` accepts, so that it reports the error.
    for (index, name) in names.iter().take(17).enumerate() {
        match resolve(name)? {
            Object::Name(name) => {
                let params = params.get(index).map_or(Ok(Object::Null), &resolve)?;
                filters.push((name, params.as_dict().cloned().unwrap_or_default()));
            }
            Object::Null => {}
            _ => return Err(Error::Damaged("wrong stream filter")),
        }
    }
    Ok(filters)
}

struct Scan {
    /// Object numbers with their positions, in file order.
    objects: Vec<(u32, usize)>,
    /// Positions after each `trailer`.
    trailers: Vec<usize>,
}

/// Looks for `N G obj` in the whole file, except inside streams.
fn scan(file: &[u8]) -> Scan {
    let mut found = Scan {
        objects: Vec::new(),
        trailers: Vec::new(),
    };
    let mut more_streams = true;
    let mut pos = 0;
    while pos < file.len() {
        let rest = &file[pos..];
        if rest.starts_with(b"obj") {
            if let Some((number, start)) = header_before(file, pos) {
                found.objects.push((number, start));
            }
            pos += 3;
        } else if rest.starts_with(b"stream") {
            pos += 6;
            let opens =
                matches!(file.get(pos), Some(b'\r' | b'\n')) && !file[..pos - 6].ends_with(b"end");
            if opens && more_streams && !found.objects.is_empty() {
                match find(file, b"endstream", pos) {
                    Some(end) => pos = end + 9,
                    None => more_streams = false,
                }
            }
        } else if rest.starts_with(b"trailer") {
            pos += 7;
            found.trailers.push(pos);
        } else {
            pos += 1;
        }
    }
    found
}

/// Reads `N G ` backwards from the `obj` at `pos`.
fn header_before(file: &[u8], pos: usize) -> Option<(u32, usize)> {
    let floor = pos.saturating_sub(HEADER_LENGTH);
    let back = |mut end: usize, test: fn(&u8) -> bool| {
        while end > floor && test(&file[end - 1]) {
            end -= 1;
        }
        end
    };
    let space: fn(&u8) -> bool = |b| is_space(*b);
    let generation_end = back(pos, space);
    let generation = back(generation_end, u8::is_ascii_digit);
    let number_end = back(generation, space);
    let start = back(number_end, u8::is_ascii_digit);
    if generation == generation_end || number_end == generation || start == number_end {
        return None;
    }
    let number = std::str::from_utf8(&file[start..number_end]).ok()?;
    let number = number.parse().ok()?;
    (number <= MAX_NUMBER).then_some((number, start))
}

/// Builds the entries and the trailer from the objects in the file.
pub fn rebuild(file: &[u8], limits: &Limits) -> Result<(Entries, Dict), Error> {
    let found = scan(file);
    let mut entries = Entries::new();
    let mut trailers: Vec<(usize, Dict)> = Vec::new();
    let mut budget = limits.object_stream_bytes;
    for (index, &(number, start)) in found.objects.iter().enumerate() {
        let end = found
            .objects
            .get(index + 1)
            .map_or(file.len(), |next| next.1);
        entries.insert(number, Entry::InFile { start, end });
        let Ok(Object::Stream(stream)) = read_object(file, start, end, Object::as_int) else {
            continue;
        };
        if stream.dict.is_type("ObjStm") {
            let Ok(data) = decode_plain(file, &stream, budget) else {
                continue;
            };
            budget -= data.len();
            for (inner, _) in object_stream_index(&stream.dict, &data) {
                if inner <= MAX_NUMBER {
                    entries.insert(inner, Entry::InStream { stream: number });
                }
            }
        } else if stream.dict.is_type("XRef") {
            trailers.push((start, stream.dict));
        }
    }
    // Only the last trailers matter; each is parsed up to the next one.
    let first = found.trailers.len().saturating_sub(64);
    for (index, &start) in found.trailers.iter().enumerate().skip(first) {
        let end = found.trailers.get(index + 1).copied();
        let mut parser = Parser::new(&file[..end.unwrap_or(file.len())], start);
        if let Ok(Object::Dict(dict)) = parser.object() {
            trailers.push((start, dict));
        }
    }
    trailers.sort_by_key(|(start, _)| *start);
    let mut trailer = Dict::default();
    for (_, dict) in trailers.into_iter().rev().take(64) {
        merge(&mut trailer, dict);
    }
    Ok((entries, trailer))
}

/// The numbers and positions of the objects in an object stream.
pub fn object_stream_index(dict: &Dict, data: &[u8]) -> Vec<(u32, usize)> {
    let int = |key: &str| {
        let value = dict.get(key).and_then(Object::as_int)?;
        usize::try_from(value).ok()
    };
    let (Some(count), Some(first)) = (int("N"), int("First")) else {
        return Vec::new();
    };
    let mut parser = Parser::new(&data[..first.min(data.len())], 0);
    let mut index = Vec::new();
    for _ in 0..count {
        let (Token::Int(number), Token::Int(offset)) = (parser.token(), parser.token()) else {
            break;
        };
        if let (Ok(number), Ok(offset)) = (u32::try_from(number), usize::try_from(offset))
            && let Some(start) = first.checked_add(offset).filter(|&s| s < data.len())
        {
            index.push((number, start));
        }
    }
    index
}
