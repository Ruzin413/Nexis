//! Builds a PDF from render display lists.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use ed_render::{DisplayList, FontId};

use crate::Error;
use crate::file::PdfFile;
use crate::font::{FontEntry, embed_font};
use crate::layer::Extras;
use crate::meta::{self, Properties};
use crate::navigation::{
    Bookmark, Link, PageLabels, Pages, Place, Target, page_labels, write_bookmarks,
};
use crate::object::{Object, Stream};
use crate::page::{PageWriter, finite, glyph_count};
use crate::picture::Picture;
use crate::protect::{Lock, Protection};
use crate::structure::{self, Content, Element, ElementId, Kid, Node, Role};

/// Source text for a group of glyphs in a display list.
///
/// `glyphs` is a range into the glyphs of the page's display list, counted in
/// display-list order; only [`ed_render::Item::Glyphs`] contributes glyphs,
/// those inside an [`ed_render::Item::Rotated`] included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub glyphs: Range<usize>,
    pub text: String,
}

impl TextSpan {
    pub fn new(glyphs: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            glyphs,
            text: text.into(),
        }
    }
}

/// How the file is written. The default is a plain file without protection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Makes the file smaller: small objects are compressed together,
    /// pictures are stored better and only once, fonts without what no
    /// reader needs. Right for every file a user saves.
    pub small: bool,
    /// Writes PDF/A-2b, for archives. Not together with a password.
    pub pdf_a: bool,
    /// Encrypts the file. It is then always small.
    pub protection: Option<Protection>,
}

/// What a page has besides what it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageMarks {
    pub links: Vec<Link>,
    /// Which element each part of the page belongs to. Where entries overlap
    /// the later one counts, so give a table cell before a paragraph in it.
    /// What is in none, such as page numbers, headers and lines, is left out
    /// by screen readers.
    pub content: Vec<(Content, ElementId)>,
}

struct Page {
    width: f64,
    height: f64,
    scale: f64,
    content: Vec<u8>,
    fonts: BTreeSet<FontId>,
    alphas: BTreeSet<u8>,
    pictures: BTreeSet<String>,
    extras: Extras,
    links: Vec<Link>,
}

/// PDF exporter collecting registered fonts, pages and what is known of the
/// document.
#[derive(Default)]
pub struct PdfExport {
    fonts: BTreeMap<FontId, FontEntry>,
    /// With the number pages call it by, which later pictures do not change.
    pictures: BTreeMap<String, (usize, Picture)>,
    pages: Vec<Page>,
    properties: Properties,
    /// Whether more than the title is known.
    has_properties: bool,
    options: Options,
    bookmarks: Vec<Bookmark>,
    places: BTreeMap<String, Place>,
    labels: Vec<PageLabels>,
    /// The first is the document itself; without structure there is none.
    nodes: Vec<Node>,
    next_font_number: u32,
    used_alphas: BTreeSet<u8>,
}

fn entry(key: &str, value: Object) -> (String, Object) {
    (key.to_string(), value)
}

fn name(name: &str) -> Object {
    Object::Name(name.to_string())
}

impl PdfExport {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a TrueType font for use by pages.
    pub fn add_font(&mut self, id: FontId, data: &[u8]) -> Result<(), Error> {
        if self.fonts.contains_key(&id) {
            return Err(Error::DuplicateFont(id));
        }
        let number = self.next_font_number + 1;
        let entry = FontEntry::parse(id, data, format!("F{number}"))?;
        self.next_font_number = number;
        self.fonts.insert(id, entry);
        Ok(())
    }

    /// Registers an upright TrueType font whose glyphs are drawn leaning
    /// right by `slant` per unit of height: an italic for a family without
    /// one.
    pub fn add_slanted_font(&mut self, id: FontId, data: &[u8], slant: f32) -> Result<(), Error> {
        let slant = finite(slant, "slant")?;
        self.add_font(id, data)?;
        if let Some(entry) = self.fonts.get_mut(&id) {
            entry.slant = slant;
        }
        Ok(())
    }

