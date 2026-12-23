//! XML helpers: elements by byte range for patching, a small tree for one
//! paragraph at a time, attributes, text and escaping.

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

/// An element, by byte offsets into the text it was found in.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub prefix: String,
    pub local: String,
    pub start: usize,
    /// End of the start tag.
    pub tag_end: usize,
    /// Start of the end tag; `tag_end` for an empty element.
    pub inner_end: usize,
    pub end: usize,
    pub empty: bool,
    /// Indices of the children in the tree; empty outside a [`Tree`].
    pub children: Vec<usize>,
}

impl Node {
    pub fn tag<'a>(&self, xml: &'a str) -> &'a str {
        &xml[self.start..self.tag_end]
    }

    pub fn inner(&self) -> Range<usize> {
        self.tag_end..self.inner_end
    }

    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    pub fn text<'a>(&self, xml: &'a str) -> &'a str {
        &xml[self.start..self.end]
    }

    /// A WordprocessingML element with this local name.
    pub fn is(&self, w: &str, local: &str) -> bool {
        self.prefix == w && self.local == local
    }
}

fn names(e: &BytesStart<'_>) -> (String, String) {
    let name = e.name();
    let qname: &str = name.as_ref();
    match qname.split_once(':') {
        Some((prefix, local)) => (prefix.to_string(), local.to_string()),
        None => (String::new(), qname.to_string()),
    }
}

/// Every element in `xml[range]`, parents before children; the elements at
/// the top level of the range are listed in `top`.
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    pub top: Vec<usize>,
}

impl Tree {
    pub fn parse(xml: &str, range: Range<usize>, part: &str) -> Result<Tree, Error> {
        let offset = range.start + ed_opc::uncounted_mark(&xml[range.clone()]);
        let mut reader = Reader::from_str(&xml[range]);
        let mut nodes: Vec<Node> = Vec::new();
        let mut top = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        loop {
            let before = offset + reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|e| xml_error(part, e))?;
            let after = offset + reader.buffer_position() as usize;
            let (e, empty) = match event {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(_) => {
                    let i = stack
                        .pop()
                        .ok_or_else(|| xml_error(part, "unexpected end tag"))?;
                    nodes[i].inner_end = before;
                    nodes[i].end = after;
                    continue;
                }
                Event::Eof => break,
                _ => continue,
            };
            let (prefix, local) = names(&e);
            let i = nodes.len();
            nodes.push(Node {
                prefix,
                local,
                start: before,
                tag_end: after,
                inner_end: after,
                end: after,
                empty,
                children: Vec::new(),
            });
            match stack.last() {
                Some(&p) => nodes[p].children.push(i),
                None => top.push(i),
            }
            if !empty {
                stack.push(i);
            }
        }
        if !stack.is_empty() {
            return Err(xml_error(part, "unclosed element"));
        }
        Ok(Tree { nodes, top })
    }

    pub fn children(&self, i: usize) -> impl Iterator<Item = &Node> {
        self.nodes[i].children.iter().map(|c| &self.nodes[*c])
    }

    /// The first child of `i` that is the WordprocessingML element `local`.
    pub fn child(&self, i: usize, w: &str, local: &str) -> Option<usize> {
        self.nodes[i]
            .children
            .iter()
            .copied()
            .find(|c| self.nodes[*c].is(w, local))
    }

    /// The first descendant of `i` (itself excluded) with this local name,
    /// in any namespace.
    pub fn find(&self, i: usize, local: &str) -> Option<usize> {
        let mut stack: Vec<usize> = self.nodes[i].children.iter().rev().copied().collect();
        while let Some(c) = stack.pop() {
            if self.nodes[c].local == local {
                return Some(c);
            }
            stack.extend(self.nodes[c].children.iter().rev());
        }
        None
    }
}

