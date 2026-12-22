//! Word documents (.docx): read into [`Doc`], saved as a patch.
//!
//! [`open`] reads a file into the model and keeps the package it came from
//! in a [`DocxFile`]. [`DocxFile::save`] writes the model back:
//! - Every part the edit does not concern keeps its bytes; with no change
//!   at all, every part is byte-identical.
//! - In `word/document.xml`, an unchanged block is copied verbatim from the
//!   original, wherever it now stands. A changed paragraph keeps its start
//!   tag (`w:rsidR`, `w14:paraId`, ...), every paragraph and run property
//!   the model does not know (language, kerning, `w:rsid` on runs, unknown
//!   elements), its section break, and every object it holds, each written
//!   back from its original markup. Nothing it contains is dropped except
//!   `w:proofErr` and `w:lastRenderedPageBreak`, which Word rebuilds.
//! - Headers and footers are parts of their own, written the same way, and
//!   so is each comment and note inside its part.
//! - Styles and numbering are patched one definition at a time.
//!
//! See `read.rs` for what becomes an opaque object or block.

mod headers;
mod numbering;
mod props;
mod read;
mod stories;
mod styles;
mod template;
mod theme;
mod write;
mod xml;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{Container, Defaults, Doc, Numbering, PageSetup, Style};
use ed_opc::{Package, Relationship, resolve_target};
use thiserror::Error;

use crate::props::W;
use crate::read::Origins;

pub use template::blank;

pub(crate) const REL_BASE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
pub(crate) const REL_NS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const W_STRICT_NS: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
pub(crate) const MAIN_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
pub(crate) const STYLES_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
pub(crate) const NUMBERING_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Package(#[from] ed_opc::Error),
    #[error("malformed XML in {0}")]
    Xml(String),
    #[error("the file has no {0}")]
    Missing(&'static str),
}

/// A part whose blocks are in the model, as it was read.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub part: String,
    pub xml: String,
    pub w: W,
    /// The root's start tag.
    pub root: Range<usize>,
    /// When this is one element of a part, the start tag of the part's
    /// root; else empty.
    pub outer: String,
    /// Prefix bound to the relationships namespace on the root, if any.
    pub r: Option<String>,
    /// Where the blocks start and end (the final `w:sectPr` of a body and
    /// anything after it are not content).
    pub content: Range<usize>,
    /// Markup after the last block.
    pub trailing: Range<usize>,
    pub origins: Origins,
}

impl Source {
    pub fn root_tag(&self) -> &str {
        &self.xml[self.root.clone()]
    }
}

/// The file a document was read from, kept for saving.
#[derive(Clone, Debug)]
pub struct DocxFile {
    package: Package,
    main: Source,
    /// The body's final `w:sectPr` up to `</w:body>`.
    tail: Range<usize>,
    sect_pr: Option<Range<usize>>,
    headers: headers::Headers,
    /// Comments and notes.
    stories: stories::Stories,
    /// What markup that uses a relationship contains, such as ` r:`.
    link_marks: Vec<String>,
    /// The name of the settings part.
    settings: Option<String>,
    styles: Option<(String, Defaults, BTreeMap<String, Style>)>,
    numbering: Option<(String, Numbering)>,
    page: PageSetup,
}

/// Reads a document.
pub fn open(bytes: &[u8]) -> Result<(Doc, DocxFile), Error> {
    let package = Package::open(bytes)?;
    let main_part = package
        .relationships(None)?
        .into_iter()
        .find(|r| !r.external && r.rel_type.ends_with("/officeDocument"))
        .map(|r| resolve_target(None, &r.target))
        .transpose()?
        .ok_or(Error::Missing("main document"))?;
    read_package(package, main_part)
}

/// The prefix of the WordprocessingML namespace on a part's root.
fn w_prefix(text: &str, part: &str) -> Result<W, Error> {
    let root = xml::root(text, part)?;
    let tag = root.tag(text);
    let p = xml::prefix_for(tag, W_NS)
        .or_else(|| xml::prefix_for(tag, W_STRICT_NS))
        .unwrap_or_else(|| root.prefix.clone());
    Ok(W(p))
}

/// The prefix of the relationships namespace on a root's start tag.
pub(crate) fn r_prefix(tag: &str) -> Option<String> {
    xml::prefix_for(tag, REL_NS).filter(|p| !p.is_empty())
}