    /// Draws the glyphs of a registered font thicker by this part of their
    /// size: a bold for a family without one.
    pub fn thicken_font(&mut self, id: FontId, by: f32) -> Result<(), Error> {
        let by = finite(by, "thickness")?;
        let entry = self.fonts.get_mut(&id).ok_or(Error::UnknownFont(id))?;
        entry.thicker = by.max(0.0);
        Ok(())
    }

    /// Registers the picture that image items name `media`. A picture that
    /// was not registered is drawn as a grey box.
    pub fn add_picture(&mut self, media: impl Into<String>, picture: Picture) {
        let media = media.into();
        let next = self.pictures.len();
        let number = self.pictures.get(&media).map_or(next, |(n, _)| *n);
        self.pictures.insert(media, (number, picture));
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.properties.title = title.into();
    }

    /// Sets title, author, language and so on; also replaces a title set
    /// before.
    pub fn set_properties(&mut self, properties: Properties) {
        self.properties = properties;
        self.has_properties = true;
    }

    /// Must come before the first page.
    pub fn set_options(&mut self, options: Options) -> Result<(), Error> {
        if !self.pages.is_empty() {
            return Err(Error::InvalidOptions("options come before the pages"));
        }
        if options.pdf_a && options.protection.is_some() {
            return Err(Error::InvalidOptions("a PDF/A file cannot have a password"));
        }
        self.options = options;
        Ok(())
    }

    /// Adds a bookmark after those that are there. One that leads to no page
    /// is left out of the file.
    pub fn add_bookmark(&mut self, bookmark: Bookmark) {
        self.bookmarks.push(bookmark);
    }

    /// Gives a place a name that links and bookmarks can use.
    pub fn add_place(&mut self, name: impl Into<String>, place: Place) {
        self.places.insert(name.into(), place);
    }

    pub fn set_page_labels(&mut self, labels: Vec<PageLabels>) {
        self.labels = labels;
    }

    /// Adds an element to the structure of the document, after the others
    /// that have the same parent; `None` stands for the document itself. The
    /// order in which elements are added is the order they are read in, and a
    /// file with elements is a tagged one. [`PageMarks::content`] says what
    /// belongs to an element; it may lie on several pages.
    pub fn add_element(&mut self, parent: Option<ElementId>, element: Element) -> ElementId {
        if self.nodes.is_empty() {
            self.nodes.push(Node::new(Element::new(Role::Section)));
        }
        let id = self.nodes.len();
        self.nodes.push(Node::new(element));
        // An element of another export would be out of place anywhere.
        let parent = parent.map_or(0, |parent| parent.0).min(id - 1);
        self.nodes[parent].kids.push(Kid::Element(id));
        ElementId(id)
    }

    /// Adds one page from a display list. `scale` converts display-list
    /// logical pixels to PDF points. Y grows downwards in the display list
    /// and upwards in PDF.
    pub fn add_page(
        &mut self,
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        display_list: &DisplayList,
        text_spans: &[TextSpan],
    ) -> Result<(), Error> {
        let marks = PageMarks::default();
        self.add_marked_page(width_pt, height_pt, scale, display_list, text_spans, &marks)
    }

