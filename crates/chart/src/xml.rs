//! A small element tree of a chart part, with limits on size and depth.

use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::Error;

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 1_000_000;

#[derive(Default)]
pub(crate) struct Node<'a> {
    pub name: &'a str,
    /// The start tag as written, without the angle brackets.
    pub tag: &'a str,
    /// The whole element as written.
    pub raw: &'a str,
    from: usize,
    pub text: String,
    pub children: Vec<Node<'a>>,
}

fn local(qname: &str) -> &str {
    qname.rsplit_once(':').map_or(qname, |(_, l)| l)
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Xml(e.to_string())
}

pub(crate) fn parse(xml: &str) -> Result<Node<'_>, Error> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut count = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(bad)?;
        let after = reader.buffer_position() as usize;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(_) | Event::Empty(_) => {
                count += 1;
                if count > MAX_NODES || stack.len() > MAX_DEPTH {
                    return Err(Error::TooLarge);
                }
                let raw = xml.get(before..after).unwrap_or("");
                let raw = raw.trim_start_matches('<').trim_end_matches('>');
                let tag = raw.strip_suffix('/').unwrap_or(raw);
                let name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or("");
                stack.push(Node {
                    name: local(name),
                    tag,
                    from: before,
                    ..Node::default()
                });
                if empty {
                    close(&mut stack, xml, after)?;
                }
            }
            Event::End(_) => close(&mut stack, xml, after)?,
            Event::Eof => break,
            Event::Text(t) => push(&mut stack, &t.xml10_content()),
            Event::CData(t) => push(&mut stack, &t.xml10_content()),
            Event::GeneralRef(r) => {
                if let Some(c) = r.resolve_char_ref().map_err(bad)? {
                    push(&mut stack, c.encode_utf8(&mut [0; 4]));
                } else {
                    let name = r.xml10_content();
                    let text = resolve_predefined_entity(&name)
                        .ok_or_else(|| bad(format!("unknown entity &{name};")))?;
                    push(&mut stack, text);
                }
            }
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(bad("unclosed element"));
    }
    let mut top = stack.pop().unwrap_or_default();
    if top.children.is_empty() {
        return Err(bad("no root element"));
    }
    Ok(top.children.swap_remove(0))
}

fn push(stack: &mut [Node], text: &str) {
    if let Some(n) = stack.last_mut() {
        n.text.push_str(text);
    }
}

fn close<'a>(stack: &mut Vec<Node<'a>>, xml: &'a str, end: usize) -> Result<(), Error> {
    match (stack.pop(), stack.last_mut()) {
        (Some(mut n), Some(parent)) => {
            n.raw = xml.get(n.from..end).unwrap_or("");
            if !n.children.is_empty() {
                n.text = String::new();
            }
            parent.children.push(n);
            Ok(())
        }
        _ => Err(bad("unexpected end tag")),
    }
}

impl<'a> Node<'a> {
    pub fn child(&self, name: &str) -> Option<&Node<'a>> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn all<'n>(&'n self, name: &'n str) -> impl Iterator<Item = &'n Node<'a>> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn path(&self, names: &[&str]) -> Option<&Node<'a>> {
        names.iter().try_fold(self, |n, name| n.child(name))
    }

    pub fn attr(&self, name: &str) -> Option<String> {
        let start = quick_xml::events::BytesStart::from_content(
            self.tag,
            self.tag
                .find(|c: char| c.is_whitespace())
                .unwrap_or(self.tag.len()),
        );
        start.attributes().flatten().find_map(|a| {
            let key: &str = a.key.as_ref();
            if local(key) != name {
                return None;
            }
            let v = a.normalized_value(XmlVersion::Implicit1_0).ok()?;
            Some(v.into_owned())
        })
    }

    /// The `val` attribute of the child `name`.
    pub fn val(&self, name: &str) -> Option<String> {
        self.child(name)?.attr("val")
    }

    /// A finite number in the `val` attribute of the child `name`.
    pub fn num(&self, name: &str) -> Option<f64> {
        // Percentages may be written "50" or "50%".
        let v = self.val(name)?;
        number(v.trim().trim_end_matches('%'))
    }

    /// An on/off child: absent is None, present without a value is on.
    pub fn flag(&self, name: &str) -> Option<bool> {
        let c = self.child(name)?;
        Some(!matches!(c.attr("val").as_deref(), Some("0" | "false")))
    }
}

pub(crate) fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}
