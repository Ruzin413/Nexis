//! Saves a presentation by patching the package it was read from.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use ed_model::slides::*;
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::props::{self, Ctx};
use crate::read::{self, part_text, r_id, shape_nodes};
use crate::shapes::{self, ShapeOut};
use crate::text::TextOut;
use crate::xml::{self, Node};
use crate::{Error, OrigSlide, PptxFile, REL_BASE};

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
fn unused_name(package: &Package, like: &str) -> String {
    let (dir, file) = like.rsplit_once('/').unwrap_or(("", like));
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut n = 1;
    loop {
        let name = format!("{dir}/{stem}{n}.{ext}");
        if package.part(&name).is_none() {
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
        let target = relative(part, media);
        if let Some(id) = self.find(|r| {
            !r.external
                && r.rel_type.ends_with("/image")
                && resolve_target(Some(part), &r.target)
                    .is_ok_and(|t| t.eq_ignore_ascii_case(media))
        }) {
            return id;
        }
        let id = self.id();
        self.added.push(Relationship {
            id: id.clone(),
            rel_type: format!("{REL_BASE}image"),
            target,
            external: false,
        });
        id
    }
}

struct Writer<'a> {
    file: &'a PptxFile,
    pres: &'a Presentation,
    package: Package,
}

impl PptxFile {
    /// Writes `pres` back into the file it was read from.
    pub fn save(&self, pres: &Presentation) -> Result<Vec<u8>, Error> {
        let mut w = Writer {
            file: self,
            pres,
            package: self.package.clone(),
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
        let o = self.file.slides.iter().find(|s| s.part == part)?;
        self.file.snapshot.slide(o.id)
    }

    fn run(&mut self) -> Result<(), Error> {
        let mut parts: Vec<(SlideId, String, bool)> = Vec::new();
        for &id in self.pres.slide_ids() {
            let slide = self.pres.slide(id).expect("listed");
            match self.original(id) {
                Some(o) => {
                    let part = o.part.clone();
                    if self.file.snapshot.slide(id) != Some(slide) {
                        self.write_slide(&part, &part, slide)?;
                    }
                    parts.push((id, part, false));
                }
                None => {
                    let part = unused_name(&self.package, "/ppt/slides/slide1.xml");
                    self.new_slide_part(&part, slide)?;
                    parts.push((id, part, true));
                }
            }
        }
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
        if reordered || sections_changed {
            self.write_presentation(&parts, &deleted)?;
        }
        if !deleted.is_empty() {
            self.remove_unreachable()?;
        }
        Ok(())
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
        self.file
            .layout_parts
            .get(&layout)
            .cloned()
            .ok_or_else(|| Error::Model(format!("layout {layout:?} is not in the file")))
    }

    /// Gives `to` the relationships of `from`: shared targets stay shared,
    /// notes and charts and the like are copied with their own parts.
    fn copy_rels(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let rels = self.file.package.relationships(Some(from))?;
        for r in rels {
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
                    r2.target = relative(to, &t);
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
        };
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
        )?;
        self.package.set_part(part, SLIDE_CT, out)?;
        for r in rels.into_inner().added {
            self.package.add_relationship(Some(part), r)?;
        }
        // New pictures may bring new media.
        for s in &slide.shapes {
            if let ShapeKind::Picture(p) = &s.kind
                && self.package.part(&p.media).is_none()
                && let Some(m) = self.pres.media.get(&p.media)
            {
                self.package
                    .set_part(&p.media, &m.content_type, m.bytes.to_vec())?;
            }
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
                list.push_str(&format!(r#"<p:sldId id="{next_number}" r:id="{rid}"/>"#));
            } else {
                let o = self.original(*id).expect("an original slide");
                numbers.insert(*id, o.number);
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
        match old_list {
            Some(l) => edits.push((l.range(), list)),
            None => {
                let after = children
                    .iter()
                    .find(|c| c.local == "notesMasterIdLst" || c.local == "handoutMasterIdLst")
                    .or_else(|| children.iter().find(|c| c.local == "sldMasterIdLst"));
                let at = after.map_or(root.tag_end, |c| c.end);
                edits.push((at..at, list));
            }
        }
        // Custom shows lose deleted slides.
        if let Some(shows) = children.iter().find(|c| c.local == "custShowLst") {
            let gone: HashSet<&str> = deleted.iter().map(|d| d.rel_id.as_str()).collect();
            let tree = xml::Tree::parse(text, shows.range(), &main)?;
            for n in &tree.nodes {
                if n.local == "sld" && r_id(text, n).is_some_and(|r| gone.contains(r.as_str())) {
                    edits.push((n.range(), String::new()));
                }
            }
        }
        if let Some(e) = self.sections_edit(text, &root, &children, &numbers)? {
            edits.push(e);
        }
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
    let old_bg = old.map_or(&Background::Inherit, |o| &o.background);
    if *old_bg != new.background {
        let bg = sld_kids.iter().find(|c| c.local == "bg");
        let markup = match &new.background {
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
    let tree = sld_kids
        .iter()
        .find(|c| c.local == "spTree")
        .ok_or_else(|| Error::Xml(format!("{part} has no shape tree")))?;
    let nodes = shape_nodes(text, tree)?;
    let before_ids: HashSet<u32> = nodes
        .iter()
        .filter_map(|n| shapes::file_id(n.text(text)))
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
    let mut used: HashSet<u32> = HashSet::new();
    let mut next_id = new
        .shapes
        .iter()
        .filter_map(|s| s.origin.as_deref().and_then(shapes::file_id))
        .chain(before_ids.iter().copied())
        .max()
        .unwrap_or(1)
        .max(1);
    let mut region = String::new();
    for s in &new.shapes {
        let old_shape = s
            .origin
            .as_deref()
            .map(|o| shapes::read_shape(o, s.id, ctx, &media_of));
        let mut link_id = |url: &str| rels.borrow_mut().link(url);
        let mut media_id = |m: &str| rels.borrow_mut().media(part, m);
        let mut out = ShapeOut {
            text: TextOut {
                ctx,
                link_id: &mut link_id,
            },
            media_id: &mut media_id,
            file_id: next_id + 1,
        };
        let mut markup = shapes::write_shape(old_shape.as_ref(), s, &mut out)?;
        match shapes::file_id(&markup) {
            Some(id) if used.insert(id) => next_id = next_id.max(id),
            _ => {
                next_id += 1;
                while used.contains(&next_id) || before_ids.contains(&next_id) {
                    next_id += 1;
                }
                markup = shapes::set_file_id(&markup, next_id)?;
                used.insert(next_id);
            }
        }
        region.push_str(&markup);
    }
    let old_region = &text[start..end];
    if region != old_region {
        edits.push((start..end, region));
    }
    // Animation steps and build entries of shapes that are gone.
    let gone: HashSet<u32> = before_ids.difference(&used).copied().collect();
    if !gone.is_empty()
        && let Some(timing) = children.iter().find(|c| c.local == "timing")
    {
        edits.push((timing.range(), prune_timing(timing.text(text), &gone)?));
    }
    Ok(xml::splice(text, edits))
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
        if (is_effect && targets(i))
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
            if removed.contains(&i) || n.local != "par" {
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
    // The main sequence emptied: drop the timing.
    let main_empty = tree.nodes.iter().any(|n| {
        n.local == "cTn"
            && xml::attr(element, n, "nodeType").as_deref() == Some("mainSeq")
            && n.children.iter().any(|c| {
                let l = &tree.nodes[*c];
                l.local == "childTnLst" && l.children.iter().all(|k| removed.contains(k))
            })
    });
    if main_empty {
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
