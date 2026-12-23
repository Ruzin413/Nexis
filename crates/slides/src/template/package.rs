//! Puts parts together to a file.

use std::collections::BTreeMap;

use ed_opc::{Error, Package, rels_part_name};

use super::draw::escape;

const RELS: &str = "application/vnd.openxmlformats-package.relationships+xml";

#[derive(Default)]
pub(super) struct Parts {
    parts: Vec<(String, String, Vec<u8>)>,
    links: BTreeMap<Option<String>, String>,
}

impl Parts {
    pub fn part(&mut self, name: &str, kind: &str, data: impl Into<Vec<u8>>) {
        self.parts.push((name.into(), kind.into(), data.into()));
    }

    /// A relationship of the part `from`, or of the file.
    pub fn link(&mut self, from: Option<&str>, id: &str, kind: &str, to: &str) {
        let all = self.links.entry(from.map(str::to_owned)).or_default();
        *all += &format!(
            r#"<Relationship Id="{id}" Type="{kind}" Target="{}"/>"#,
            escape(to)
        );
    }

    pub fn save(self) -> Result<Vec<u8>, Error> {
        let mut out = Package::new();
        for (from, all) in self.links {
            let text = format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{all}</Relationships>"#
            );
            out.set_part(&rels_part_name(from.as_deref()), RELS, text)?;
        }
        for (name, kind, data) in self.parts {
            out.set_part(&name, &kind, data)?;
        }
        out.save()
    }
}
