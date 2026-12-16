//! `[Content_Types].xml`, the map from a part to its MIME type.
//!
//! A type comes from an `Override` for the exact part name, or failing that
//! from a `Default` for the part's extension. Both compare ignoring ASCII
//! case, as OPC requires.

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::{Error, xml};

pub(crate) const PART_NAME: &str = "/[Content_Types].xml";

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

#[derive(Clone, Debug)]
pub(crate) struct ContentTypes {
    /// Extension without the dot, as written, with its type.
    defaults: Vec<(String, String)>,
    /// Part name with the leading `/`, as written, with its type.
    overrides: Vec<(String, String)>,
    /// Set once the parsed model no longer matches the bytes in the part.
    dirty: bool,
}

impl ContentTypes {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mut parsed = Self {
            defaults: Vec::new(),
            overrides: Vec::new(),
            dirty: false,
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
                        let mut name = xml::required(&element, "PartName", "Override")
                            .map_err(|e| bad(e.to_string()))?;
                        if !name.starts_with('/') {
                            name.insert(0, '/');
                        }
                        let content_type = xml::required(&element, "ContentType", "Override")
                            .map_err(|e| bad(e.to_string()))?;
                        parsed.overrides.push((name, content_type));
                    }
                }
                _ => {}
            }
        }
        Ok(parsed)
    }

    /// The type for a part name that starts with `/`.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        if let Some((_, content_type)) = self
            .overrides
            .iter()
            .find(|(part, _)| part.eq_ignore_ascii_case(name))
        {
            return Some(content_type);
        }
        let extension = extension(name)?;
        self.defaults
            .iter()
            .find(|(ext, _)| ext.eq_ignore_ascii_case(extension))
            .map(|(_, content_type)| content_type.as_str())
    }

    /// Points a part at a type, adding an `Override` only when no `Default`
    /// already says the same thing. Does nothing when the type is unchanged,
    /// so an untouched package keeps its original bytes.
    pub(crate) fn set(&mut self, name: &str, content_type: &str) {
        let mine = self
            .overrides
            .iter()
            .position(|(part, _)| part.eq_ignore_ascii_case(name));
        match mine {
            Some(index) if self.overrides[index].1 == content_type => return,
            None if self.get(name) == Some(content_type) => return,
            _ => {}
        }
        self.overrides
            .retain(|(part, _)| !part.eq_ignore_ascii_case(name));
        let covered_by_default = extension(name).is_some_and(|extension| {
            self.defaults
                .iter()
                .any(|(ext, ct)| ext.eq_ignore_ascii_case(extension) && ct == content_type)
        });
        if !covered_by_default {
            self.overrides
                .push((name.to_string(), content_type.to_string()));
        }
        self.dirty = true;
    }

    /// Drops an `Override`, if there is one, when its part goes away.
    pub(crate) fn remove(&mut self, name: &str) {
        let before = self.overrides.len();
        self.overrides
            .retain(|(part, _)| !part.eq_ignore_ascii_case(name));
        if self.overrides.len() != before {
            self.dirty = true;
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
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
        for (name, content_type) in &self.overrides {
            out.push_str(&format!(
                "<Override PartName=\"{}\" ContentType=\"{}\"/>",
                xml::escape(name),
                xml::escape(content_type)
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
