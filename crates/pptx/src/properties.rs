//! What a file says about itself (`docProps/core.xml`), and whether it is a
//! presentation or a template.

use ed_opc::{Relationship, resolve_target};

use crate::{Error, PptxFile, xml};

const REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const TYPE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"></cp:coreProperties>"#;
const DC: &str = "http://purl.org/dc/elements/1.1/";
const CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const MAIN: &str = "application/vnd.openxmlformats-officedocument.presentationml.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Properties {
    pub title: String,
    /// PowerPoint shows it as "Comments".
    pub description: String,
    /// "Tags", parted by semicolons.
    pub keywords: String,
    pub category: String,
    pub language: String,
}

impl Properties {
    fn parts(&mut self) -> [(&'static str, &'static str, &mut String); 5] {
        [
            ("title", DC, &mut self.title),
            ("description", DC, &mut self.description),
            ("keywords", CP, &mut self.keywords),
            ("category", CP, &mut self.category),
            ("language", DC, &mut self.language),
        ]
    }
}

impl PptxFile {
    fn core_part(&self) -> Option<String> {
        let rels = self.package.relationships(None).ok()?;
        let core = rels.iter().find(|r| !r.external && r.rel_type == REL)?;
        resolve_target(None, &core.target).ok()
    }

    /// What it says; nothing if that cannot be read.
    pub fn properties(&self) -> Properties {
        let mut out = Properties::default();
        let Some(part) = self.core_part() else {
            return out;
        };
        let text = self.package.part(&part);
        let Some(text) = text.and_then(|b| xml::utf8(b, &part).ok()) else {
            return out;
        };
        let nodes = xml::root(text, &part).and_then(|r| xml::children(text, &r, &part));
        for n in nodes.unwrap_or_default() {
            for (name, _, to) in out.parts() {
                if n.local == name {
                    *to = xml::text_in(text, n.inner(), &part).unwrap_or_default();
                }
            }
        }
        out
    }

    /// Everything else the file says about itself stays.
    pub fn set_properties(&mut self, to: &Properties) -> Result<(), Error> {
        let part = match self.core_part() {
            Some(part) => part,
            None => {
                self.package.add_relationship(
                    None,
                    Relationship {
                        id: self.package.unused_relationship_id(None)?,
                        rel_type: REL.to_owned(),
                        target: "docProps/core.xml".to_owned(),
                        external: false,
                    },
                )?;
                "/docProps/core.xml".to_owned()
            }
        };
        let old = self.package.part(&part);
        let old = old.and_then(|b| xml::utf8(b, &part).ok());
        let mut text = old
            .filter(|t| xml::root(t, &part).is_ok())
            .unwrap_or(EMPTY)
            .to_owned();
        let root = xml::root(&text, &part)?;
        if root.tag(&text).ends_with("/>") {
            let tag = xml::open_tag(root.tag(&text));
            let close = format!("{tag}</{}>", xml::tag_name(&tag));
            text = xml::splice(&text, vec![(root.range(), close)]);
        }
        let root = xml::root(&text, &part)?;
        let mut to = to.clone();
        let mut edits = Vec::new();
        let mut new = String::new();
        let old = xml::children(&text, &root, &part)?;
        for (name, space, value) in to.parts() {
            let there = old.iter().filter(|n| n.local == name);
            edits.extend(there.map(|n| (n.range(), String::new())));
            if !value.is_empty() {
                let value = xml::escape_text(value);
                new += &format!(r#"<x:{name} xmlns:x="{space}">{value}</x:{name}>"#);
            }
        }
        edits.push((root.inner_end..root.inner_end, new));
        let text = xml::splice(&text, edits);
        self.package.set_part(&part, TYPE, text.into_bytes())?;
        Ok(())
    }

    /// Whether it was opened from a template, or is to be saved as one.
    pub fn is_template(&self) -> bool {
        let kind = self.package.content_type(&self.main_part);
        kind.is_some_and(|t| t.contains("template"))
    }

    /// Makes it a template (.potx) or a presentation (.pptx). Programs that
    /// came with it are left out, for neither may have them.
    pub fn set_template(&mut self, template: bool) -> Result<(), Error> {
        let kind = if template { "template" } else { "presentation" };
        let kind = format!("{MAIN}{kind}.main+xml");
        let main = self.main_part.clone();
        if self.package.content_type(&main) == Some(kind.as_str()) {
            return Ok(());
        }
        for r in self.package.relationships(Some(&main))? {
            if r.rel_type.ends_with("/vbaProject") {
                if let Ok(part) = resolve_target(Some(&main), &r.target) {
                    self.package
                        .remove_part(&ed_opc::rels_part_name(Some(&part)));
                    self.package.remove_part(&part);
                }
                self.package.remove_relationship(Some(&main), &r.id)?;
            }
        }
        let bytes = self.package.part(&main).unwrap_or_default().to_vec();
        self.package.set_part(&main, &kind, bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{blank, open};

    #[test]
    fn what_others_wrote_stays() {
        let bytes = include_bytes!("../tests/data/powerpoint.pptx");
        let (pres, mut file) = open(bytes).unwrap();
        let part = file.core_part().unwrap();
        let before = String::from_utf8(file.package.part(&part).unwrap().to_vec()).unwrap();
        assert!(before.contains("<dcterms:created"));
        let new = Properties {
            title: "A < B & C".into(),
            keywords: "one; two".into(),
            language: "ne".into(),
            ..Properties::default()
        };
        file.set_properties(&new).unwrap();
        let (_, back) = open(&file.save(&pres).unwrap()).unwrap();
        assert_eq!(back.properties(), new);
        let after = String::from_utf8(back.package.part(&part).unwrap().to_vec()).unwrap();
        assert!(after.contains("<dcterms:created"));
        assert_eq!(after.matches("title").count(), 2);
    }

    #[test]
    fn a_template_and_back() {
        let (pres, mut file) = blank().unwrap();
        assert!(!file.is_template());
        file.set_template(true).unwrap();
        let bytes = file.save(&pres).unwrap();
        let (pres, mut back) = open(&bytes).unwrap();
        assert!(back.is_template());
        back.set_template(false).unwrap();
        let (_, back) = open(&back.save(&pres).unwrap()).unwrap();
        assert!(!back.is_template());
    }

    #[test]
    fn programs_do_not_come_along() {
        let (pres, mut file) = blank().unwrap();
        let main = file.main_part.clone();
        let macros = "application/vnd.ms-powerpoint.template.macroEnabled.main+xml";
        let text = file.package.part(&main).unwrap().to_vec();
        file.package.set_part(&main, macros, text).unwrap();
        let vba = "application/vnd.ms-office.vbaProject";
        file.package
            .set_part("/ppt/vbaProject.bin", vba, *b"x")
            .unwrap();
        let id = file.package.unused_relationship_id(Some(&main)).unwrap();
        let link = Relationship {
            id,
            rel_type: "http://schemas.microsoft.com/office/2006/relationships/vbaProject".into(),
            target: "vbaProject.bin".into(),
            external: false,
        };
        file.package.add_relationship(Some(&main), link).unwrap();
        let (pres, mut file) = open(&file.save(&pres).unwrap()).unwrap();
        assert!(file.is_template());
        file.set_template(false).unwrap();
        let (_, back) = open(&file.save(&pres).unwrap()).unwrap();
        assert!(back.package.part("/ppt/vbaProject.bin").is_none());
        let left = back.package.relationships(Some(&main)).unwrap();
        assert!(left.iter().all(|r| !r.rel_type.ends_with("/vbaProject")));
    }
}
