//! The shared string table, `sharedStrings.xml`.

use std::collections::HashMap;

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::Error;
use crate::xml::{self, xml_error};

const PART: &str = "sharedStrings.xml";

#[derive(Clone, Debug, Default)]
pub(crate) struct SharedStrings {
    /// Display text: rich runs joined, phonetic runs left out.
    pub text: Vec<String>,
    /// Whether the entry has formatted runs.
    pub rich: Vec<bool>,
}

impl SharedStrings {
    pub fn parse(text: &str) -> Result<SharedStrings, Error> {
        let mut out = SharedStrings::default();
        let mut reader = Reader::from_str(text);
        // Inside <si>, inside <rPh> (skipped), inside <t>.
        let mut in_si = false;
        let mut phonetic = 0usize;
        let mut in_t = false;
        let mut current = String::new();
        let mut rich = false;
        loop {
            let event = reader.read_event().map_err(|e| xml_error(PART, e))?;
            match &event {
                Event::Start(e) => match e.local_name().as_ref() {
                    "si" => {
                        in_si = true;
                        current.clear();
                        rich = false;
                    }
                    "rPh" => phonetic += 1,
                    "r" if in_si => rich = true,
                    "t" if in_si && phonetic == 0 => in_t = true,
                    _ => {}
                },
                Event::Empty(e) if e.local_name().as_ref() == "si" => {
                    out.text.push(String::new());
                    out.rich.push(false);
                }
                Event::End(e) => match e.local_name().as_ref() {
                    "si" if in_si => {
                        in_si = false;
                        out.text.push(xml::decode_xstring(&current));
                        out.rich.push(rich);
                    }
                    "rPh" => phonetic = phonetic.saturating_sub(1),
                    "t" => in_t = false,
                    _ => {}
                },
                Event::Eof => break,
                _ if in_t => xml::push_text(&event, &mut current, PART)?,
                _ => {}
            }
        }
        Ok(out)
    }
}

/// Adds strings to the table as cells need them.
pub(crate) struct StringWriter<'a> {
    table: &'a SharedStrings,
    lookup: Option<HashMap<&'a str, u32>>,
    added: Vec<String>,
    added_lookup: HashMap<String, u32>,
    pub references: usize,
}

impl<'a> StringWriter<'a> {
    pub fn new(table: &'a SharedStrings) -> Self {
        StringWriter {
            table,
            lookup: None,
            added: Vec::new(),
            added_lookup: HashMap::new(),
            references: 0,
        }
    }

    /// The index of a plain entry with this text, added if there is none.
    pub fn index(&mut self, text: &str) -> u32 {
        self.references += 1;
        let table = self.table;
        let lookup = self.lookup.get_or_insert_with(|| {
            let mut map = HashMap::with_capacity(table.text.len());
            for (i, (t, rich)) in table.text.iter().zip(&table.rich).enumerate() {
                if !rich {
                    map.entry(t.as_str()).or_insert(i as u32);
                }
            }
            map
        });
        if let Some(i) = lookup.get(text) {
            return *i;
        }
        if let Some(i) = self.added_lookup.get(text) {
            return *i;
        }
        let i = (self.table.text.len() + self.added.len()) as u32;
        self.added.push(text.to_string());
        self.added_lookup.insert(text.to_string(), i);
        i
    }

    pub fn has_additions(&self) -> bool {
        !self.added.is_empty()
    }

    /// The part with the new entries appended. `original` is the part's
    /// text, or `None` to make a new part.
    pub fn finish(&self, original: Option<&str>) -> Result<String, Error> {
        let total = self.table.text.len() + self.added.len();
        let Some(text) = original else {
            let mut out = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"",
            );
            out.push_str(&format!(
                " count=\"{}\" uniqueCount=\"{total}\">",
                self.references
            ));
            for s in &self.added {
                out.push_str(&format!("<si>{}</si>", xml::t_element("", s)));
            }
            out.push_str("</sst>");
            return Ok(out);
        };
        let root = xml::root(text, PART)?;
        let p = root.prefix.clone();
        let tag = root.tag(text);
        let attrs = xml::tag_attrs(tag, PART)?;
        let count = xml::get(&attrs, "count")
            .and_then(|c| c.trim().parse::<usize>().ok())
            .map(|c| (c + self.references).to_string());
        let unique = total.to_string();
        let mut changes = vec![("uniqueCount", Some(unique.as_str()))];
        if let Some(c) = &count {
            changes.push(("count", Some(c.as_str())));
        }
        let new_tag = xml::set_attrs(tag, &changes, PART)?;
        let added: String = self
            .added
            .iter()
            .map(|s| format!("<{p}si>{}</{p}si>", xml::t_element(&p, s)))
            .collect();
        if root.empty {
            let open = new_tag.trim_end_matches("/>");
            let element = format!("{open}>{added}</{p}sst>");
            return Ok(xml::splice(text, vec![(root.range(), element)]));
        }
        Ok(xml::splice(
            text,
            vec![
                (root.start..root.tag_end, new_tag),
                (root.inner_end..root.inner_end, added),
            ],
        ))
    }
}
