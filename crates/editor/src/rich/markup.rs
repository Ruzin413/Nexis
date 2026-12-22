//! Reading and changing single properties in the markup that rows, cells
//! and styles were read from. The model keeps that markup and the file
//! writer starts from it, so what is changed here is saved.

use std::ops::Range;

/// One element of a piece of markup.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Element<'a> {
    /// Name without its prefix.
    pub name: &'a str,
    /// Everything in the start tag after the name.
    attrs: &'a str,
    /// What is between the tags.
    pub inner: &'a str,
    /// Without content: `<w:b/>`.
    empty: bool,
    pub whole: Range<usize>,
}

impl<'a> Element<'a> {
    /// The attribute with this name, whatever its prefix.
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        let mut rest = self.attrs;
        loop {
            let eq = rest.find('=')?;
            let key = rest[..eq].trim();
            let value = rest[eq + 1..].trim_start();
            let quote = value.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            let value = &value[1..];
            let end = value.find(quote)?;
            if local(key) == name {
                return Some(&value[..end]);
            }
            rest = &value[end + 1..];
        }
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.attr(name)?.trim().parse().ok()
    }

    pub fn child(&self, name: &str) -> Option<Element<'a>> {
        elements(self.inner).into_iter().find(|e| e.name == name)
    }

    /// Whether the switch `name`, such as `w:tblHeader`, is there and on.
    pub fn on(&self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false" | "off")))
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The end of the tag starting at `at`: the place after its `>`.
fn tag_end(xml: &str, at: usize) -> Option<usize> {
    let mut quote = None;
    for (i, c) in xml.as_bytes()[at..].iter().enumerate() {
        match quote {
            Some(q) if *c == q => quote = None,
            Some(_) => {}
            None if matches!(c, b'"' | b'\'') => quote = Some(*c),
            None if *c == b'>' => return Some(at + i + 1),
            None => {}
        }
    }
    None
}

/// The elements side by side in `xml`, without those inside them. Markup
/// that ends too early gives what came before.
pub(crate) fn elements(xml: &str) -> Vec<Element<'_>> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    // Start of the element, its name and attributes, start of its content.
    let mut open: Option<(usize, &str, &str, usize)> = None;
    let mut at = 0;
    while let Some(lt) = xml[at..].find('<').map(|i| at + i) {
        let rest = &xml[lt..];
        let skip = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start));
        if let Some((_, end)) = skip {
            match rest.find(end) {
                Some(i) => at = lt + i + end.len(),
                None => break,
            }
            continue;
        }
        let Some(end) = tag_end(xml, lt) else { break };
        at = end;
        let tag = &xml[lt + 1..end - 1];
        if let Some(name) = tag.strip_prefix('/') {
            depth = depth.saturating_sub(1);
            if depth == 0
                && let Some((start, own, attrs, inner)) = open.take()
                && local(name.trim()) == own
            {
                out.push(Element {
                    name: own,
                    attrs,
                    inner: &xml[inner..lt],
                    empty: false,
                    whole: start..end,
                });
            }
            continue;
        }
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(t) => (t, true),
            None => (tag, false),
        };
        let split = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let (name, attrs) = (local(&tag[..split]), &tag[split..]);
        match (depth, empty) {
            (0, true) => out.push(Element {
                name,
                attrs,
                inner: "",
                empty: true,
                whole: lt..end,
            }),
            (_, true) => {}
            _ => {
                if depth == 0 {
                    open = Some((lt, name, attrs, end));
                }
                depth += 1;
            }
        }
    }
    out
}

/// The outermost element of `xml`.
pub(crate) fn root(xml: &str) -> Option<Element<'_>> {
    elements(xml).into_iter().next()
}

/// The namespace prefix of the outermost element with its colon.
pub(crate) fn prefix(xml: &str) -> &str {
    let name = xml.trim_start().strip_prefix('<').unwrap_or("");
    let end = name
        .find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
        .unwrap_or(name.len());
    name[..end].rfind(':').map_or("", |i| &name[..=i])
}

/// `properties`, the content of an element such as `w:tcPr`, with its child
/// `name` replaced by `new`, added in the place `order` gives it, or taken
/// away.
pub(crate) fn set(properties: &str, order: &[&str], name: &str, new: Option<&str>) -> String {
    let all = elements(properties);
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
    let place = match all.iter().find(|e| e.name == name) {
        Some(e) => e.whole.clone(),
        None => {
            let at = all
                .iter()
                .find(|e| rank(e.name) > rank(name))
                .map_or(properties.len(), |e| e.whole.start);
            at..at
        }
    };
    let mut out = properties[..place.start].to_string();
    out.push_str(new.unwrap_or_default());
    out.push_str(&properties[place.end..]);
    out
}