    /// Adds a page as [`PdfExport::add_page`] does, with links and with what
    /// its parts are.
    pub fn add_marked_page(
        &mut self,
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        display_list: &DisplayList,
        text_spans: &[TextSpan],
        marks: &PageMarks,
    ) -> Result<(), Error> {
        let width = finite(width_pt, "page width")?;
        let height = finite(height_pt, "page height")?;
        if width <= 0.0 || height <= 0.0 {
            return Err(Error::InvalidPageSize);
        }
        let scale = finite(scale, "scale")?;
        if scale <= 0.0 {
            return Err(Error::InvalidScale);
        }

        let glyph_total: usize = display_list.items.iter().map(glyph_count).sum();
        for span in text_spans {
            if span.glyphs.start > span.glyphs.end || span.glyphs.end > glyph_total {
                return Err(Error::InvalidTextSpan(
                    "glyph range is outside the display list",
                ));
            }
        }
        let mut active: Vec<&TextSpan> = text_spans
            .iter()
            .filter(|span| !span.glyphs.is_empty())
            .collect();
        active.sort_by_key(|span| (span.glyphs.start, span.glyphs.end));
        if active
            .windows(2)
            .any(|w| w[1].glyphs.start < w[0].glyphs.end)
        {
            return Err(Error::InvalidTextSpan("text spans overlap"));
        }
        let is_known = |(_, id): &(Content, ElementId)| id.0 > 0 && id.0 < self.nodes.len();
        if !marks.content.iter().all(is_known) {
            return Err(Error::UnknownElement);
        }

        // A page that cannot be written leaves no elements behind.
        let known: Vec<usize> = self.nodes.iter().map(|node| node.kids.len()).collect();
        let page = self.pages.len();
        let mut writer = PageWriter::new(
            &mut self.fonts,
            &self.pictures,
            &mut self.nodes,
            marks,
            page,
            scale,
            height,
            self.options.pdf_a,
            &active,
        );
        let written = writer.write(&display_list.items);
        let content = std::mem::take(&mut writer.content);
        let (fonts, alphas) = (writer.used_fonts, writer.used_alphas);
        let (pictures, link_nodes) = (writer.used_pictures, writer.link_nodes);
        let extras = writer.extras;
        let mut link_texts = writer.link_texts;
        if let Err(error) = written {
            self.nodes.truncate(known.len());
            for (node, count) in self.nodes.iter_mut().zip(known) {
                node.kids.truncate(count);
            }
            return Err(error);
        }

        // Every link annotation belongs to an element.
        if !self.nodes.is_empty() {
            let first = self
                .pages
                .iter()
                .map(|page| page.links.len())
                .sum::<usize>();
            for link in 0..marks.links.len() {
                let mut owner = link_nodes
                    .range((link, 0)..(link + 1, 0))
                    .next()
                    .map(|v| *v.1);
                if owner.is_none() {
                    // It lies over a picture, or nothing that is read.
                    let area = marks.links[link].rect;
                    let middle =
                        ed_render::Point::new(area.x + area.w / 2.0, area.y + area.h / 2.0);
                    let around =
                        marks
                            .content
                            .iter()
                            .rev()
                            .find_map(|(content, id)| match content {
                                Content::Area(area) if area.contains(middle) => Some(id.0),
                                _ => None,
                            });
                    let description = marks.links[link].description.clone();
                    let node = self.nodes.len();
                    self.nodes
                        .push(Node::new(Element::with_alt(Role::Link, description)));
                    self.nodes[around.unwrap_or(0)]
                        .kids
                        .push(Kid::Element(node));
                    owner = Some(node);
                }
                if let Some(owner) = owner {
                    let link = first + link;
                    self.nodes[owner].kids.push(Kid::Annotation { page, link });
                }
            }
        }
        let mut links = marks.links.clone();
        for (index, link) in links.iter_mut().enumerate() {
            if link.description.is_empty() && !matches!(link.target, Target::Address(_)) {
                link.description = link_texts.remove(&index).unwrap_or_default();
            }
        }
        self.used_alphas.extend(alphas.iter().copied());
        self.pages.push(Page {
            width,
            height,
            scale,
            content,
            fonts,
            alphas,
            pictures,
            extras,
            links,
        });
        Ok(())
    }

