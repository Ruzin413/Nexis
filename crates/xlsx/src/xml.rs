//! XML helpers: locating elements by byte range for patching, attributes,
//! text, escaping and the `_xHHHH_` escapes of SpreadsheetML strings.

use std::ops::Range;

use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::Error;

/// A part's text. A leading byte-order mark is skipped.
pub(crate) fn utf8<'a>(bytes: &'a [u8], part: &str) -> Result<&'a str, Error> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_err(|_| Error::Xml(format!("{part} is not UTF-8")))
}

pub(crate) fn xml_error(part: &str, e: impl std::fmt::Display) -> Error {
    Error::Xml(format!("{part}: {e}"))
}

/// An element found in a document, by byte offsets into it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Node {
    /// Local name, without prefix.
    pub local: String,
    /// `x:` for an element named `x:row`, empty without a prefix.
    pub prefix: String,
    pub start: usize,
    /// End of the start tag.
    pub tag_end: usize,
    /// Start of the end tag; `tag_end` for an empty element.
    pub inner_end: usize,
    pub end: usize,
    pub empty: bool,
}

impl Node {
    /// An element whose start tag is `start..end`; its own end is set when
    /// the end tag is found.
    pub fn new(e: &BytesStart<'_>, start: usize, end: usize, empty: bool) -> Node {
        let (local, prefix) = names(e);
        Node {
            local,
            prefix,
            start,
            tag_end: end,
            inner_end: end,
            end,
            empty,
        }
    }

    pub fn tag<'a>(&self, xml: &'a str) -> &'a str {
        &xml[self.start..self.tag_end]
    }

    pub fn inner(&self) -> Range<usize> {
        self.tag_end..self.inner_end
    }

    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// The elements at the top level of `xml[range]`, with offsets into `xml`.
pub(crate) fn elements(xml: &str, range: Range<usize>, part: &str) -> Result<Vec<Node>, Error> {
    let offset = range.start + ed_opc::uncounted_mark(&xml[range.clone()]);
    let mut reader = Reader::from_str(&xml[range]);
    let mut nodes = Vec::new();
    let mut depth = 0usize;
    let mut open: Option<Node> = None;
    loop {
        let before = offset + reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| xml_error(part, e))?;
        let after = offset + reader.buffer_position() as usize;
        match event {
            Event::Start(e) => {
                if depth == 0 {
                    let (local, prefix) = names(&e);
                    open = Some(Node {
                        local,
                        prefix,
                        start: before,
                        tag_end: after,
                        inner_end: after,
                        end: after,
                        empty: false,
                    });
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| xml_error(part, "unexpected end tag"))?;
                if depth == 0
                    && let Some(mut node) = open.take()
                {
                    node.inner_end = before;
                    node.end = after;
                    nodes.push(node);
                }
            }
            Event::Empty(e) if depth == 0 => {
                let (local, prefix) = names(&e);
                nodes.push(Node {
                    local,
                    prefix,
                    start: before,
                    tag_end: after,
                    inner_end: after,
                    end: after,
                    empty: true,
                });
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if depth != 0 {
        return Err(xml_error(part, "unclosed element"));
    }
    Ok(nodes)
}

/// The document element.
pub(crate) fn root(xml: &str, part: &str) -> Result<Node, Error> {
    elements(xml, 0..xml.len(), part)?
        .into_iter()
        .next()
        .ok_or_else(|| xml_error(part, "no root element"))
}

/// The children of `node`.
pub(crate) fn children(xml: &str, node: &Node, part: &str) -> Result<Vec<Node>, Error> {
    elements(xml, node.inner(), part)
}

fn names(e: &BytesStart<'_>) -> (String, String) {
    let name = e.name();
    let qname: &str = name.as_ref();
    match qname.split_once(':') {
        Some((prefix, local)) => (local.to_string(), format!("{prefix}:")),
        None => (qname.to_string(), String::new()),
    }
}

/// Attributes of a start tag as (qualified name, unescaped value).
pub(crate) fn tag_attrs(tag: &str, part: &str) -> Result<Vec<(String, String)>, Error> {
    let mut reader = Reader::from_str(tag);
    reader.config_mut().check_end_names = false;
    match reader.read_event().map_err(|e| xml_error(part, e))? {
        Event::Start(e) | Event::Empty(e) => attrs(&e, part),
        _ => Err(xml_error(part, "expected a start tag")),
    }
}

pub(crate) fn attrs(e: &BytesStart<'_>, part: &str) -> Result<Vec<(String, String)>, Error> {
    let mut out = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|e| xml_error(part, e))?;
        let value = a
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| xml_error(part, e))?;
        let key: &str = a.key.as_ref();
        out.push((key.to_string(), value.into_owned()));
    }
    Ok(out)
}

/// The value of the attribute with this local name.
pub(crate) fn get<'a>(attrs: &'a [(String, String)], local: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| local_of(k) == local)
        .map(|(_, v)| v.as_str())
}

pub(crate) fn local_of(qname: &str) -> &str {
    qname.rsplit_once(':').map_or(qname, |(_, l)| l)
}