/// The markup of a row, a cell or a table with one of its properties
/// changed: `name` in the element `of.1` (such as `tcPr`) that is the first
/// thing in `of.0` (such as `tc`). `prefix` is used where there is no markup
/// yet.
pub(crate) fn with_property(
    origin: Option<&str>,
    prefix: &str,
    of: (&str, &str),
    order: &[&str],
    name: &str,
    new: Option<&str>,
) -> String {
    let blank = format!("<{prefix}{0}></{prefix}{0}>", of.0);
    let text = origin.unwrap_or(&blank);
    let (text, el) = match root(text) {
        Some(el) => (text, el),
        None => (blank.as_str(), root(&blank).expect("made above")),
    };
    let p = self::prefix(text);
    let open = if el.empty {
        format!("{}>", text[..el.whole.end].trim_end_matches(['/', '>']))
    } else {
        let end = tag_end(text, el.whole.start).unwrap_or(el.whole.end);
        text[..end].to_string()
    };
    let (before, now, after) = match el.child(of.1) {
        Some(c) => (
            &el.inner[..c.whole.start],
            c.inner,
            &el.inner[c.whole.end..],
        ),
        None => ("", "", el.inner),
    };
    let now = set(now, order, name, new);
    format!(
        "{open}{before}<{p}{1}>{now}</{p}{1}>{after}</{p}{0}>",
        of.0, of.1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: &str = "<w:tc><w:tcPr><w:tcW w:w=\"10\"/><w:shd w:val='clear' w:fill=\"FF0000\"/>\
        <w:tcBorders><w:top w:val=\"nil\"/></w:tcBorders></w:tcPr></w:tc>";

    #[test]
    fn finds_elements_and_attributes() {
        let pr = root(CELL).unwrap().child("tcPr").unwrap();
        assert_eq!(pr.child("shd").unwrap().attr("fill"), Some("FF0000"));
        assert_eq!(pr.child("shd").unwrap().attr("val"), Some("clear"));
        assert_eq!(pr.child("shd").unwrap().attr("color"), None);
        assert_eq!(pr.child("tcW").unwrap().number("w"), Some(10.0));
        let top = pr.child("tcBorders").unwrap().child("top").unwrap();
        assert_eq!(top.attr("val"), Some("nil"));
        assert!(pr.child("top").is_none());
        assert_eq!(prefix(CELL), "w:");
        assert_eq!(prefix("<tc a='x:y'/>"), "");
        assert_eq!(root("<a t='1>2'><!-- <b> --><b/></a>").unwrap().name, "a");
    }

    #[test]
    fn sets_a_property_in_its_place() {
        let order = ["tcW", "vMerge", "shd", "vAlign"];
        let p = "<w:tcW w:w=\"1\"/><w:vAlign w:val=\"top\"/>";
        let with = set(p, &order, "shd", Some("<w:shd/>"));
        assert_eq!(with, "<w:tcW w:w=\"1\"/><w:shd/><w:vAlign w:val=\"top\"/>");
        assert_eq!(set(&with, &order, "shd", None), p);
        assert_eq!(set("", &order, "shd", Some("<w:shd/>")), "<w:shd/>");
        assert_eq!(set("", &order, "shd", None), "");
    }

    #[test]
    fn changes_the_property_of_a_cell() {
        let set = |o: Option<&str>, new| {
            with_property(o, "w:", ("tc", "tcPr"), &["tcW", "shd"], "shd", new)
        };
        assert_eq!(
            set(None, Some("<w:shd/>")),
            "<w:tc><w:tcPr><w:shd/></w:tcPr></w:tc>"
        );
        assert_eq!(
            set(Some("<x:tc a=\"1\"/>"), Some("<x:shd/>")),
            "<x:tc a=\"1\"><x:tcPr><x:shd/></x:tcPr></x:tc>"
        );
        let old = "<w:tc><w:tcPr><w:tcW w:w=\"5\"/><w:shd/></w:tcPr></w:tc>";
        assert_eq!(
            set(Some(old), None),
            "<w:tc><w:tcPr><w:tcW w:w=\"5\"/></w:tcPr></w:tc>"
        );
    }

    proptest::proptest! {
        #[test]
        fn never_panics(s in "[<>/a:=\"' !\\[\\]?é-]{0,60}") {
            for e in elements(&s) {
                e.attr("a");
                e.child("a");
            }
            prefix(&s);
            set(&s, &["a"], "a", Some("x"));
            with_property(Some(&s), "", ("a", "a"), &["a"], "a", Some("x"));
        }
    }
}