    /// Serializes the PDF file.
    pub fn finish(&self) -> Result<Vec<u8>, Error> {
        let mut file = PdfFile::new();
        let small = self.options.small || self.options.protection.is_some();
        let is_tagged = !self.nodes.is_empty();

        let mut font_refs: BTreeMap<FontId, u32> = BTreeMap::new();
        for (id, entry) in &self.fonts {
            if entry.is_used() {
                font_refs.insert(*id, embed_font(&mut file, entry, small));
            }
        }

        let mut gs_refs: BTreeMap<u8, u32> = BTreeMap::new();
        for &alpha in &self.used_alphas {
            let value = f64::from(alpha) / 255.0;
            let dict = Object::Dict(vec![
                entry("Type", name("ExtGState")),
                entry("ca", Object::Real(value)),
                entry("CA", Object::Real(value)),
            ]);
            gs_refs.insert(alpha, file.add_object(dict));
        }

        let used: BTreeSet<&String> = self.pages.iter().flat_map(|p| &p.pictures).collect();
        let mut picture_refs: BTreeMap<&String, (usize, u32)> = BTreeMap::new();
        let mut embedded: Vec<(&Picture, u32)> = Vec::new();
        for (media, (number, picture)) in &self.pictures {
            if !used.contains(media) {
                continue;
            }
            // The same picture may have come under several names.
            let known = embedded
                .iter()
                .find(|(other, _)| small && *other == picture);
            let at = match known {
                Some((_, at)) => *at,
                None => picture.embed(&mut file, small),
            };
            embedded.push((picture, at));
            picture_refs.insert(media, (*number, at));
        }

        let pages_ref = file.add_object(Object::Null);
        // Links lead to pages that come later.
        let page_refs: Vec<u32> = if self.pages.iter().any(|page| !page.links.is_empty()) {
            self.pages
                .iter()
                .map(|_| file.add_object(Object::Null))
                .collect()
        } else {
            Vec::new()
        };
        let mut known: Vec<(u32, f64, f64)> = page_refs
            .iter()
            .zip(&self.pages)
            .map(|(number, page)| (*number, page.height, page.scale))
            .collect();
        let mut annotations = Vec::new();
        for (index, page) in self.pages.iter().enumerate() {
            let content_ref = file.add_object(Object::Stream(Stream::new(page.content.clone())));
            let mut resources = Vec::new();
            if !page.fonts.is_empty() {
                let mut font_dict = Vec::new();
                for font_id in &page.fonts {
                    let Some(entry) = self.fonts.get(font_id) else {
                        return Err(Error::UnknownFont(*font_id));
                    };
                    let Some(&font_ref) = font_refs.get(font_id) else {
                        return Err(Error::UnknownFont(*font_id));
                    };
                    font_dict.push((entry.resource.clone(), Object::Reference(font_ref)));
                }
                resources.push(entry("Font", Object::Dict(font_dict)));
            }
            if !page.alphas.is_empty() {
                let mut gs_dict = Vec::new();
                for &alpha in &page.alphas {
                    if alpha == 255 {
                        continue;
                    }
                    let Some(&gs_ref) = gs_refs.get(&alpha) else {
                        return Err(Error::InvalidGeometry("missing graphics state"));
                    };
                    gs_dict.push((format!("GS{alpha}"), Object::Reference(gs_ref)));
                }
                resources.push(entry("ExtGState", Object::Dict(gs_dict)));
            }
            let images: Vec<(String, Object)> = page
                .pictures
                .iter()
                .filter_map(|media| picture_refs.get(media))
                .map(|(number, at)| (format!("Im{number}"), Object::Reference(*at)))
                .collect();
            if !images.is_empty() {
                resources.push(entry("XObject", Object::Dict(images)));
            }
            let resources = page.extras.embed(&mut file, resources)?;
            let mut dict = vec![
                entry("Type", name("Page")),
                entry("Parent", Object::Reference(pages_ref)),
                entry(
                    "MediaBox",
                    Object::Array(vec![
                        Object::Int(0),
                        Object::Int(0),
                        Object::Real(tidy(page.width)),
                        Object::Real(tidy(page.height)),
                    ]),
                ),
                entry("Resources", resources),
                entry("Contents", Object::Reference(content_ref)),
            ];
            if !page.links.is_empty() {
                let places = Pages {
                    pages: &known,
                    places: &self.places,
                };
                let first = annotations.len();
                for link in &page.links {
                    let key = is_tagged.then_some(self.pages.len() + annotations.len());
                    let link = link_annotation(link, page, &places, key)?;
                    annotations.push(file.add_object(link));
                }
                let own = annotations[first..].iter();
                let own = own.map(|number| Object::Reference(*number)).collect();
                dict.push(entry("Annots", Object::Array(own)));
            }
            if is_tagged {
                dict.push(entry("StructParents", Object::Int(index as i64)));
                dict.push(entry("Tabs", name("S")));
            }
            let dict = Object::Dict(dict);
            match page_refs.get(index) {
                Some(number) => file.set_object(*number, dict)?,
                None => known.push((file.add_object(dict), page.height, page.scale)),
            }
        }
        let page_refs: Vec<u32> = known.iter().map(|page| page.0).collect();

        let pages_dict = Object::Dict(vec![
            entry("Type", name("Pages")),
            entry(
                "Kids",
                Object::Array(page_refs.iter().map(|&r| Object::Reference(r)).collect()),
            ),
            entry("Count", Object::Int(page_refs.len() as i64)),
        ]);
        file.set_object(pages_ref, pages_dict)?;

        let mut catalog = vec![
            entry("Type", name("Catalog")),
            entry("Pages", Object::Reference(pages_ref)),
        ];
        let places = Pages {
            pages: &known,
            places: &self.places,
        };
        if let Some(root) = write_bookmarks(&mut file, &self.bookmarks, &places)? {
            catalog.push(entry("Outlines", Object::Reference(root)));
        }
        if let Some(labels) = page_labels(&self.labels) {
            catalog.push(entry("PageLabels", labels));
        }
        if is_tagged {
            let root = structure::write(&mut file, &self.nodes, &page_refs, &annotations)?;
            let marked = Object::Dict(vec![entry("Marked", Object::Bool(true))]);
            catalog.push(entry("StructTreeRoot", Object::Reference(root)));
            catalog.push(entry("MarkInfo", marked));
        }
        if !self.properties.language.is_empty() {
            catalog.push(entry("Lang", text_string(&self.properties.language)));
        }
        if (is_tagged || self.has_properties) && !self.properties.title.is_empty() {
            let view = Object::Dict(vec![entry("DisplayDocTitle", Object::Bool(true))]);
            catalog.push(entry("ViewerPreferences", view));
        }
        if self.options.pdf_a || is_tagged {
            let xmp = file.add_object(meta::xmp(&self.properties, self.options.pdf_a));
            catalog.push(entry("Metadata", Object::Reference(xmp)));
        }
        if self.options.pdf_a {
            let dict = vec![entry("N", Object::Int(3))];
            let profile = Object::Stream(Stream::with_dict(dict, meta::srgb_profile()));
            let profile = file.add_object(profile);
            let intent = Object::Dict(vec![
                entry("Type", name("OutputIntent")),
                entry("S", name("GTS_PDFA1")),
                entry("OutputConditionIdentifier", text_string("sRGB")),
                entry("Info", text_string("sRGB")),
                entry("DestOutputProfile", Object::Reference(profile)),
            ]);
            catalog.push(entry("OutputIntents", Object::Array(vec![intent])));
        }
        let catalog_ref = file.add_object(Object::Dict(catalog));
        let info_ref = file.add_object(meta::info(&self.properties));
        file.set_info(info_ref);

        if small {
            let lock = self.options.protection.as_ref().map(Lock::new);
            file.write_small(catalog_ref, lock.transpose()?)
        } else {
            file.write(catalog_ref)
        }
    }
}

