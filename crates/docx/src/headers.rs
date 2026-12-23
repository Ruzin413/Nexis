//! Headers and footers: the parts, the references to them in section
//! properties, and the switch for even pages in the settings.
//!
//! Each reference is read into its own [`HeaderPlace`], also when two of
//! them name the same part; when one of those changes, it gets a new part.
//! A part that cannot be read, or an empty one, is left to the file: it is
//! not in the model and its reference stays as it is.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ed_model::doc::*;
use ed_model::history::Document;
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::props::{self, Edit, W};
use crate::read::{self, Reader};
use crate::write::{Shared, Writer, max_drawing_id, unchanged, unchanged_story};
use crate::xml::{self, Node};
use crate::{DocxFile, Error, REL_BASE, Source, note_numbers, r_prefix, replace, w_prefix};

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";

/// How much markup of parts that have been read before is read again.
const MAX_REPEATED: usize = 16 << 20;

#[derive(Clone, Debug)]
pub(crate) struct HeaderFile {
    /// Its relationship id in the main part.
    rel: String,
    pub source: Source,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Headers {
    pub read: HashMap<HeaderPlace, HeaderFile>,
    /// Number of references to each part.
    uses: HashMap<String, usize>,
}

/// New references of each section: a relationship id, or `None` to remove.
pub(crate) type Refs = HashMap<Section, Vec<(HeaderKind, HeaderPages, Option<String>)>>;

pub(crate) struct Reference {
    pub node: Node,
    pub kind: HeaderKind,
    pub pages: HeaderPages,
    /// Qualified name and value of the relationship attribute.
    pub id: (String, String),
}

/// The header and footer references in a `w:sectPr`.
pub(crate) fn references(sect: &str, w: &W) -> Result<Vec<Reference>, Error> {
    let root = xml::root(sect, "sectPr")?;
    let mut out = Vec::new();
    for node in xml::children(sect, &root, "sectPr")? {
        let kind = if node.is(w.p(), "headerReference") {
            HeaderKind::Header
        } else if node.is(w.p(), "footerReference") {
            HeaderKind::Footer
        } else {
            continue;
        };
        let attrs = xml::tag_attrs(node.tag(sect), "sectPr")?;
        let pages = match xml::get(&attrs, "type") {
            Some("first") => HeaderPages::First,
            Some("even") => HeaderPages::Even,
            _ => HeaderPages::Default,
        };
        if let Some(id) = attrs.into_iter().find(|(k, _)| k.ends_with(":id")) {
            out.push(Reference {
                node,
                kind,
                pages,
                id,
            });
        }
    }
    Ok(out)
}

fn rel_name(kind: HeaderKind) -> &'static str {
    match kind {
        HeaderKind::Header => "header",
        HeaderKind::Footer => "footer",
    }
}

/// Reads the sections of the body and their headers and footers into `doc`.
/// `sect` is the final `w:sectPr`.
pub(crate) fn read(
    package: &Package,
    main: &Source,
    rels: &[Relationship],
    sect: Option<&str>,
    doc: &mut Doc,
) -> Headers {
    let mut sections = Vec::new();
    for id in doc.body().to_vec() {
        let Some(markup) = main.origins.blocks.get(&id).and_then(|o| o.section()) else {
            continue;
        };
        let end = SectionBreak {
            page: read::read_page(markup, &main.w, &main.part).unwrap_or_default(),
            origin: Some(Arc::from(markup)),
        };
        if doc.set_section_break(id, Some(end)).is_ok() {
            sections.push((Section::EndedBy(id), markup));
        }
    }
    sections.extend(sect.map(|s| (Section::Last, s)));

    let mut out = Headers::default();
    let mut repeated = 0;
    for (section, markup) in sections {
        for r in references(markup, &main.w).unwrap_or_default() {
            let place = HeaderPlace::new(section, r.kind, r.pages);
            let suffix = format!("/{}", rel_name(r.kind));
            let Some(part) = rels
                .iter()
                .find(|x| x.id == r.id.1 && !x.external && x.rel_type.ends_with(&suffix))
                .and_then(|x| resolve_target(Some(&main.part), &x.target).ok())
            else {
                continue;
            };
            let Some(bytes) = package.part(&part) else {
                continue;
            };
            let uses = out.uses.entry(part.clone()).or_default();
            *uses += 1;
            if *uses > 1 {
                repeated += bytes.len();
            }
            if out.read.contains_key(&place) || repeated > MAX_REPEATED {
                continue;
            }
            match read_part(package, &part, place, doc) {
                Ok(source) if doc.children(Container::Header(place)).is_some() => {
                    out.read.insert(
                        place,
                        HeaderFile {
                            rel: r.id.1,
                            source,
                        },
                    );
                }
                Ok(_) => {}
                Err(_) => {
                    for op in doc.remove_header(place) {
                        let _ = doc.apply(&op);
                    }
                }
            }
        }
    }
    out
}