/// The elements at the top level of `xml[range]`, streaming.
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
                    let (prefix, local) = names(&e);
                    open = Some(Node {
                        prefix,
                        local,
                        start: before,
                        tag_end: after,
                        inner_end: after,
                        end: after,
                        empty: false,
                        children: Vec::new(),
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
                let (prefix, local) = names(&e);
                nodes.push(Node {
                    prefix,
                    local,
                    start: before,
                    tag_end: after,
                    inner_end: after,
                    end: after,
                    empty: true,
                    children: Vec::new(),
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

/// Where the start tag of the document element is, without reading on.
pub(crate) fn first_tag(xml: &str, part: &str) -> Result<Range<usize>, Error> {
    let offset = ed_opc::uncounted_mark(xml);
    let mut reader = Reader::from_str(xml);
    loop {
        let start = offset + reader.buffer_position() as usize;
        match reader.read_event().map_err(|e| xml_error(part, e))? {
            Event::Start(_) | Event::Empty(_) => {
                return Ok(start..offset + reader.buffer_position() as usize);
            }
            Event::Eof => return Err(xml_error(part, "no root element")),
            _ => {}
        }
    }
}

pub(crate) fn children(xml: &str, node: &Node, part: &str) -> Result<Vec<Node>, Error> {
    elements(xml, node.inner(), part)
}

/// Attributes of a start tag as (qualified name, unescaped value).
pub(crate) fn tag_attrs(tag: &str, part: &str) -> Result<Vec<(String, String)>, Error> {
    let mut reader = Reader::from_str(tag);
    reader.config_mut().check_end_names = false;
    match reader.read_event().map_err(|e| xml_error(part, e))? {
        Event::Start(e) | Event::Empty(e) => {
            let mut out = Vec::new();
            for a in e.attributes() {
                let a = a.map_err(|e| xml_error(part, e))?;
                let value = a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|e| xml_error(part, e))?;
                let key: &str = a.key.as_ref();
                let mut value = value.into_owned();
                value.retain(|c| !is_forbidden(c));
                out.push((key.to_string(), value));
            }
            Ok(out)
        }
        _ => Err(xml_error(part, "expected a start tag")),
    }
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

/// The value of an attribute of a node, by local name. Malformed tags read
/// as having no attributes.
pub(crate) fn attr(xml: &str, node: &Node, local: &str) -> Option<String> {
    let attrs = tag_attrs(node.tag(xml), "").ok()?;
    get(&attrs, local).map(str::to_string)
}

/// Rewrites a start tag: each change sets (Some) or removes (None) the
/// attribute with that qualified name. Other attributes keep their text.
pub(crate) fn set_attrs(
    tag: &str,
    changes: &[(String, Option<String>)],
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
        match changes.iter().position(|(k, _)| k == key) {
            Some(i) => {
                done[i] = true;
                if let Some(value) = &changes[i].1 {
                    out.push_str(&format!(" {key}=\"{}\"", escape_attr(value)));
                }
            }
            None => {
                let raw: &str = &a.value;
                out.push_str(&format!(" {key}=\"{}\"", raw.replace('"', "&quot;")));
            }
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

/// Whether a start tag has any attribute.
pub(crate) fn has_attrs(tag: &str) -> bool {
    tag_attrs(tag, "").is_ok_and(|a| !a.is_empty())
}

/// The decoded text directly and indirectly inside `xml[range]`.
pub(crate) fn text_in(xml: &str, range: Range<usize>, part: &str) -> Result<String, Error> {
    let mut reader = Reader::from_str(&xml[range]);
    let mut out = String::new();
    loop {
        let event = reader.read_event().map_err(|e| xml_error(part, e))?;
        match event {
            Event::Eof => break,
            e => push_text(&e, &mut out, part)?,
        }
    }
    Ok(out)
}

/// Characters no XML file may have: control characters, mostly.
fn is_forbidden(c: char) -> bool {
    matches!(c, '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

/// A damaged file may have forbidden characters: they are left out, as no
/// document can keep them.
fn push_allowed(s: &str, out: &mut String) {
    if s.contains(is_forbidden) {
        out.extend(s.chars().filter(|c| !is_forbidden(*c)));
    } else {
        out.push_str(s);
    }
}

/// Appends the text an event carries.
pub(crate) fn push_text(event: &Event<'_>, out: &mut String, part: &str) -> Result<(), Error> {
    match event {
        Event::Text(t) => push_allowed(&t.xml10_content(), out),
        Event::CData(t) => push_allowed(&t.xml10_content(), out),
        Event::GeneralRef(r) => {
            if let Some(c) = r.resolve_char_ref().map_err(|e| xml_error(part, e))? {
                out.extend(Some(c).filter(|c| !is_forbidden(*c)));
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

/// A start tag written as an open tag: `<w:p a="1"/>` becomes `<w:p a="1">`.
pub(crate) fn open_tag(tag: &str) -> String {
    match tag.strip_suffix("/>") {
        Some(t) => format!("{}>", t.trim_end()),
        None => tag.to_string(),
    }
}

/// The qualified name in a start tag.
pub(crate) fn tag_name(tag: &str) -> &str {
    let t = tag.trim_start_matches('<');
    let end = t
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(t.len());
    &t[..end]
}

/// The prefix bound to `uri` by an `xmlns:` attribute of `tag`; `Some("")`
/// for the default namespace.
pub(crate) fn prefix_for(tag: &str, uri: &str) -> Option<String> {
    let attrs = tag_attrs(tag, "").ok()?;
    attrs.iter().find_map(|(k, v)| {
        if v != uri {
            return None;
        }
        if k == "xmlns" {
            Some(String::new())
        } else {
            k.strip_prefix("xmlns:").map(str::to_string)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_order_mark_does_not_shift_the_places() {
        let xml = "<a>\u{FEFF}<b>\u{1F574}</b><c/></a>";
        let whole = elements(xml, 0..xml.len(), "p").unwrap();
        let inner = Tree::parse(xml, whole[0].inner(), "p").unwrap();
        let texts: Vec<&str> = inner.nodes.iter().map(|n| n.text(xml)).collect();
        assert_eq!(texts, ["<b>\u{1F574}</b>", "<c/>"]);
        let again = elements(xml, whole[0].inner(), "p").unwrap();
        assert_eq!(again[0].text(xml), "<b>\u{1F574}</b>");
        assert_eq!(first_tag("\u{FEFF}<a/>", "p").unwrap(), 3..7);
    }

    #[test]
    fn characters_no_file_may_have_are_left_out() {
        let xml = "<t a='x\u{10}y'>one\u{1C} two&#x15;\tनेपाल</t>";
        assert_eq!(text_in(xml, 0..xml.len(), "p").unwrap(), "one two\tनेपाल");
        let attrs = tag_attrs("<t a='x\u{10}y'>", "p").unwrap();
        assert_eq!(attrs, [("a".to_string(), "xy".to_string())]);
    }
}