/// `key` is its place in the parent tree of the structure.
fn link_annotation(
    link: &Link,
    page: &Page,
    places: &Pages,
    key: Option<usize>,
) -> Result<Object, Error> {
    let r = link.rect;
    let place = |v: f32| finite(v, "link").map(|v| v * page.scale);
    let (x, y, w, h) = (place(r.x)?, place(r.y)?, place(r.w)?, place(r.h)?);
    let sides = [x, page.height - y - h, x + w, page.height - y];
    let sides = sides.map(|v| Object::Real((v * 100.0).round() / 100.0));
    let none = Object::Array(vec![Object::Int(0); 3]);
    let mut dict = vec![
        entry("Type", name("Annot")),
        entry("Subtype", name("Link")),
        entry("Rect", Object::Array(sides.to_vec())),
        entry("Border", none),
        // To be printed, which PDF/A asks for.
        entry("F", Object::Int(4)),
    ];
    dict.extend(places.action(&link.target));
    let description = match &link.target {
        Target::Address(address) if link.description.is_empty() => address,
        _ => &link.description,
    };
    if !description.is_empty() {
        dict.push(entry("Contents", text_string(description)));
    }
    if let Some(key) = key {
        dict.push(entry("StructParent", Object::Int(key as i64)));
    }
    Ok(Object::Dict(dict))
}

fn tidy(value: f64) -> f64 {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    if rounded > 0.0 { rounded } else { value }
}

pub(crate) fn text_string(text: &str) -> Object {
    if text.chars().all(|c| (' '..='~').contains(&c)) {
        Object::String(text.as_bytes().to_vec())
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        Object::HexString(bytes)
    }
}