fn read_package(package: Package, main_part: String) -> Result<(Doc, DocxFile), Error> {
    let text = xml::utf8(
        package
            .part(&main_part)
            .ok_or(Error::Missing("main document part"))?,
        &main_part,
    )?
    .to_string();
    let rels = package.relationships(Some(&main_part))?;
    let target_of = |suffix: &str| -> Option<String> {
        rels.iter()
            .find(|r| !r.external && r.rel_type.ends_with(suffix))
            .and_then(|r| resolve_target(Some(&main_part), &r.target).ok())
            .filter(|p| package.part(p).is_some())
    };
    let part_text = |name: &str| -> Result<&str, Error> {
        xml::utf8(package.part(name).unwrap_or_default(), name)
    };

    let mut doc = Doc::default();
    if let Some(theme) = target_of("/theme") {
        doc.theme = theme::read(part_text(&theme)?, &theme)?;
    }
    let mut styles = None;
    if let Some(part) = target_of("/styles") {
        let t = part_text(&part)?;
        let (defaults, map) = styles::read(t, &w_prefix(t, &part)?, &part)?;
        doc.defaults = defaults.clone();
        doc.styles = map.clone();
        styles = Some((part, defaults, map));
    }
    let mut numbering = None;
    if let Some(part) = target_of("/numbering") {
        let t = part_text(&part)?;
        let n = numbering::read(t, &w_prefix(t, &part)?, &part)?;
        doc.numbering = n.clone();
        numbering = Some((part, n));
    }

    let w = w_prefix(&text, &main_part)?;
    let root = xml::root(&text, &main_part)?;
    let body = xml::children(&text, &root, &main_part)?
        .into_iter()
        .find(|n| n.is(w.p(), "body"))
        .ok_or(Error::Missing("document body"))?;
    let nodes = xml::children(&text, &body, &main_part)?;
    let sect = nodes.iter().rposition(|n| n.is(w.p(), "sectPr"));
    let content_end = sect.map_or(body.inner_end, |i| nodes[i].start);
    let sect_pr = sect.map(|i| nodes[i].range());
    let content: Vec<_> = match sect {
        Some(i) => nodes[..i].to_vec(),
        None => nodes,
    };
    let mut page = match &sect_pr {
        Some(r) => read::read_page(&text[r.clone()], &w, &main_part)?,
        None => PageSetup::a4(),
    };
    let settings = target_of("/settings");
    if let Some(part) = &settings
        && let Ok(t) = part_text(part)
        && let Ok(w) = w_prefix(t, part)
    {
        page.even_and_odd = headers::even_and_odd(t, &w, part).unwrap_or(false);
    }
    doc.page = page;
    doc.page_origin = sect_pr.clone().map(|r| Arc::from(&text[r]));
    let mut reader = read::Reader::new(&text, w.clone(), &main_part, &rels, &package, &mut doc);
    let trailing = reader.container(Container::Body, &content, body.tag_end, content_end)?;
    let origins = std::mem::take(&mut reader.origins);
    let main = Source {
        part: main_part,
        w,
        root: root.start..root.tag_end,
        r: r_prefix(root.tag(&text)),
        outer: String::new(),
        content: body.tag_end..content_end,
        trailing,
        origins,
        xml: text,
    };
    let sect = sect_pr.clone().map(|r| &main.xml[r]);
    let headers = headers::read(&package, &main, &rels, sect, &mut doc);
    let stories = stories::read(&package, &main.part, &rels, &mut doc);
    let mut file = DocxFile {
        tail: content_end..body.inner_end,
        sect_pr,
        main,
        headers,
        stories,
        link_marks: Vec::new(),
        settings,
        styles,
        numbering,
        page,
        package,
    };
    let mut marks: Vec<String> = file
        .sources()
        .filter_map(|s| s.r.as_ref().map(|r| format!(" {r}:")))
        .collect();
    marks.sort();
    marks.dedup();
    file.link_marks = marks;
    Ok((doc, file))
}

/// Writes a document made from nothing.
pub fn save_new(doc: &Doc) -> Result<Vec<u8>, Error> {
    DocxFile::new()?.save(doc)
}

impl DocxFile {
    /// A file with an empty body, for a document made from nothing.
    pub fn new() -> Result<DocxFile, Error> {
        let package = template::package()?;
        let main = "/word/document.xml".to_string();
        let (_, file) = read_package(package, main)?;
        Ok(file)
    }