fn read_part(
    package: &Package,
    part: &str,
    place: HeaderPlace,
    doc: &mut Doc,
) -> Result<Source, Error> {
    let text = xml::utf8(package.part(part).unwrap_or_default(), part)?.to_string();
    let w = w_prefix(&text, part)?;
    let root = xml::root(&text, part)?;
    let nodes = xml::children(&text, &root, part)?;
    let rels = package.relationships(Some(part))?;
    let content = root.inner();
    let mut reader = Reader::new(&text, w.clone(), part, &rels, package, doc);
    let trailing =
        reader.container(Container::Header(place), &nodes, content.start, content.end)?;
    let origins = std::mem::take(&mut reader.origins);
    Ok(Source {
        part: part.to_string(),
        w,
        root: root.start..root.tag_end,
        r: r_prefix(root.tag(&text)),
        outer: String::new(),
        xml: text,
        content,
        trailing,
        origins,
    })
}

/// What saving the headers and footers leaves to do.
pub(crate) struct Saved {
    pub refs: Refs,
    /// Relationship ids and parts that nothing refers to any more.
    unused: Vec<(String, String)>,
    /// Parts that a section took over from one that is gone.
    kept: HashSet<String>,
    pub next_drawing: u64,
}

impl DocxFile {
    /// Every part with blocks in the model.
    pub(crate) fn sources(&self) -> impl Iterator<Item = &Source> {
        std::iter::once(&self.main)
            .chain(self.headers.read.values().map(|h| &h.source))
            .chain(self.stories.sources())
    }

