//! Relationship files: `_rels/.rels` for the package itself, and
//! `<dir>/_rels/<file>.rels` for a part.
//!
//! A source with no relationship file simply has no relationships.

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::{Error, xml};

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// The content type that every relationship part has.
pub(crate) const CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// One link from a source to a target part, or to something outside the
/// package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relationship {
    /// Unique within the source, such as `rId1`.
    pub id: String,
    /// The relationship type URI, such as
    /// `http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument`.
    pub rel_type: String,
    /// As written in the file: relative to the source part, or absolute when
    /// this part is the package itself.
    pub target: String,
    /// True for `TargetMode="External"`: the target is a URL, not a part.
    pub external: bool,
}

/// The name of the relationship part for a source, with the leading `/`.
/// `None` is the package itself.
pub fn rels_part_name(source: Option<&str>) -> String {
    let Some(source) = source else {
        return "/_rels/.rels".to_string();
    };
    let source = source.trim_start_matches('/');
    match source.rsplit_once('/') {
        Some((directory, file)) => format!("/{directory}/_rels/{file}.rels"),
        None => format!("/_rels/{source}.rels"),
    }
}

/// Resolves a relationship target against its source, giving an absolute part
/// name such as `/word/media/image1.png`.
///
/// `source` is `None` for the package itself. `..` may not climb above the
/// root, and `%XX` escapes are decoded so the result can be looked up with
/// [`Package::part`](crate::Package::part).
pub fn resolve_target(source: Option<&str>, target: &str) -> Result<String, Error> {
    if target.is_empty() {
        return Err(Error::BadTarget(target.to_string()));
    }
    let mut segments: Vec<String> = Vec::new();
    let escapes_root = || Error::TargetEscapesRoot {
        from: source.unwrap_or("/").to_string(),
        target: target.to_string(),
    };

    if !target.starts_with('/')
        && let Some(source) = source
    {
        let source = source.trim_start_matches('/');
        let directory = source.rsplit_once('/').map_or("", |(d, _)| d);
        for segment in directory.split('/').filter(|s| !s.is_empty()) {
            segments.push(segment.to_string());
        }
    }

    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(escapes_root());
                }
            }
            other => segments.push(percent_decode(other)?),
        }
    }
    Ok(format!("/{}", segments.join("/")))
}

#[derive(Clone, Debug)]
struct Entry {
    relationship: Relationship,
    /// The raw `TargetMode` value, kept so that a mode we did not expect is
    /// written back as it was.
    target_mode: Option<String>,
    /// Attributes we do not model, kept verbatim.
    extra: Vec<(String, String)>,
}

/// A parsed relationship part.
#[derive(Clone, Debug, Default)]
pub(crate) struct RelsFile {
    entries: Vec<Entry>,
}

impl RelsFile {
    pub(crate) fn parse(bytes: &[u8], part_name: &str) -> Result<Self, Error> {
        let mut file = Self::default();
        let mut reader = Reader::from_str(xml::text(bytes)?);
        reader.config_mut().trim_text(true);

        loop {
            let event = reader
                .read_event()
                .map_err(|e| bad(part_name, e.to_string()))?;
            match event {
                Event::Eof => break,
                Event::Start(element) | Event::Empty(element)
                    if xml::is(&element, "Relationship") =>
                {
                    file.entries.push(entry(&element, part_name)?);
                }
                _ => {}
            }
        }
        Ok(file)
    }

    pub(crate) fn relationships(&self) -> Vec<Relationship> {
        self.entries
            .iter()
            .map(|e| e.relationship.clone())
            .collect()
    }

    pub(crate) fn push(&mut self, relationship: Relationship) -> Result<(), Error> {
        if self
            .entries
            .iter()
            .any(|e| e.relationship.id == relationship.id)
        {
            return Err(Error::DuplicateRelationshipId(relationship.id));
        }
        self.entries.push(Entry {
            target_mode: relationship.external.then(|| "External".to_string()),
            relationship,
            extra: Vec::new(),
        });
        Ok(())
    }

    /// Returns whether a relationship was removed.
    pub(crate) fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.relationship.id != id);
        self.entries.len() != before
    }

    pub(crate) fn to_xml(&self) -> String {
        let mut out =
            String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n");
        out.push_str(&format!("<Relationships xmlns=\"{NAMESPACE}\">"));
        for entry in &self.entries {
            let relationship = &entry.relationship;
            out.push_str(&format!(
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"",
                xml::escape(&relationship.id),
                xml::escape(&relationship.rel_type),
                xml::escape(&relationship.target)
            ));
            if let Some(mode) = &entry.target_mode {
                out.push_str(&format!(" TargetMode=\"{}\"", xml::escape(mode)));
            }
            for (name, value) in &entry.extra {
                out.push_str(&format!(
                    " {}=\"{}\"",
                    xml::escape(name),
                    xml::escape(value)
                ));
            }
            out.push_str("/>");
        }
        out.push_str("</Relationships>");
        out
    }
}

fn entry(element: &BytesStart<'_>, part_name: &str) -> Result<Entry, Error> {
    let what = |field: &str| bad(part_name, format!("<Relationship> without {field}"));

    let mut id = None;
    let mut rel_type = None;
    let mut target = None;
    let mut target_mode = None;
    let mut extra = Vec::new();

    for attribute in element.attributes() {
        let attribute = attribute.map_err(|e| bad(part_name, e.to_string()))?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| bad(part_name, e.to_string()))?
            .into_owned();
        match attribute.key.local_name().as_ref() {
            "Id" => id = Some(value),
            "Type" => rel_type = Some(value),
            "Target" => target = Some(value),
            "TargetMode" => target_mode = Some(value),
            other => extra.push((other.to_string(), value)),
        }
    }

    let external = target_mode
        .as_deref()
        .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
    Ok(Entry {
        relationship: Relationship {
            id: id.ok_or_else(|| what("Id"))?,
            rel_type: rel_type.ok_or_else(|| what("Type"))?,
            target: target.ok_or_else(|| what("Target"))?,
            external,
        },
        target_mode,
        extra,
    })
}

fn bad(part_name: &str, message: String) -> Error {
    Error::BadRelationships(part_name.to_string(), message)
}

fn percent_decode(segment: &str) -> Result<String, Error> {
    if !segment.contains('%') {
        return Ok(segment.to_string());
    }
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes.get(index + 1).and_then(|b| hex(*b));
            let low = bytes.get(index + 2).and_then(|b| hex(*b));
            match (high, low) {
                (Some(high), Some(low)) => {
                    out.push(high << 4 | low);
                    index += 3;
                }
                _ => return Err(Error::BadTarget(segment.to_string())),
            }
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| Error::BadTarget(segment.to_string()))
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