    /// Writes `doc` back into the file it was read from.
    pub fn save(&self, doc: &Doc) -> Result<Vec<u8>, Error> {
        let mut package = self.package.clone();
        let shared = self.stories.shared(doc);
        let mut saved = self.save_headers(doc, &mut package, &shared)?;
        let notes = self.save_stories(doc, &mut package, &shared, &mut saved.next_drawing)?;
        let body = Container::Body;
        let mut writer = write::Writer::new(self, &self.main, body, doc, &mut package, &shared)?;
        writer.next_drawing = saved.next_drawing;
        writer.refs = saved.refs.clone();
        if !writer.unchanged_part() {
            let text = writer.text()?;
            replace(&mut package, &self.main.part, MAIN_CT, text)?;
        }
        self.drop_unused(&saved, &mut package)?;
        self.save_settings(doc, &mut package, &notes)?;
        self.save_styles(doc, &mut package)?;
        self.save_numbering(doc, &mut package)?;
        Ok(package.save()?)
    }

    fn save_styles(&self, doc: &Doc, package: &mut Package) -> Result<(), Error> {
        let empty = BTreeMap::new();
        let default_defaults = Defaults::default();
        let (part, defaults, map) = match &self.styles {
            Some((p, d, m)) => (Some(p.as_str()), d, m),
            None => (None, &default_defaults, &empty),
        };
        if doc.styles == *map && doc.defaults == *defaults {
            return Ok(());
        }
        match part {
            Some(part) => {
                let t = xml::utf8(package.part(part).unwrap_or_default(), part)?.to_string();
                let w = w_prefix(&t, part)?;
                let new = styles::patch(&t, &w, doc, defaults, map, part)?;
                replace(package, part, STYLES_CT, new)
            }
            None => {
                let t = styles::EMPTY;
                let new = styles::patch(t, &W("w".into()), doc, defaults, map, "styles")?;
                self.add_part(package, "styles.xml", STYLES_CT, "styles", new)
            }
        }
    }

    fn save_numbering(&self, doc: &Doc, package: &mut Package) -> Result<(), Error> {
        let empty = Numbering::default();
        let (part, base) = match &self.numbering {
            Some((p, n)) => (Some(p.as_str()), n),
            None => (None, &empty),
        };
        if doc.numbering == *base {
            return Ok(());
        }
        match part {
            Some(part) => {
                let t = xml::utf8(package.part(part).unwrap_or_default(), part)?.to_string();
                let w = w_prefix(&t, part)?;
                let new = numbering::patch(&t, &w, doc, base, part)?;
                replace(package, part, NUMBERING_CT, new)
            }
            None => {
                let new =
                    numbering::patch(numbering::EMPTY, &W("w".into()), doc, base, "numbering")?;
                self.add_part(package, "numbering.xml", NUMBERING_CT, "numbering", new)
            }
        }
    }

    /// Adds a part next to the main part, linked from it.
    fn add_part(
        &self,
        package: &mut Package,
        file: &str,
        content_type: &str,
        rel: &str,
        text: String,
    ) -> Result<(), Error> {
        let rel = format!("{REL_BASE}{rel}");
        self.add_part_as(package, file, content_type, rel, text)
    }

    /// The same with a whole relationship type.
    pub(crate) fn add_part_as(
        &self,
        package: &mut Package,
        file: &str,
        content_type: &str,
        rel_type: String,
        text: String,
    ) -> Result<(), Error> {
        let dir = self.main.part.rsplit_once('/').map_or("", |(d, _)| d);
        let name = format!("{dir}/{file}");
        package.set_part(&name, content_type, text)?;
        let id = package.unused_relationship_id(Some(&self.main.part))?;
        package.add_relationship(
            Some(&self.main.part),
            Relationship {
                id,
                rel_type,
                target: file.to_string(),
                external: false,
            },
        )?;
        Ok(())
    }
}

/// Replaces a part's bytes, keeping its content type.
pub(crate) fn replace(
    package: &mut Package,
    part: &str,
    default: &str,
    text: String,
) -> Result<(), Error> {
    let ct = package.content_type(part).unwrap_or(default).to_string();
    package.set_part(part, &ct, text.into_bytes())?;
    Ok(())
}
