//! Saves a presentation by patching the package it was read from.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use ed_model::doc::{CharFormat, Link, Theme};
use ed_model::slides::*;
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::form_reuse::TakenMaster;
use crate::props::{self, Ctx};
use crate::read::{self, part_text, r_id, shape_nodes};
use crate::shapes::{self, ShapeOut};
use crate::text::TextOut;
use crate::xml::{self, Node};
use crate::{
    Error, OrigSlide, PptxFile, REL_BASE, actions, anim, charts, clips, comments, headers, look,
    notes, resize, show,
};

#[path = "masters_write.rs"]
mod masters_write;
pub(crate) use masters_write::{FIRST_ID, listed_ids};

pub(crate) const SLIDE_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const PRES_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const NAMESPACES: [(&str, &str); 3] = [
    ("a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
    (
        "p",
        "http://schemas.openxmlformats.org/presentationml/2006/main",
    ),
    (
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
];
const SECTIONS_URI: &str = "{521415D9-36F7-43E2-AB2F-B90AF26B5E84}";

const BLANK_SLIDE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#;

/// Relationship types whose targets a copied slide shares with its source
/// instead of copying them.
const SHARED: &[&str] = &[
    "/slideLayout",
    "/image",
    "/media",
    "/video",
    "/audio",
    "/hyperlink",
    "/slide",
    "/notesMaster",
    "/slideMaster",
    "/theme",
    "/tags",
];

/// The path from one part's folder to another part.
pub(crate) fn relative(from: &str, to: &str) -> String {
    let from_dir: Vec<&str> = from
        .trim_start_matches('/')
        .split('/')
        .collect::<Vec<_>>()
        .split_last()
        .map_or(Vec::new(), |(_, d)| d.to_vec());
    let to_parts: Vec<&str> = to.trim_start_matches('/').split('/').collect();
    let common = from_dir
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out: Vec<&str> = vec![".."; from_dir.len() - common];
    out.extend(&to_parts[common..]);
    out.join("/")
}

/// A part name like `stem` + number + `ext` that the package does not use.
pub(crate) fn unused_name(package: &Package, like: &str) -> String {
    unused_name_but(package, like, &[])
}

/// Like [`unused_name`], also avoiding `taken`.
pub(crate) fn unused_name_but(package: &Package, like: &str, taken: &[String]) -> String {
    let (dir, file) = like.rsplit_once('/').unwrap_or(("", like));
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut n = 1;
    loop {
        let name = format!("{dir}/{stem}{n}.{ext}");
        if package.part(&name).is_none() && !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

/// Relationships to add to one part while writing it.
#[derive(Default)]
struct NewRels {
    existing: Vec<Relationship>,
    added: Vec<Relationship>,
}

impl NewRels {
    fn id(&self) -> String {
        let used: HashSet<&str> = self
            .existing
            .iter()
            .chain(&self.added)
            .map(|r| r.id.as_str())
            .collect();
        let mut n = used.len() + 1;
        loop {
            let id = format!("rId{n}");
            if !used.contains(id.as_str()) {
                return id;
            }
            n += 1;
        }
    }

    fn find(&self, pred: impl Fn(&Relationship) -> bool) -> Option<String> {
        self.existing
            .iter()
            .chain(&self.added)
            .find(|r| pred(r))
            .map(|r| r.id.clone())
    }

    fn link(&mut self, url: &str) -> String {
        if let Some(id) =
            self.find(|r| r.external && r.target == url && r.rel_type.ends_with("/hyperlink"))
        {
            return id;
        }
        let id = self.id();
        self.added.push(Relationship {
            id: id.clone(),
            rel_type: format!("{REL_BASE}hyperlink"),
            target: url.to_string(),
            external: true,
        });
        id
    }

    fn media(&mut self, part: &str, media: &str) -> String {
        self.part(part, media, "image")
    }

    /// The relationship of `part` to another part, by the end of its type.
    fn part(&mut self, part: &str, to: &str, kind: &str) -> String {
        self.typed(part, to, format!("{REL_BASE}{kind}"))
    }

    fn typed(&mut self, part: &str, to: &str, rel_type: String) -> String {
        let kind = rel_type.rsplit('/').next();
        if let Some(id) = self.find(|r| {
            !r.external
                && r.rel_type.rsplit('/').next() == kind
                && resolve_target(Some(part), &r.target).is_ok_and(|t| t.eq_ignore_ascii_case(to))
        }) {
            return id;
        }
        let id = self.id();
        self.added.push(Relationship {
            id: id.clone(),
            rel_type,
            target: relative(part, to),
            external: false,
        });
        id
    }

    /// The relationships of a clip: to its file as a video or sound, and as
    /// newer programs look for it.
    fn clip(&mut self, part: &str, clip: &Clip) -> clips::Ids {
        const NEWER: &str = "http://schemas.microsoft.com/office/2007/relationships/media";
        let kind = if clip.sound { "audio" } else { "video" };
        let types = [format!("{REL_BASE}{kind}"), NEWER.to_string()];
        types.map(|rel_type| match &clip.source {
            ClipSource::Inside(key) => self.typed(part, key, rel_type),
            ClipSource::Linked(path) => self.outside(&actions::target_of(path), rel_type),
        })
    }

    fn outside(&mut self, target: &str, rel_type: String) -> String {
        let same = |r: &Relationship| r.external && r.target == target && r.rel_type == rel_type;
        if let Some(id) = self.find(same) {
            return id;
        }
        let id = self.id();
        self.added.push(Relationship {
            id: id.clone(),
            rel_type,
            target: target.to_string(),
            external: true,
        });
        id
    }
}

struct Writer<'a> {
    file: &'a PptxFile,
    pres: &'a Presentation,
    package: Package,
    /// The parts the slides go to.
    parts: HashMap<SlideId, String>,
    layout_parts: HashMap<LayoutId, String>,
    /// The slides as read, by part.
    read_slides: HashMap<String, SlideId>,
    /// The relationship to a notes master made while saving.
    notes_master: Option<String>,
    /// The slides' numbers in the presentation, if it was written.
    numbers: HashMap<SlideId, u32>,
    /// Whether parts may have lost their last use.
    dropped: bool,
}

impl PptxFile {
    /// Writes `pres` back into the file it was read from.
    pub fn save(&self, pres: &Presentation) -> Result<Vec<u8>, Error> {
        let mut w = Writer {
            file: self,
            pres,
            package: self.package.clone(),
            parts: HashMap::new(),
            layout_parts: self.layout_parts.clone(),
            read_slides: HashMap::new(),
            notes_master: None,
            numbers: HashMap::new(),
            dropped: false,
        };
        w.run()?;
        Ok(w.package.save()?)
    }
}

impl Writer<'_> {
    fn original(&self, id: SlideId) -> Option<&OrigSlide> {
        self.file.slides.iter().find(|s| s.id == id)
    }

    /// The slide as read from `part`.
    fn read_from(&self, part: &str) -> Option<&Slide> {
        match self.file.slides.iter().find(|s| s.part == part) {
            Some(o) => self.file.snapshot.slide(o.id),
            None => self.file.taken.slides.get(part).map(|t| &t.1),
        }
    }

    fn run(&mut self) -> Result<(), Error> {
        for o in &self.file.slides {
            self.read_slides.entry(o.part.clone()).or_insert(o.id);
        }
        for (part, (id, _)) in &self.file.taken.slides {
            self.read_slides.insert(part.clone(), *id);
        }
        self.name_layouts();
        // Links need every slide's part before the first slide is written.
        let mut parts: Vec<(SlideId, String, bool)> = Vec::new();
        let mut taken: Vec<String> = Vec::new();
        for &id in self.pres.slide_ids() {
            let (part, new) = match self.original(id) {
                Some(o) => (o.part.clone(), false),
                None => {
                    let part = unused_name_but(&self.package, "/ppt/slides/slide1.xml", &taken);
                    taken.push(part.clone());
                    (part, true)
                }
            };
            self.parts.insert(id, part.clone());
            parts.push((id, part, new));
        }
        for (id, part, new) in &parts {
            let slide = self.pres.slide(*id).expect("listed");
            let live = self.without_dead_links(slide);
            let slide = live.as_ref().unwrap_or(slide);
            if *new {
                self.new_slide_part(part, slide)?;
            } else if self.file.snapshot.slide(*id) != Some(slide) {
                self.write_slide(part, part, slide)?;
            }
        }
        for (id, m) in &self.pres.masters {
            let before = self.file.snapshot.masters.get(id);
            if let (Some(before), Some(part)) = (before, &m.source)
                && before.theme != m.theme
            {
                self.write_theme(part, &before.theme, &m.theme)?;
            }
        }
        self.write_sizes()?;
        self.write_pages()?;
        let deleted: Vec<&OrigSlide> = self
            .file
            .slides
            .iter()
            .filter(|o| self.pres.slide(o.id).is_none())
            .collect();
        let reordered = self.pres.slide_ids()
            != self
                .file
                .slides
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>()
                .as_slice();
        let sections_changed =
            self.file.sections.as_deref().unwrap_or(&[]) != section_list(self.pres).as_slice();
        let root_changed = self.file.snapshot.no_title_footers != self.pres.no_title_footers
            || self.file.snapshot.size != self.pres.size
            || self.file.snapshot.show.shows != self.pres.show.shows;
        let new_masters = self.taken_masters().next().is_some();
        let gone_masters = !self.gone_masters().is_empty();
        if reordered
            || sections_changed
            || root_changed
            || new_masters
            || gone_masters
            || self.notes_master.is_some()
        {
            self.write_presentation(&parts, &deleted)?;
        }
        self.write_comments(&parts)?;
        self.write_show()?;
        if !deleted.is_empty() || self.dropped {
            self.remove_unreachable()?;
        }
        if !self.file.taken.parts.is_empty() {
            let used = reachable(&self.package)?;
            let used: HashSet<String> = used.iter().map(|p| p.to_lowercase()).collect();
            for p in &self.file.taken.parts {
                if !used.contains(&p.to_lowercase()) {
                    self.package.remove_part(p);
                    self.package.remove_part(&rels_part_name(Some(p)));
                }
            }
        }
        Ok(())
    }

    /// The masters that came with slides of other files and are still there.
    fn taken_masters(&self) -> impl Iterator<Item = &TakenMaster> {
        self.file.taken.masters.iter().filter(|t| {
            let mut all = self.pres.masters.values();
            all.any(|m| m.source.as_deref() == Some(t.part.as_str()))
        })
    }

    /// The parts of the file's own masters that are not there any more.
    fn gone_masters(&self) -> Vec<String> {
        let gone = |part: &&str| {
            let is = |m: &Master| m.source.as_deref() == Some(*part);
            let came = self.file.taken.masters.iter().any(|t| t.part == **part);
            !came && !self.pres.masters.values().any(is)
        };
        let read = self.file.snapshot.masters.values();
        let parts = read.filter_map(|m| m.source.as_deref());
        parts.filter(gone).map(str::to_string).collect()
    }

    fn write_show(&mut self) -> Result<(), Error> {
        let (old, new) = (&self.file.snapshot.show, &self.pres.show);
        let same = ShowSettings {
            shows: new.shows.clone(),
            ..old.clone()
        };
        if same == *new {
            return Ok(());
        }
        let main = self.file.main_part.clone();
        let (part, text) = match show::settings_part(&self.package, &main) {
            Some(part) => {
                let text = part_text(&self.package, &part)?.to_string();
                (part, text)
            }
            None => {
                let part = unused_name(&self.package, "/ppt/presProps.xml");
                (part, show::EMPTY.to_string())
            }
        };
        let text = show::write_settings(&text, new)?;
        let known = self.package.content_type(&part).map(str::to_string);
        let ct = known.clone().unwrap_or(show::SETTINGS_CT.into());
        self.package.set_part(&part, &ct, text)?;
        if known.is_none() {
            self.relate(&main, &part, "presProps")?;
        }
        Ok(())
    }

    /// Lets the layouts and masters of the file follow the slides' size.
    fn write_sizes(&mut self) -> Result<(), Error> {
        if self.pres.rescales.is_empty() {
            return Ok(());
        }
        let read = &self.file.snapshot;
        let mut parts = Vec::new();
        for m in read.masters.values() {
            let Some(part) = &m.source else { continue };
            // Those of other files came in the size of that time.
            let mut taken = self.file.taken.masters.iter();
            let done = taken.find(|t| t.part == **part).map_or(0, |t| t.rescales);
            let layouts = m.layouts.iter().filter_map(|l| read.layouts.get(l));
            let layouts = layouts.filter_map(|l| l.source.clone());
            parts.extend(layouts.map(|l| (l, done)));
            parts.push((part.clone(), done));
        }
        for (part, done) in parts {
            let text = part_text(&self.package, &part)?;
            let new = self.pres.rescales.get(done..).unwrap_or_default();
            let new = resize::follow(text, new, &part)?;
            let ct = self.package.content_type(&part).unwrap_or_default();
            let ct = ct.to_string();
            self.package.set_part(&part, &ct, new)?;
        }
        Ok(())
    }

    fn write_comments(&mut self, parts: &[(SlideId, String, bool)]) -> Result<(), Error> {
        let slides: Vec<comments::Written> = parts
            .iter()
            .filter_map(|(id, part, new)| {
                let original = self.original(*id).filter(|_| !new);
                let number = self.numbers.get(id).copied();
                Some(comments::Written {
                    part,
                    number: number.or(original.map(|o| o.number)).unwrap_or(0),
                    slide: self.pres.slide(*id)?,
                    before: original.and_then(|_| self.file.snapshot.slide(*id)),
                })
            })
            .collect();
        comments::write(&mut self.package, &self.file.main_part, &slides)
    }

    /// Writes the colours and fonts that changed into a master's theme part.
    fn write_theme(&mut self, master: &str, old: &Theme, new: &Theme) -> Result<(), Error> {
        let rels = self.package.relationships(Some(master))?;
        let part = read::rel_of_type(&rels, master, "/theme").ok_or(Error::Missing("theme"))?;
        let text = part_text(&self.package, &part)?;
        let edited = read::patch_theme(text, &part, old, new)?;
        self.package.set_part(&part, notes::THEME_CT, edited)?;
        Ok(())
    }

    /// The slide without its links to slides that are gone, if it has any.
    fn without_dead_links(&self, slide: &Slide) -> Option<Slide> {
        let dead =
            |t: &LinkTarget| matches!(t, LinkTarget::Slide(id) if !self.parts.contains_key(id));
        let mut found = false;
        let mut out = slide.clone();
        let mut clear = |f: &mut CharFormat| {
            let gone = |l: &Link| LinkTarget::of_text(l).is_some_and(|t| dead(&t));
            if f.link.as_ref().is_some_and(gone) {
                f.link = None;
                found = true;
            }
        };
        let mut shape_found = false;
        for s in &mut out.shapes {
            s.visit_mut(&mut |s| {
                if s.link.as_ref().is_some_and(|l| dead(&l.target)) {
                    s.link = None;
                    shape_found = true;
                }
                let bodies: Vec<&mut TextBody> = match &mut s.kind {
                    ShapeKind::Auto(a) => a.text.iter_mut().collect(),
                    ShapeKind::Table(t) => t
                        .rows
                        .iter_mut()
                        .flat_map(|r| r.cells.iter_mut().map(|c| &mut c.text))
                        .collect(),
                    _ => Vec::new(),
                };
                for p in bodies.into_iter().flat_map(|b| &mut b.paragraphs) {
                    p.text.spans.iter_mut().for_each(|s| clear(&mut s.format));
                    clear(&mut p.end);
                }
            });
        }
        (found || shape_found).then_some(out)
    }

    /// A slide part for a slide not read from the file: a copy of its
    /// source's part when it has one, else a blank slide.
    fn new_slide_part(&mut self, part: &str, slide: &Slide) -> Result<(), Error> {
        let source = slide
            .source
            .as_deref()
            .filter(|s| self.file.package.part(s).is_some())
            .map(str::to_string);
        let layout_part = self.layout_part(slide.layout)?;
        match &source {
            Some(src) => {
                let text = part_text(&self.file.package, src)?.to_string();
                self.package.set_part(part, SLIDE_CT, text)?;
                self.copy_rels(src, part)?;
            }
            None => {
                self.package.set_part(part, SLIDE_CT, BLANK_SLIDE)?;
                self.package.add_relationship(
                    Some(part),
                    Relationship {
                        id: "rId1".into(),
                        rel_type: format!("{REL_BASE}slideLayout"),
                        target: relative(part, &layout_part),
                        external: false,
                    },
                )?;
            }
        }
        let base = source.unwrap_or_else(|| part.to_string());
        self.write_slide(part, &base, slide)
    }

    fn layout_part(&self, layout: LayoutId) -> Result<String, Error> {
        self.layout_parts
            .get(&layout)
            .cloned()
            .ok_or_else(|| Error::Model(format!("layout {layout:?} is not in the file")))
    }

    /// Gives `to` the relationships of `from`: shared targets stay shared,
    /// notes and charts and the like are copied with their own parts.
    fn copy_rels(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let rels = self.file.package.relationships(Some(from))?;
        for r in rels {
            // The copy gets its own comments.
            if comments::is_comments(&r.rel_type) {
                continue;
            }
            let mut r2 = r.clone();
            let target = (!r.external)
                .then(|| resolve_target(Some(from), &r.target).ok())
                .flatten()
                .filter(|t| self.file.package.part(t).is_some());
            if let Some(t) = target {
                if r.rel_type.ends_with("/notesSlide") {
                    let copy = unused_name(&self.package, &t);
                    self.copy_part(&t, &copy, Some((from, to)))?;
                    r2.target = relative(to, &copy);
                } else if !SHARED.iter().any(|s| r.rel_type.ends_with(s)) {
                    let copy = unused_name(&self.package, &t);
                    self.copy_part(&t, &copy, None)?;
                    r2.target = relative(to, &copy);
                } else {
                    // Slides taken together point to each other.
                    let other = self.file.taken.slides.get(&t);
                    let other = other.and_then(|(id, _)| self.parts.get(id));
                    r2.target = relative(to, other.unwrap_or(&t));
                }
            }
            self.package.add_relationship(Some(to), r2)?;
        }
        Ok(())
    }

    /// Copies a part and, deeply, the parts it owns. `back` redirects a
    /// relationship to the slide `back.0` towards `back.1`.
    fn copy_part(&mut self, from: &str, to: &str, back: Option<(&str, &str)>) -> Result<(), Error> {
        let bytes = self.file.package.part(from).unwrap_or_default().to_vec();
        let ct = self
            .file
            .package
            .content_type(from)
            .unwrap_or("application/octet-stream")
            .to_string();
        self.package.set_part(to, &ct, bytes)?;
        for r in self.file.package.relationships(Some(from))? {
            let mut r2 = r.clone();
            if !r.external
                && let Ok(t) = resolve_target(Some(from), &r.target)
            {
                if let Some((old, new)) = back
                    && t.eq_ignore_ascii_case(old)
                {
                    r2.target = relative(to, new);
                } else if self.file.package.part(&t).is_some()
                    && !SHARED.iter().any(|s| r.rel_type.ends_with(s))
                    && back.is_none()
                {
                    let copy = unused_name(&self.package, &t);
                    self.copy_part(&t, &copy, None)?;
                    r2.target = relative(to, &copy);
                } else {
                    r2.target = relative(to, &t);
                }
            }
            self.package.add_relationship(Some(to), r2)?;
        }
        Ok(())
    }

    /// Writes a slide into `part`, starting from the markup of `base` (in the
    /// original package when it is there, else as written so far).
    fn write_slide(&mut self, part: &str, base: &str, slide: &Slide) -> Result<(), Error> {
        let text = match self.file.package.part(base) {
            Some(_) => part_text(&self.file.package, base)?.to_string(),
            None => part_text(&self.package, part)?.to_string(),
        };
        let old = self.read_from(base).cloned();
        let src_rels = self.file.package.relationships(Some(base))?;
        let layout = self.pres.layouts.get(&slide.layout);
        let master = layout.and_then(|l| self.pres.masters.get(&l.master));
        let theme = master.map(|m| m.theme.clone()).unwrap_or_default();
        let map = layout
            .and_then(|l| l.color_map)
            .or(master.map(|m| m.color_map))
            .unwrap_or_default();
        let ctx = Ctx {
            theme: &theme,
            map,
            rels: &src_rels,
            part: base,
            slides: &self.read_slides,
        };
        let copy = part != base;
        let charts = charts::write(&mut self.package, part, old.as_ref(), slide, copy)?;
        let rels = RefCell::new(NewRels {
            existing: self.package.relationships(Some(part))?,
            added: Vec::new(),
        });
        let out = slide_xml(
            &text,
            part,
            base,
            old.as_ref(),
            slide,
            &ctx,
            &self.file.package,
            &rels,
            &self.parts,
            charts,
        )?;
        self.package.set_part(part, SLIDE_CT, out.as_str())?;
        for r in rels.into_inner().added {
            self.package.add_relationship(Some(part), r)?;
        }
        self.write_media(slide)?;
        self.drop_slide_links(part, &out)?;
        if old.as_ref().and_then(|o| o.notes.as_ref()) != slide.notes.as_ref() {
            self.write_notes(part, slide.notes.as_deref())?;
        }
        // The layout relationship follows the model.
        let layout_part = self.layout_part(slide.layout)?;
        let now = self.package.relationships(Some(part))?;
        if let Some(r) = now.iter().find(|r| r.rel_type.ends_with("/slideLayout"))
            && resolve_target(Some(part), &r.target).ok().as_deref() != Some(layout_part.as_str())
        {
            let mut r2 = r.clone();
            r2.target = relative(part, &layout_part);
            self.package.remove_relationship(Some(part), &r.id)?;
            self.package.add_relationship(Some(part), r2)?;
        }
        Ok(())
    }

    /// New pictures may bring new media.
    fn write_media(&mut self, slide: &Slide) -> Result<(), Error> {
        for key in slide.media() {
            if self.package.part(key).is_none()
                && let Some(m) = self.pres.media.get(key)
            {
                self.package
                    .set_part(key, &m.content_type, m.bytes.to_vec())?;
            }
        }
        Ok(())
    }

    /// Removes relationships to deleted slides that the markup no longer
    /// uses, so that the slides can go.
    fn drop_slide_links(&mut self, part: &str, markup: &str) -> Result<(), Error> {
        for r in self.package.relationships(Some(part))? {
            if r.external || !r.rel_type.ends_with("/slide") {
                continue;
            }
            let gone = resolve_target(Some(part), &r.target).is_ok_and(|t| {
                self.read_slides
                    .get(&t)
                    .is_some_and(|id| !self.parts.contains_key(id))
            });
            if gone && !markup.contains(&format!("\"{}\"", r.id)) {
                self.package.remove_relationship(Some(part), &r.id)?;
            }
        }
        Ok(())
    }

    /// Gives the slide in `part` these speaker notes.
    fn write_notes(&mut self, part: &str, new: Option<&str>) -> Result<(), Error> {
        let rels = self.package.relationships(Some(part))?;
        let page = rels
            .iter()
            .filter(|r| !r.external && r.rel_type.ends_with("/notesSlide"))
            .find_map(|r| {
                let t = resolve_target(Some(part), &r.target).ok()?;
                self.package.part(&t).is_some().then(|| (t, r.id.clone()))
            });
        match (page, new) {
            (None, None) => {}
            (Some((page, id)), None) => {
                self.package.remove_relationship(Some(part), &id)?;
                self.package.remove_part(&page);
                self.package.remove_part(&rels_part_name(Some(&page)));
                self.dropped = true;
            }
            (Some((page, _)), Some(t)) => {
                let out = notes::edit(part_text(&self.package, &page)?, &page, t)?;
                self.package.set_part(&page, notes::NOTES_CT, out)?;
            }
            (None, Some(t)) => {
                let master = self.notes_master_part()?;
                let page = unused_name(&self.package, "/ppt/notesSlides/notesSlide1.xml");
                self.package
                    .set_part(&page, notes::NOTES_CT, notes::page(t)?)?;
                self.relate(&page, &master, "notesMaster")?;
                self.relate(&page, part, "slide")?;
                self.relate(part, &page, "notesSlide")?;
            }
        }
        Ok(())
    }

    /// Adds a relationship from one part to another; returns its id.
    fn relate(&mut self, from: &str, to: &str, kind: &str) -> Result<String, Error> {
        let id = self.package.unused_relationship_id(Some(from))?;
        self.package.add_relationship(
            Some(from),
            Relationship {
                id: id.clone(),
                rel_type: format!("{REL_BASE}{kind}"),
                target: relative(from, to),
                external: false,
            },
        )?;
        Ok(id)
    }

    /// The presentation's notes master, made with the first master's theme
    /// when there is none.
    fn notes_master_part(&mut self) -> Result<String, Error> {
        let main = self.file.main_part.clone();
        let rels = self.package.relationships(Some(&main))?;
        if let Some(m) = read::rel_of_type(&rels, &main, "/notesMaster")
            && self.package.part(&m).is_some()
        {
            return Ok(m);
        }
        let slide_master = read::rel_of_type(&rels, &main, "/slideMaster")
            .ok_or(Error::Missing("slide master"))?;
        let theme = read::rel_of_type(
            &self.package.relationships(Some(&slide_master))?,
            &slide_master,
            "/theme",
        )
        .and_then(|t| self.package.part(&t).map(<[u8]>::to_vec))
        .ok_or(Error::Missing("theme"))?;
        let theme_part = unused_name(&self.package, "/ppt/theme/theme1.xml");
        self.package.set_part(&theme_part, notes::THEME_CT, theme)?;
        let master = unused_name(&self.package, "/ppt/notesMasters/notesMaster1.xml");
        self.package
            .set_part(&master, notes::MASTER_CT, notes::master(self.pres.size))?;
        self.relate(&master, &theme_part, "theme")?;
        self.notes_master = Some(self.relate(&main, &master, "notesMaster")?);
        Ok(master)
    }

    fn write_presentation(
        &mut self,
        parts: &[(SlideId, String, bool)],
        deleted: &[&OrigSlide],
    ) -> Result<(), Error> {
        let main = self.file.main_part.clone();
        let text = &self.file.xml;
        let root = xml::root(text, &main)?;
        let children = xml::children(text, &root, &main)?;
        for d in deleted {
            self.package.remove_relationship(Some(&main), &d.rel_id)?;
        }
        let mut next_number = self
            .file
            .slides
            .iter()
            .map(|s| s.number)
            .max()
            .unwrap_or(255)
            .max(255);
        let mut numbers: HashMap<SlideId, u32> = HashMap::new();
        let mut rels: HashMap<SlideId, String> = HashMap::new();
        let mut list = String::from("<p:sldIdLst>");
        let old_list = children.iter().find(|c| c.local == "sldIdLst");
        let old_items: Vec<Node> = old_list
            .map(|l| xml::children(text, l, "").unwrap_or_default())
            .unwrap_or_default();
        for (id, part, new) in parts {
            if *new {
                next_number += 1;
                let rid = self.package.unused_relationship_id(Some(&main))?;
                self.package.add_relationship(
                    Some(&main),
                    Relationship {
                        id: rid.clone(),
                        rel_type: format!("{REL_BASE}slide"),
                        target: relative(&main, part),
                        external: false,
                    },
                )?;
                numbers.insert(*id, next_number);
                rels.insert(*id, rid.clone());
                list.push_str(&format!(r#"<p:sldId id="{next_number}" r:id="{rid}"/>"#));
            } else {
                let o = self.original(*id).expect("an original slide");
                numbers.insert(*id, o.number);
                rels.insert(*id, o.rel_id.clone());
                let item = old_items
                    .iter()
                    .find(|n| r_id(text, n).as_deref() == Some(o.rel_id.as_str()));
                match item {
                    Some(n) => list.push_str(n.text(text)),
                    None => list.push_str(&format!(
                        r#"<p:sldId id="{}" r:id="{}"/>"#,
                        o.number, o.rel_id
                    )),
                }
            }
        }
        list.push_str("</p:sldIdLst>");
        let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        if self.file.snapshot.no_title_footers != self.pres.no_title_footers {
            let none = self.pres.no_title_footers;
            let tag = headers::write_no_title(root.tag(text), none, &main)?;
            edits.push((root.start..root.tag_end, tag));
        }
        if self.file.snapshot.size != self.pres.size {
            let tag = resize::size_tag(self.pres.size);
            match children.iter().find(|c| c.local == "sldSz") {
                Some(old) => edits.push((old.range(), tag)),
                None => {
                    let next = children.iter().find(|c| c.local == "notesSz");
                    let at = next.map_or(root.inner_end, |c| c.start);
                    edits.push((at..at, tag));
                }
            }
        }
        let taken: Vec<(String, u32)> = self
            .taken_masters()
            .map(|t| (t.part.clone(), t.number))
            .collect();
        if let Some(l) = children.iter().find(|c| c.local == "sldMasterIdLst") {
            let mut new = String::new();
            for (part, number) in taken {
                let id = self.relate(&main, &part, "slideMaster")?;
                new.push_str(&format!(r#"<p:sldMasterId id="{number}" r:id="{id}"/>"#));
            }
            if !new.is_empty() {
                edits.push((l.inner_end..l.inner_end, new));
            }
            let gone = self.gone_masters();
            let of_main = self.package.relationships(Some(&main))?;
            for item in xml::children(text, l, &main)? {
                let id = r_id(text, &item);
                let rel = of_main.iter().find(|r| Some(&r.id) == id.as_ref());
                let to = rel.and_then(|r| resolve_target(Some(&main), &r.target).ok());
                let is = |g: &String| to.as_ref().is_some_and(|t| t.eq_ignore_ascii_case(g));
                if let Some(rel) = rel.filter(|_| gone.iter().any(is)) {
                    self.package.remove_relationship(Some(&main), &rel.id)?;
                    self.dropped = true;
                    edits.push((item.range(), String::new()));
                }
            }
        }
        match old_list {
            Some(l) => edits.push((l.range(), list)),
            // Empty presentations have no list, and get none for notes.
            None if parts.is_empty() => {}
            None => {
                let after = children
                    .iter()
                    .find(|c| c.local == "notesMasterIdLst" || c.local == "handoutMasterIdLst")
                    .or_else(|| children.iter().find(|c| c.local == "sldMasterIdLst"));
                let at = after.map_or(root.tag_end, |c| c.end);
                edits.push((at..at, list));
            }
        }
        if let Some(id) = &self.notes_master {
            let list = format!(
                r#"<p:notesMasterIdLst><p:notesMasterId r:id="{id}"/></p:notesMasterIdLst>"#
            );
            let masters = children.iter().find(|c| c.local == "sldMasterIdLst");
            let at = masters.map_or(root.tag_end, |c| c.end);
            match children.iter().find(|c| c.local == "notesMasterIdLst") {
                Some(old) => edits.push((old.range(), list)),
                // Before a slide list that goes to the same place.
                None => edits.insert(0, (at..at, list)),
            }
        }
        // Custom shows lose deleted slides.
        let shows = &self.pres.show.shows;
        if !deleted.is_empty() || self.file.snapshot.show.shows != *shows {
            let new = show::shows_xml(shows, |id| rels.get(&id).cloned());
            // In the order of the format they come after these.
            let before = [
                "embeddedFontLst",
                "smartTags",
                "notesSz",
                "sldSz",
                "sldIdLst",
            ];
            match children.iter().find(|c| c.local == "custShowLst") {
                Some(old) => edits.push((old.range(), new)),
                None if new.is_empty() => {}
                None => {
                    let is = |c: &&Node| before.contains(&c.local.as_str());
                    let at = children.iter().rfind(is).map_or(root.inner_end, |c| c.end);
                    edits.push((at..at, new));
                }
            }
        }
        if let Some(e) = self.sections_edit(text, &root, &children, &numbers)? {
            edits.push(e);
        }
        self.numbers = numbers;
        let new = xml::splice(text, edits);
        let ct = self
            .package
            .content_type(&main)
            .unwrap_or(PRES_CT)
            .to_string();
        self.package.set_part(&main, &ct, new)?;
        Ok(())
    }

    /// The edit that makes the section list match the model.
    fn sections_edit(
        &self,
        text: &str,
        root: &Node,
        children: &[Node],
        numbers: &HashMap<SlideId, u32>,
    ) -> Result<Option<(std::ops::Range<usize>, String)>, Error> {
        let ext_lst = children.iter().find(|c| c.local == "extLst");
        let existing = ext_lst.and_then(|e| {
            xml::children(text, e, "")
                .ok()?
                .into_iter()
                .find(|x| xml::attr(text, x, "uri").as_deref() == Some(SECTIONS_URI))
        });
        let sections = self.pres.sections();
        if sections.is_empty() {
            return Ok(existing.map(|e| (e.range(), String::new())));
        }
        let mut s = format!(r#"<p:ext uri="{SECTIONS_URI}"><p14:sectionLst xmlns:p14="{P14}">"#);
        let ids = self.pres.slide_ids();
        for (section, range) in sections {
            s.push_str(&format!(
                r#"<p14:section name="{}" id="{}"><p14:sldIdLst>"#,
                xml::escape_attr(&section.name),
                xml::escape_attr(&section.id)
            ));
            for id in &ids[range] {
                s.push_str(&format!(r#"<p14:sldId id="{}"/>"#, numbers[id]));
            }
            s.push_str("</p14:sldIdLst></p14:section>");
        }
        s.push_str("</p14:sectionLst></p:ext>");
        Ok(Some(match (existing, ext_lst) {
            (Some(e), _) => (e.range(), s),
            (None, Some(l)) => (l.inner_end..l.inner_end, s),
            (None, None) => {
                let at = root.inner_end;
                (at..at, format!("<p:extLst>{s}</p:extLst>"))
            }
        }))
    }

    /// Removes parts that the original package reached and the new one no
    /// longer does, with their relationship parts.
    fn remove_unreachable(&mut self) -> Result<(), Error> {
        let before = reachable(&self.file.package)?;
        let after = reachable(&self.package)?;
        for p in before.difference(&after) {
            self.package.remove_part(p);
            self.package.remove_part(&rels_part_name(Some(p)));
        }
        Ok(())
    }
}

/// Every part reachable from the package's relationships, lower-cased.
fn reachable(package: &Package) -> Result<BTreeSet<String>, Error> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut stack: Vec<Option<String>> = vec![None];
    while let Some(source) = stack.pop() {
        for r in package.relationships(source.as_deref())? {
            if r.external {
                continue;
            }
            let Ok(t) = resolve_target(source.as_deref(), &r.target) else {
                continue;
            };
            if package.part(&t).is_none() {
                continue;
            }
            let key = t.to_lowercase();
            if seen.insert(key.clone()) {
                names.insert(key, t.clone());
                stack.push(Some(t));
            }
        }
    }
    Ok(seen
        .into_iter()
        .map(|k| names.remove(&k).unwrap_or(k))
        .collect())
}

fn section_list(pres: &Presentation) -> Vec<(String, String, usize)> {
    pres.sections()
        .into_iter()
        .map(|(s, r)| (s.name.clone(), s.id.clone(), r.len()))
        .collect()
}

/// The slide's markup: `text` (the part it starts from) changed where the
/// model differs from `old`.
#[allow(clippy::too_many_arguments)]
fn slide_xml(
    text: &str,
    part: &str,
    base: &str,
    old: Option<&Slide>,
    new: &Slide,
    ctx: &Ctx,
    original: &Package,
    rels: &RefCell<NewRels>,
    slide_parts: &HashMap<SlideId, String>,
    charts: HashMap<ShapeId, String>,
) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    // New markup uses the usual prefixes; a part that binds none of them
    // gets them on its root.
    let mut root_changes: Vec<(String, Option<String>)> = Vec::new();
    for (prefix, uri) in NAMESPACES {
        if !root.tag(text).contains(&format!("xmlns:{prefix}=")) {
            root_changes.push((format!("xmlns:{prefix}"), Some(uri.to_string())));
        }
    }
    if old.map(|o| o.hidden) != Some(new.hidden) {
        root_changes.push(("show".into(), new.hidden.then(|| "0".to_string())));
    }
    if !root_changes.is_empty() {
        let tag = xml::set_attrs(root.tag(text), &root_changes, part)?;
        edits.push((root.start..root.tag_end, tag));
    }
    let c_sld = children
        .iter()
        .find(|c| c.local == "cSld")
        .ok_or_else(|| Error::Xml(format!("{part} has no cSld")))?;
    let sld_kids = xml::children(text, c_sld, part)?;
    let old_bg = old.map_or((&Background::Inherit, None), |o| {
        (&o.background, o.background_detail.as_ref())
    });
    let new_detail = new.background_detail.as_ref();
    if old_bg != (&new.background, new_detail) {
        let bg = sld_kids.iter().find(|c| c.local == "bg");
        let mut media_id = |m: &str| rels.borrow_mut().media(part, m);
        let markup = match &new.background {
            Background::Other(_) if let Some(d) = new_detail => format!(
                "<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>",
                look::detail_xml(d, &mut media_id)?
            ),
            Background::Inherit => String::new(),
            Background::Solid(c) => format!(
                "<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>",
                props::fill_xml(&Fill::Solid(c.clone()))
            ),
            Background::Other(raw) => raw.to_string(),
        };
        match bg {
            Some(b) => edits.push((b.range(), markup)),
            None => edits.push((c_sld.tag_end..c_sld.tag_end, markup)),
        }
    }
    let old_transition = old.and_then(|o| o.transition.as_ref());
    if old_transition != new.transition.as_ref() {
        let node = look::transition_node(text, &children);
        let markup = match &new.transition {
            Some(t) => {
                let id = |m: &str| rels.borrow_mut().part(part, m, "audio");
                let sound = t.sound.as_ref().map(|s| look::sound_xml(s, id));
                look::transition_xml(t, &sound.unwrap_or_default())?
            }
            None => String::new(),
        };
        let at = children
            .iter()
            .find(|c| c.local == "clrMapOvr")
            .map_or(c_sld.end, |c| c.end);
        edits.push((node.map_or(at..at, |n| n.range()), markup));
    }
    let tree = sld_kids
        .iter()
        .find(|c| c.local == "spTree")
        .ok_or_else(|| Error::Xml(format!("{part} has no shape tree")))?;
    let nodes = shape_nodes(text, tree)?;
    let before_ids: HashSet<u32> = nodes
        .iter()
        .flat_map(|n| shapes::all_file_ids(n.text(text)))
        .collect();
    let tree_kids = xml::children(text, tree, part)?;
    let start = nodes.first().map(|n| n.start).unwrap_or_else(|| {
        tree_kids
            .iter()
            .rfind(|c| c.local == "nvGrpSpPr" || c.local == "grpSpPr")
            .map_or(tree.tag_end, |c| c.end)
    });
    let end = nodes.last().map_or(start, |n| n.end);

    // Old shapes as read from their markup, to see what changed.
    let media_of = |rid: &str| read::media_key(ctx.rels, base, rid, original);
    let mut writer = ShapeWriter {
        ctx,
        media_of: &media_of,
        rels,
        part,
        slide_parts,
        charts,
        next_id: 1,
        used: HashSet::new(),
        before: before_ids,
        ids: HashMap::new(),
    };
    writer.next_id = writer.before.iter().copied().max().unwrap_or(1).max(1);
    for s in &new.shapes {
        s.visit(&mut |s| {
            let id = s.origin.as_deref().and_then(shapes::file_id);
            writer.next_id = writer.next_id.max(id.unwrap_or(1));
        });
    }
    let mut region = String::new();
    for s in &new.shapes {
        region.push_str(&writer.write(s)?);
    }
    let old_region = &text[start..end];
    if region != old_region {
        edits.push((start..end, region));
    }
    // Animation steps and build entries of shapes that are gone.
    let gone: HashSet<u32> = writer.before.difference(&writer.used).copied().collect();
    let node = children.iter().find(|c| c.local == "timing");
    let old_timing = node.map(|n| n.text(text));
    let mut timing = match old_timing {
        Some(t) if !gone.is_empty() => prune_timing(t, &gone)?,
        Some(t) => t.to_string(),
        None => String::new(),
    };
    let ids: HashMap<u32, ShapeId> = writer.ids.iter().map(|(s, t)| (t.id, *s)).collect();
    let animations: Vec<_> = new
        .animations
        .iter()
        .filter_map(|a| Some((a, *writer.ids.get(&a.shape)?)))
        .collect();
    let now = anim::read(&timing, &ids);
    if !now.iter().eq(animations.iter().map(|a| a.0)) {
        timing = anim::write(
            Some(&timing).filter(|t| !t.is_empty()).map(|t| t.as_str()),
            &animations,
            &writer.ids.iter().map(|(s, t)| (*s, t.id)).collect(),
        )?;
    }
    let mut playing = Vec::new();
    for s in &new.shapes {
        s.visit(&mut |s| {
            if let (Some(clip), Some(to)) = (s.clip(), writer.ids.get(&s.id)) {
                playing.push((to.id, clip));
            }
        });
    }
    if !playing.is_empty() || !gone.is_empty() {
        timing = clips::write_timing(timing, &playing, &gone)?;
    }
    if timing != old_timing.unwrap_or("") {
        let after = children
            .iter()
            .rfind(|c| matches!(c.local.as_str(), "cSld" | "clrMapOvr"))
            .map_or(c_sld.end, |c| c.end);
        let after = look::transition_node(text, &children).map_or(after, |n| n.end);
        edits.push((node.map_or(after..after, |n| n.range()), timing));
    }
    Ok(xml::splice(text, edits))
}

/// Writes a slide's shapes, giving each its own `cNvPr` id: that of its
/// markup when no shape before it has taken it.
struct ShapeWriter<'a> {
    ctx: &'a Ctx<'a>,
    media_of: shapes::MediaOf<'a>,
    rels: &'a RefCell<NewRels>,
    part: &'a str,
    slide_parts: &'a HashMap<SlideId, String>,
    /// The relationships of charts that got a new part.
    charts: HashMap<ShapeId, String>,
    next_id: u32,
    used: HashSet<u32>,
    /// The ids in the slide as it was.
    before: HashSet<u32>,
    /// The shapes written, as animations name them.
    ids: HashMap<ShapeId, anim::Target>,
}

impl ShapeWriter<'_> {
    fn claim(&mut self, id: Option<u32>) -> u32 {
        if let Some(id) = id
            && self.used.insert(id)
        {
            return id;
        }
        loop {
            // Ids past the end start over in the gaps.
            self.next_id = self.next_id.checked_add(1).unwrap_or(2);
            let id = self.next_id;
            if !self.before.contains(&id) && self.used.insert(id) {
                return id;
            }
        }
    }

    fn write(&mut self, s: &Shape) -> Result<String, Error> {
        // The shape as read from its markup, to see what changed.
        let old = s
            .origin
            .as_deref()
            .map(|o| shapes::read_shape(o, s.id, self.ctx, self.media_of));
        let id = self.claim(s.origin.as_deref().and_then(shapes::file_id));
        let text = matches!(s.kind, ShapeKind::Auto(_));
        self.ids.insert(s.id, anim::Target { id, text, group: 0 });
        let mut inside = Vec::new();
        for x in s.group.iter().flat_map(|g| &g.shapes) {
            inside.push(self.write(x)?);
        }
        let (rels, part) = (self.rels, self.part);
        let mut link_id = |t: &LinkTarget| match t {
            LinkTarget::Url(url) => Some(rels.borrow_mut().link(url)),
            LinkTarget::File(path) => Some(rels.borrow_mut().link(&actions::target_of(path))),
            LinkTarget::Slide(id) => {
                let to = self.slide_parts.get(id)?;
                Some(rels.borrow_mut().part(part, to, "slide"))
            }
            _ => None,
        };
        let mut media_id = |m: &str| rels.borrow_mut().media(part, m);
        let mut out = ShapeOut {
            text: TextOut {
                ctx: self.ctx,
                link_id: &mut link_id,
            },
            media_id: &mut media_id,
            clip_ids: &mut |clip| Some(rels.borrow_mut().clip(part, clip)),
            file_id: id,
        };
        let mut markup = shapes::write_shape(old.as_ref(), s, &inside, &mut out)?;
        if shapes::file_id(&markup).is_some_and(|x| x != id) {
            markup = shapes::set_file_id(&markup, id)?;
        }
        if let Some(id) = self.charts.get(&s.id) {
            markup = charts::set_id(&markup, id)?;
        }
        if s.group.is_none() && s.is_opaque() {
            self.used.extend(shapes::all_file_ids(&markup));
        }
        Ok(markup)
    }
}

/// `p:timing` without the steps that animate the shapes in `gone`. Empty
/// groups left behind go too, and an empty timing goes whole.
fn prune_timing(element: &str, gone: &HashSet<u32>) -> Result<String, Error> {
    let tree = xml::Tree::parse(element, 0..element.len(), "")?;
    let targets = |i: usize| -> bool {
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            let node = &tree.nodes[n];
            if node.local == "spTgt"
                && let Some(id) = props::u32v(xml::attr(element, node, "spid").as_deref())
                && gone.contains(&id)
            {
                return true;
            }
            stack.extend(node.children.iter().copied());
        }
        false
    };
    let mut removed: HashSet<usize> = HashSet::new();
    // Effects: the `p:par` nodes holding a preset effect.
    for (i, n) in tree.nodes.iter().enumerate() {
        let is_effect = n.local == "par"
            && n.children.iter().any(|c| {
                let c = &tree.nodes[*c];
                c.local == "cTn" && xml::attr(element, c, "presetClass").is_some()
            });
        let is_build = n.local == "bldP"
            || n.local == "bldGraphic"
            || n.local == "bldOleChart"
            || n.local == "bldDgm";
        // One played by a click on a shape goes with that shape.
        let trigger = (n.local == "seq")
            .then(|| anim::trigger_node(&tree, i))
            .flatten();
        if (is_effect && targets(i))
            || trigger.is_some_and(targets)
            || (is_build
                && props::u32v(xml::attr(element, n, "spid").as_deref())
                    .is_some_and(|id| gone.contains(&id)))
        {
            removed.insert(i);
        }
    }
    // Groups left empty: a `p:par` whose child time nodes are all removed.
    loop {
        let mut more = false;
        for (i, n) in tree.nodes.iter().enumerate() {
            if removed.contains(&i) || !matches!(n.local.as_str(), "par" | "seq") {
                continue;
            }
            let Some(ctn) = n.children.iter().find(|c| tree.nodes[**c].local == "cTn") else {
                continue;
            };
            let Some(list) = tree.nodes[*ctn]
                .children
                .iter()
                .find(|c| tree.nodes[**c].local == "childTnLst")
            else {
                continue;
            };
            let kids = &tree.nodes[*list].children;
            let is_root_or_seq =
                xml::attr(element, &tree.nodes[*ctn], "nodeType").is_some_and(|t| t == "tmRoot");
            if !is_root_or_seq && !kids.is_empty() && kids.iter().all(|k| removed.contains(k)) {
                removed.insert(i);
                more = true;
            }
        }
        if !more {
            break;
        }
    }
    // Every sequence emptied: drop the timing.
    let all_empty = tree.nodes.iter().any(|n| {
        n.local == "cTn"
            && xml::attr(element, n, "nodeType").as_deref() == Some("tmRoot")
            && n.children.iter().any(|c| {
                let l = &tree.nodes[*c];
                l.local == "childTnLst" && l.children.iter().all(|k| removed.contains(k))
            })
    });
    if all_empty {
        return Ok(String::new());
    }
    let mut edits = Vec::new();
    for i in &removed {
        // Only outermost removals.
        let inside = removed.iter().any(|j| {
            j != i
                && tree.nodes[*j].start <= tree.nodes[*i].start
                && tree.nodes[*i].end <= tree.nodes[*j].end
        });
        if !inside {
            edits.push((tree.nodes[*i].range(), String::new()));
        }
    }
    for n in tree.nodes.iter().filter(|n| n.local == "bldLst") {
        if !n.children.is_empty() && n.children.iter().all(|k| removed.contains(k)) {
            edits.retain(|(r, _)| !(n.start <= r.start && r.end <= n.end));
            edits.push((n.range(), String::new()));
        }
    }
    Ok(xml::splice(element, edits))
}