    /// The root start tag of every such part.
    pub(crate) fn root_tags(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.main)
            .chain(self.headers.read.values().map(|h| &h.source))
            .map(Source::root_tag)
            .chain(self.stories.root_tags())
    }

    /// Writes the headers and footers that changed.
    pub(crate) fn save_headers(
        &self,
        doc: &Doc,
        package: &mut Package,
        shared: &Shared,
    ) -> Result<Saved, Error> {
        let max = self.sources().map(|s| max_drawing_id(&s.xml)).max();
        let mut out = Saved {
            refs: Refs::new(),
            unused: Vec::new(),
            kept: HashSet::new(),
            next_drawing: max.unwrap_or(0) + 1,
        };
        for section in doc.sections() {
            // A break that came from elsewhere brings no references along.
            let moved = match section {
                Section::EndedBy(b) => !self.holds_break(doc, b),
                Section::Last => false,
            };
            for kind in [HeaderKind::Header, HeaderKind::Footer] {
                for pages in [HeaderPages::Default, HeaderPages::First, HeaderPages::Even] {
                    let place = HeaderPlace::new(section, kind, pages);
                    let mut new = self.save_header(place, doc, package, shared, &mut out)?;
                    if new.is_none() && moved && doc.children(Container::Header(place)).is_some() {
                        new = self.headers.read.get(&place).map(|h| Some(h.rel.clone()));
                    }
                    if let Some(new) = new {
                        out.refs
                            .entry(section)
                            .or_default()
                            .push((kind, pages, new));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Writes one header or footer. Returns its new reference if that has
    /// to change: a relationship id, or `None` to remove it.
    #[allow(clippy::option_option)]
    fn save_header(
        &self,
        place: HeaderPlace,
        doc: &Doc,
        package: &mut Package,
        shared: &Shared,
        out: &mut Saved,
    ) -> Result<Option<Option<String>>, Error> {
        let story = Container::Header(place);
        let old = self.headers.read.get(&place);
        if doc.children(story).is_none() {
            let Some(old) = old else { return Ok(None) };
            if self.headers.uses.get(&old.source.part) == Some(&1) {
                let gone = (old.rel.clone(), old.source.part.clone());
                out.unused.push(gone);
            }
            return Ok(Some(None));
        }
        let ct = format!("{CT}{}+xml", rel_name(place.kind));
        let mut new_part = None;
        let source = match old {
            Some(old) => {
                if unchanged_story(&old.source, doc, story) {
                    return Ok(None);
                }
                if self.headers.uses.get(&old.source.part) == Some(&1) {
                    old.source.clone()
                } else {
                    // Another section shows the same part as it was.
                    let name = self.unused_name(place.kind, package);
                    for r in package.relationships(Some(&old.source.part))? {
                        package.add_relationship(Some(&name), r)?;
                    }
                    new_part = Some(name.clone());
                    Source {
                        part: name,
                        ..old.source.clone()
                    }
                }
            }
            None => {
                if let Some(h) = self.moved_header(story, place.kind, doc) {
                    out.kept.insert(h.source.part.clone());
                    return Ok(Some(Some(h.rel.clone())));
                }
                let name = self.unused_name(place.kind, package);
                new_part = Some(name.clone());
                self.empty_source(place.kind, name)
            }
        };
        let mut writer = Writer::new(self, &source, story, doc, package, shared)?;
        writer.next_drawing = out.next_drawing;
        let text = writer.text()?;
        out.next_drawing = writer.next_drawing;
        let Some(name) = new_part else {
            replace(package, &source.part, &ct, text)?;
            return Ok(None);
        };
        package.set_part(&name, &ct, text)?;
        let id = package.unused_relationship_id(Some(&self.main.part))?;
        let target = name.rsplit_once('/').map_or(name.as_str(), |(_, f)| f);
        package.add_relationship(
            Some(&self.main.part),
            Relationship {
                id: id.clone(),
                rel_type: format!("{REL_BASE}{}", rel_name(place.kind)),
                target: target.to_string(),
                external: false,
            },
        )?;
        Ok(Some(Some(id)))
    }

    /// The header read elsewhere that holds just the blocks of `story` as
    /// they were, when the place it was read for has none any more.
    fn moved_header(&self, story: Container, kind: HeaderKind, doc: &Doc) -> Option<&HeaderFile> {
        let now = doc.children(story)?;
        let (_, h) = self.headers.read.iter().find(|(p, h)| {
            let was = Container::Header(**p);
            p.kind == kind
                && doc.children(was).is_none()
                && h.source.origins.containers.get(&was).map(Vec::as_slice) == Some(now)
                && now.iter().all(|b| unchanged(&h.source, doc, *b))
        })?;
        Some(h)
    }

    /// Whether the section break at `block` is written on the markup it had
    /// in the file.
    pub(crate) fn holds_break(&self, doc: &Doc, block: BlockId) -> bool {
        let was = self.main.origins.blocks.get(&block);
        let was = was.and_then(|o| o.section());
        was.is_some() && doc.section_break(block).and_then(|b| b.origin.as_deref()) == was
    }

    /// A name for a new part next to the main part.
    fn unused_name(&self, kind: HeaderKind, package: &Package) -> String {
        let dir = self.main.part.rsplit_once('/').map_or("", |(d, _)| d);
        (1..)
            .map(|n| format!("{dir}/{}{n}.xml", rel_name(kind)))
            .find(|n| package.part(n).is_none() && package.part(&rels_part_name(Some(n))).is_none())
            .expect("an unused name exists")
    }

    /// A header without blocks.
    fn empty_source(&self, kind: HeaderKind, part: String) -> Source {
        self.empty_part(
            part,
            match kind {
                HeaderKind::Header => "hdr",
                HeaderKind::Footer => "ftr",
            },
        )
    }

    /// A new part with the root element `name`. The root has the main
    /// part's namespaces, so markup copied from there keeps its meaning.
    pub(crate) fn empty_part(&self, part: String, name: &str) -> Source {
        let main = &self.main;
        let tag = xml::open_tag(main.root_tag());
        let attrs = &tag[1 + xml::tag_name(&tag).len()..];
        let name = main.w.q(name);
        let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        let start = format!("{decl}<{name}{attrs}");
        let at = start.len();
        Source {
            part,
            root: decl.len()..at,
            outer: String::new(),
            xml: format!("{start}</{name}>"),
            w: main.w.clone(),
            r: main.r.clone(),
            content: at..at,
            trailing: at..at,
            origins: read::Origins::default(),
        }
    }

    /// Removes parts whose last reference is gone.
    pub(crate) fn drop_unused(&self, saved: &Saved, package: &mut Package) -> Result<(), Error> {
        for (rel, part) in &saved.unused {
            if saved.kept.contains(part) {
                continue;
            }
            package.remove_relationship(Some(&self.main.part), rel)?;
            package.remove_part(&rels_part_name(Some(part)));
            package.remove_part(part);
        }
        Ok(())
    }

    /// Writes the switches for even pages and for the background, and for each new notes part (its
    /// settings element and note element) that it has separators.
    pub(crate) fn save_settings(
        &self,
        doc: &Doc,
        package: &mut Package,
        notes: &[(&'static str, &'static str)],
    ) -> Result<(), Error> {
        let even = doc.page.even_and_odd;
        // The switch stays when the background goes: it means nothing then.
        let shows = doc.page.background.is_some() && self.page.background.is_none();
        let hyphens = doc.hyphenation != self.hyphenation;
        let numbers = doc.note_numbers != self.note_numbers;
        let mode = doc
            .compat_mode
            .filter(|_| doc.compat_mode != self.compat_mode);
        let same = !shows && !hyphens && mode.is_none() && notes.is_empty() && !numbers;
        if even == self.page.even_and_odd && same && self.protect.same(doc) {
            return Ok(());
        }
        let ct = format!("{CT}settings+xml");
        let edit = |t: &str, w: &W, part: &str| -> Result<String, Error> {
            let mut edits = crate::settings::edits(&doc.hyphenation, &self.hyphenation, w);
            edits.extend(self.protect.edits(doc, w));
            if shows {
                let on = format!("<{}/>", w.q("displayBackgroundShape"));
                edits.push(("displayBackgroundShape", Edit::Element(on)));
            }
            if even != self.page.even_and_odd {
                edits.push((
                    "evenAndOddHeaders",
                    match even {
                        true => Edit::Element(format!("<{}/>", w.q("evenAndOddHeaders"))),
                        false => Edit::Remove,
                    },
                ));
            }
            let root = xml::root(t, part)?;
            let kids = xml::children(t, &root, part)?;
            if let Some(version) = mode {
                edits.push(crate::settings::set_mode(t, &kids, version, w, part)?);
            }
            let separators = |(pr, note): &(&'static str, &str)| {
                let (n, id, pr_name) = (w.q(note), w.q("id"), w.q(pr));
                let text = format!("<{pr_name}><{n} {id}=\"-1\"/><{n} {id}=\"0\"/></{pr_name}>");
                (*pr, text)
            };
            let new: Vec<_> = notes.iter().map(separators).collect();
            let change = (&doc.note_numbers, &self.note_numbers);
            edits.extend(note_numbers::edits(t, &kids, change, &new, w, part)?);
            let name = w.q("settings");
            let new = props::patch(Some(root.text(t)), &name, w, SETTINGS_ORDER, edits, part)?;
            Ok(xml::splice(t, vec![(root.range(), new)]))
        };
        match &self.settings {
            Some(part) => {
                let t = xml::utf8(package.part(part).unwrap_or_default(), part)?;
                let new = edit(t, &w_prefix(t, part)?, part)?;
                replace(package, part, &ct, new)
            }
            None => {
                let t = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:settings xmlns:w=\"{}\"/>",
                    crate::W_NS
                );
                let new = edit(&t, &W("w".into()), "settings")?;
                self.add_part(package, "settings.xml", &ct, "settings", new)
            }
        }
    }
}

/// `w:displayBackgroundShape` and the settings that come after it.
pub(crate) const SETTINGS_ORDER: &[&str] = &[
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
    "trackRevisions",
    "doNotTrackMoves",
    "doNotTrackFormatting",
    "documentProtection",
    "autoFormatOverride",
    "styleLockTheme",
    "styleLockQFSet",
    "defaultTabStop",
    "autoHyphenation",
    "consecutiveHyphenLimit",
    "hyphenationZone",
    "doNotHyphenateCaps",
    "showEnvelope",
    "summaryLength",
    "clickAndTypeStyle",
    "defaultTableStyle",
    "evenAndOddHeaders",
    "bookFoldRevPrinting",
    "bookFoldPrinting",
    "bookFoldPrintingSheets",
    "drawingGridHorizontalSpacing",
    "drawingGridVerticalSpacing",
    "displayHorizontalDrawingGridEvery",
    "displayVerticalDrawingGridEvery",
    "doNotUseMarginsForDrawingGridOrigin",
    "drawingGridHorizontalOrigin",
    "drawingGridVerticalOrigin",
    "doNotShadeFormData",
    "noPunctuationKerning",
    "characterSpacingControl",
    "printTwoOnOne",
    "strictFirstAndLastChars",
    "noLineBreaksAfter",
    "noLineBreaksBefore",
    "savePreviewPicture",
    "doNotValidateAgainstSchema",
    "saveInvalidXml",
    "ignoreMixedContent",
    "alwaysShowPlaceholderText",
    "doNotDemarcateInvalidXml",
    "saveXmlDataOnly",
    "useXSLTWhenSaving",
    "saveThroughXslt",
    "showXMLTags",
    "alwaysMergeEmptyNamespace",
    "updateFields",
    "hdrShapeDefaults",
    "footnotePr",
    "endnotePr",
    "compat",
    "docVars",
    "rsids",
    "attachedSchema",
    "themeFontLang",
    "clrSchemeMapping",
    "doNotIncludeSubdocsInStats",
    "doNotAutoCompressPictures",
    "forceUpgrade",
    "captions",
    "readModeInkLockDown",
    "smartTagType",
    "schemaLibrary",
    "shapeDefaults",
    "doNotEmbedSmartTags",
    "decimalSymbol",
    "listSeparator",
];

/// Whether the settings give even pages their own headers.
pub(crate) fn even_and_odd(text: &str, w: &W, part: &str) -> Result<bool, Error> {
    switch(text, w, part, "evenAndOddHeaders")
}

/// Whether the colour of the paper is shown.
pub(crate) fn shows_background(text: &str, w: &W, part: &str) -> Result<bool, Error> {
    switch(text, w, part, "displayBackgroundShape")
}

fn switch(text: &str, w: &W, part: &str, name: &str) -> Result<bool, Error> {
    let root = xml::root(text, part)?;
    Ok(xml::children(text, &root, part)?
        .iter()
        .find(|n| n.is(w.p(), name))
        .is_some_and(|n| props::toggle(xml::attr(text, n, "val").as_deref())))
}
