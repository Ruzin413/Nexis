//! `[Content_Types].xml`, the map from a part to its MIME type.
//!
//! A type comes from an `Override` for the exact part name, or failing that
//! from a `Default` for the part's extension. Both compare ignoring case, as
//! OPC requires.

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::package::key;
use crate::{Error, xml};

pub(crate) const PART_NAME: &str = "/[Content_Types].xml";

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

#[derive(Clone, Debug)]
struct Override {
    /// [`key`] of the part name.
    key: String,
    /// As written.
    name: String,
    content_type: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ContentTypes {
    /// Extension without the dot, as written, with its type.
    defaults: Vec<(String, String)>,
    overrides: Vec<Override>,
}

impl ContentTypes {
    /// The two defaults every package needs.
    pub(crate) fn new() -> Self {
        Self {
            defaults: vec![
                ("rels".to_string(), crate::rels::CONTENT_TYPE.to_string()),
                ("xml".to_string(), "application/xml".to_string()),
            ],
            overrides: Vec::new(),
        }
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mut parsed = Self {
            defaults: Vec::new(),
            overrides: Vec::new(),
        };
        let mut reader = Reader::from_str(xml::text(bytes)?);
        reader.config_mut().trim_text(true);

        loop {
            let event = reader.read_event().map_err(|e| Error::Xml(e.to_string()))?;
            match event {
                Event::Eof => break,
                Event::Start(element) | Event::Empty(element) => {
                    if xml::is(&element, "Default") {
                        let extension = xml::required(&element, "Extension", "Default")
                            .map_err(|e| bad(e.to_string()))?;
                        let content_type = xml::required(&element, "ContentType", "Default")
                            .map_err(|e| bad(e.to_string()))?;
                        parsed.defaults.push((extension, content_type));
                    } else if xml::is(&element, "Override") {
                        let name = xml::required(&element, "PartName", "Override")
                            .map_err(|e| bad(e.to_string()))?;
                        let content_type = xml::required(&element, "ContentType", "Override")
                            .map_err(|e| bad(e.to_string()))?;
                        parsed.overrides.push(Override {
                            key: key(&name),
                            name,
                            content_type,
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(parsed)
    }

    /// The type for a part, by its [`key`].
    pub(crate) fn get(&self, part_key: &str) -> Option<&str> {
        if let Some(o) = self.overrides.iter().find(|o| o.key == part_key) {
            return Some(&o.content_type);
        }
        let extension = extension(part_key)?;
        self.defaults
            .iter()
            .find(|(ext, _)| ext.to_lowercase() == extension)
            .map(|(_, content_type)| content_type.as_str())
    }

    /// Points a part at a type, adding an `Override` only when no `Default`
    /// already says the same thing. Returns whether anything changed, so an
    /// untouched package keeps its original bytes.
    pub(crate) fn set(&mut self, part_key: &str, name: &str, content_type: &str) -> bool {
        if self
            .get(part_key)
            .is_some_and(|current| current.eq_ignore_ascii_case(content_type))
        {
            return false;
        }
        self.overrides.retain(|o| o.key != part_key);
        let covered_by_default = extension(part_key).is_some_and(|extension| {
            self.defaults.iter().any(|(ext, ct)| {
                ext.to_lowercase() == extension && ct.eq_ignore_ascii_case(content_type)
            })
        });
        if !covered_by_default {
            self.overrides.push(Override {
                key: part_key.to_string(),
                name: name.to_string(),
                content_type: content_type.to_string(),
            });
        }
        true
    }

    /// Drops an `Override`, if there is one, when its part goes away.
    /// Returns whether one was there.
    pub(crate) fn remove(&mut self, part_key: &str) -> bool {
        let before = self.overrides.len();
        self.overrides.retain(|o| o.key != part_key);
        self.overrides.len() != before
    }

    pub(crate) fn to_xml(&self) -> String {
        let mut out =
            String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n");
        out.push_str(&format!("<Types xmlns=\"{NAMESPACE}\">"));
        for (extension, content_type) in &self.defaults {
            out.push_str(&format!(
                "<Default Extension=\"{}\" ContentType=\"{}\"/>",
                xml::escape(extension),
                xml::escape(content_type)
            ));
        }
        for o in &self.overrides {
            out.push_str(&format!(
                "<Override PartName=\"{}\" ContentType=\"{}\"/>",
                xml::escape(&o.name),
                xml::escape(&o.content_type)
            ));
        }
        out.push_str("</Types>");
        out
    }
}

fn bad(message: String) -> Error {
    Error::BadContentTypes(message)
}

/// The extension OPC maps by: the text after the last dot of the last path
/// segment. A part name with no dot has none.
fn extension(name: &str) -> Option<&str> {
    let file = name.rsplit('/').next().unwrap_or(name);
    let (stem, extension) = file.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then_some(extension)
}