/// Rewrites a start tag: each change sets (Some) or removes (None) the
/// attribute with that qualified name. Other attributes keep their text.
pub(crate) fn set_attrs(
    tag: &str,
    changes: &[(&str, Option<&str>)],
    part: &str,
) -> Result<String, Error> {
    let mut reader = Reader::from_str(tag);
    reader.config_mut().check_end_names = false;
    let (e, empty) = match reader.read_event().map_err(|e| xml_error(part, e))? {
        Event::Start(e) => (e, false),
        Event::Empty(e) => (e, true),
        _ => return Err(xml_error(part, "expected a start tag")),
    };
    let name = e.name();
    let name: &str = name.as_ref();
    let mut out = format!("<{name}");
    let mut done = vec![false; changes.len()];
    for a in e.attributes() {
        let a = a.map_err(|e| xml_error(part, e))?;
        let key: &str = a.key.as_ref();
        match changes.iter().position(|(k, _)| *k == key) {
            Some(i) => {
                done[i] = true;
                if let Some(value) = changes[i].1 {
                    out.push_str(&format!(" {key}=\"{}\"", escape_attr(value)));
                }
            }
            None => out.push_str(&format!(" {key}=\"{}\"", a.value.replace('"', "&quot;"))),
        }
    }
    for (i, (key, value)) in changes.iter().enumerate() {
        if let (false, Some(value)) = (done[i], value) {
            out.push_str(&format!(" {key}=\"{}\"", escape_attr(value)));
        }
    }
    out.push_str(if empty { "/>" } else { ">" });
    Ok(out)
}

/// Appends the text an event carries, for elements holding text.
pub(crate) fn push_text(event: &Event<'_>, out: &mut String, part: &str) -> Result<(), Error> {
    match event {
        Event::Text(t) => out.push_str(&t.xml10_content()),
        Event::CData(t) => out.push_str(&t.xml10_content()),
        Event::GeneralRef(r) => {
            if let Some(c) = r.resolve_char_ref().map_err(|e| xml_error(part, e))? {
                out.push(c);
            } else {
                let name = r.xml10_content();
                let text = resolve_predefined_entity(&name)
                    .ok_or_else(|| xml_error(part, format!("unknown entity &{name};")))?;
                out.push_str(text);
            }
        }
        _ => {}
    }
    Ok(())
}

/// The text inside an element, without its tags.
pub(crate) fn element_text(xml: &str, node: &Node, part: &str) -> Result<String, Error> {
    let mut reader = Reader::from_str(&xml[node.inner()]);
    let mut out = String::new();
    loop {
        let event = reader.read_event().map_err(|e| xml_error(part, e))?;
        if matches!(event, Event::Eof) {
            break;
        }
        push_text(&event, &mut out, part)?;
    }
    Ok(out)
}

/// The start tag as one that holds children: without the end of an empty
/// element.
pub(crate) fn open_tag(tag: &str) -> String {
    let inner = tag.trim_end_matches("/>").trim_end_matches('>');
    format!("{inner}>")
}

pub(crate) fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
    out
}

/// Decodes `_xHHHH_` escapes. A UTF-16 surrogate pair spelled as two
/// escapes becomes one character; anything that is not a valid escape stays.
pub(crate) fn decode_xstring(s: &str) -> String {
    if !s.contains("_x") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match escape_unit(rest) {
            Some(unit) if (0xD800..0xDC00).contains(&unit) => {
                match escape_unit(&rest[7..]).filter(|low| (0xDC00..0xE000).contains(low)) {
                    Some(low) => {
                        let c = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                        out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                        rest = &rest[14..];
                    }
                    None => {
                        out.push_str(&rest[..7]);
                        rest = &rest[7..];
                    }
                }
            }
            Some(unit) => match char::from_u32(unit) {
                Some(c) => {
                    out.push(c);
                    rest = &rest[7..];
                }
                None => {
                    out.push_str(&rest[..7]);
                    rest = &rest[7..];
                }
            },
            None => {
                out.push_str("_x");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The code unit of an escape at the start of `s`.
fn escape_unit(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() < 7 || &b[..2] != b"_x" || b[6] != b'_' {
        return None;
    }
    let hex = std::str::from_utf8(&b[2..6]).ok()?;
    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Encodes text for a SpreadsheetML string: characters XML cannot hold and
/// carriage returns become `_xHHHH_`, and text that looks like an escape
/// gets its underscore escaped. The result still needs XML escaping.
pub(crate) fn encode_xstring(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        let forbidden = matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{D}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}');
        if forbidden {
            out.push_str(&format!("_x{:04X}_", c as u32));
        } else if c == '_' && escape_unit(&s[i..]).is_some() {
            out.push_str("_x005F_");
        } else {
            out.push(c);
        }
    }
    out
}

/// A `<t>` element (with this prefix) holding `text`.
pub(crate) fn t_element(prefix: &str, text: &str) -> String {
    let preserve = text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace)
        || text.contains(['\n', '\t', '\r'])
        || text.contains("  ");
    let body = escape_text(&encode_xstring(text));
    if preserve {
        format!("<{prefix}t xml:space=\"preserve\">{body}</{prefix}t>")
    } else {
        format!("<{prefix}t>{body}</{prefix}t>")
    }
}

/// Applies non-overlapping replacements, given in any order.
pub(crate) fn splice(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(xml.len() + edits.iter().map(|e| e.1.len()).sum::<usize>());
    let mut at = 0;
    for (range, text) in edits {
        out.push_str(&xml[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&xml[at..]);
    out
}

/// Where a new child goes so that `order` (the schema's sequence) holds:
/// before the first existing child that comes after `name`.
pub(crate) fn insert_at(parent: &Node, children: &[Node], order: &[&str], name: &str) -> usize {
    let rank = |n: &str| order.iter().position(|o| *o == n);
    let mine = rank(name).unwrap_or(order.len());
    children
        .iter()
        .find(|c| rank(&c.local).is_some_and(|r| r > mine))
        .map_or(parent.inner_end, |c| c.start)
}

/// Shortest text that reads back as the same number.
pub(crate) fn number(n: f64) -> String {
    let a = n.abs();
    if a != 0.0 && !(1e-5..1e15).contains(&a) {
        format!("{n:e}")
    } else {
        format!("{n}")
    }
}
