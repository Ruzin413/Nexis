//! A text of our own kept in a file: a custom XML part, which Word, Excel
//! and PowerPoint leave alone and write back.

use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;

use crate::{Error, Package, Relationship, rels_part_name, resolve_target};

const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const PROPS_TYPE: &str = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";

/// Which text: the namespace of its root and the id Office lists it under,
/// a GUID in braces.
#[derive(Clone, Copy, Debug)]
pub struct CustomText {
    pub namespace: &'static str,
    pub id: &'static str,
}

fn is(r: &Relationship, kind: &str) -> bool {
    !r.external && r.rel_type.ends_with(kind)
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // As it is, a reader would make it a line feed.
            '\r' => out.push_str("&#13;"),
            '\n' | '\t' => out.push(c),
            // XML cannot hold the others.
            c if c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

impl CustomText {
    fn root(&self) -> String {
        format!("xmlns=\"{}\"", self.namespace)
    }

    /// The part of the document itself, such as `/word/document.xml`.
    fn main(package: &Package) -> Result<Option<String>, Error> {
        let rels = package.relationships(None)?;
        let main = rels.iter().find(|r| is(r, "/officeDocument"));
        Ok(main.and_then(|r| resolve_target(None, &r.target).ok()))
    }

    /// The relationship and the part that hold it.
    fn find(&self, package: &Package, main: &str) -> Result<Option<(String, String)>, Error> {
        for r in package.relationships(Some(main))? {
            if !is(&r, "/customXml") {
                continue;
            }
            let Ok(name) = resolve_target(Some(main), &r.target) else {
                continue;
            };
            // Its name stands near the start; other parts may be long.
            let start = package.part(&name).map(|b| &b[..b.len().min(600)]);
            let start = start.map(String::from_utf8_lossy).unwrap_or_default();
            if start.contains(&self.root()) {
                return Ok(Some((r.id, name)));
            }
        }
        Ok(None)
    }

    /// The text, if the file has it and it can be read.
    pub fn read(&self, package: &Package) -> Option<String> {
        let main = Self::main(package).ok()??;
        let (_, name) = self.find(package, &main).ok()??;
        let xml = std::str::from_utf8(package.part(&name)?).ok()?;
        let mut reader = Reader::from_str(xml);
        let mut out = String::new();
        loop {
            match reader.read_event().ok()? {
                Event::Text(t) => out.push_str(&t.xml10_content()),
                Event::CData(t) => out.push_str(&t.xml10_content()),
                Event::GeneralRef(r) => {
                    if let Some(c) = r.resolve_char_ref().ok()? {
                        out.push(c);
                    } else {
                        out.push_str(resolve_predefined_entity(&r.xml10_content())?);
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Some(out)
    }

    /// Puts the text in the file, or takes it out.
    pub fn write(&self, package: &mut Package, text: Option<&str>) -> Result<(), Error> {
        let missing = || Error::Xml("the package has no main part".into());
        let main = Self::main(package)?.ok_or_else(missing)?;
        let there = self.find(package, &main)?;
        let xml = text.map(|t| {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><text {} xml:space=\"preserve\">{}</text>",
                self.root(),
                escaped(t)
            )
        });
        match (there, xml) {
            (Some((_, name)), Some(xml)) => {
                package.set_part(&name, "application/xml", xml)?;
            }
            (Some((id, name)), None) => {
                for r in package.relationships(Some(&name))? {
                    if let Ok(props) = resolve_target(Some(&name), &r.target)
                        && is(&r, "/customXmlProps")
                    {
                        package.remove_part(&props);
                    }
                }
                package.remove_part(&rels_part_name(Some(&name)));
                package.remove_relationship(Some(&main), &id)?;
                package.remove_part(&name);
            }
            (None, None) => {}
            (None, Some(xml)) => {
                let taken = |n: &usize| package.part(&format!("/customXml/item{n}.xml")).is_some();
                let n = (1..).find(|n| !taken(n)).unwrap_or(1);
                let name = format!("/customXml/item{n}.xml");
                let props = format!("/customXml/itemProps{n}.xml");
                package.set_part(&name, "application/xml", xml)?;
                let about = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?><ds:datastoreItem ds:itemID=\"{}\" xmlns:ds=\"http://schemas.openxmlformats.org/officeDocument/2006/customXml\"><ds:schemaRefs><ds:schemaRef ds:uri=\"{}\"/></ds:schemaRefs></ds:datastoreItem>",
                    self.id, self.namespace
                );
                package.set_part(&props, PROPS_TYPE, about)?;
                package.add_relationship(
                    Some(&name),
                    Relationship {
                        id: "rId1".into(),
                        rel_type: format!("{RELS}customXmlProps"),
                        target: format!("itemProps{n}.xml"),
                        external: false,
                    },
                )?;
                let id = package.unused_relationship_id(Some(&main))?;
                package.add_relationship(
                    Some(&main),
                    Relationship {
                        id,
                        rel_type: format!("{RELS}customXml"),
                        target: format!("../customXml/item{n}.xml"),
                        external: false,
                    },
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: CustomText = CustomText {
        namespace: "urn:test:one",
        id: "{5B1C3C1E-0000-4000-8000-000000000001}",
    };

    fn package() -> Package {
        let mut p = Package::new();
        let main = "/word/document.xml";
        p.set_part(main, "application/xml", "<document/>").unwrap();
        let to_main = Relationship {
            id: "rId1".into(),
            rel_type: format!("{RELS}officeDocument"),
            target: "word/document.xml".into(),
            external: false,
        };
        p.add_relationship(None, to_main).unwrap();
        p
    }

    #[test]
    fn a_text_is_kept_changed_and_taken_out() {
        let mut p = package();
        assert_eq!(OURS.read(&p), None);
        let text = "Write <simply> & \"well\".\r\n\tमूल्य नबदल्नुहोस्।\u{1}";
        OURS.write(&mut p, Some(text)).unwrap();
        let back = Package::open(&p.save().unwrap()).unwrap();
        let kept = "Write <simply> & \"well\".\r\n\tमूल्य नबदल्नुहोस्।";
        assert_eq!(OURS.read(&back).as_deref(), Some(kept));
        // Another text of the same file stays beside it.
        let other = CustomText {
            namespace: "urn:test:two",
            ..OURS
        };
        other.write(&mut p, Some("Other")).unwrap();
        OURS.write(&mut p, Some("New")).unwrap();
        assert_eq!(OURS.read(&p).as_deref(), Some("New"));
        assert_eq!(other.read(&p).as_deref(), Some("Other"));
        OURS.write(&mut p, None).unwrap();
        other.write(&mut p, None).unwrap();
        assert_eq!(OURS.read(&p), None);
        assert!(p.part_names().iter().all(|n| !n.contains("customXml")));
        let rels = p.relationships(Some("/word/document.xml")).unwrap();
        assert!(rels.is_empty());
    }
}
