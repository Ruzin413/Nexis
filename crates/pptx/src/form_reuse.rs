//! Slides taken from another presentation. Their parts are copied into the
//! package kept for saving, so that what the model does not hold comes too;
//! a slide then is written like the copy of a slide of the file itself.

use std::collections::{BTreeMap, HashMap, HashSet};

use ed_model::doc::Media;
use ed_model::history::Document;
use ed_model::slide_ops::{LayoutPage, MasterPages, SlideOp};
use ed_model::slides::{
    Layout, LayoutId, MasterId, Presentation, Slide, SlideId, renewed_comments,
};
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::read::{self, part_text};
use crate::write::{listed_ids, relative, unused_name_but};
use crate::{Error, PptxFile, comments, xml};

/// What a file holds of slides taken from others.
#[derive(Clone, Debug, Default)]
pub(crate) struct Taken {
    /// The slides as they were read, by the part they were put in.
    pub slides: HashMap<String, (SlideId, Slide)>,
    /// The masters, with the number each has in the presentation and how
    /// often the slides had been given another size before.
    pub masters: Vec<TakenMaster>,
    /// All parts, to be left out when nothing uses them.
    pub parts: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct TakenMaster {
    pub part: String,
    pub number: u32,
    pub rescales: usize,
}

/// Slides ready to go into a presentation.
pub struct Reused {
    /// Saves the presentation from now on.
    pub file: PptxFile,
    /// The masters and layouts they bring.
    pub pages: Option<MasterPages>,
    pub slides: Vec<(SlideId, Slide)>,
    /// Pictures and sounds the presentation does not have yet.
    pub media: BTreeMap<String, Media>,
}

fn model(e: impl std::fmt::Display) -> Error {
    Error::Model(e.to_string())
}

/// The slides with these places in a file, and nothing else, as large as
/// `size` says.
fn only(from: &[u8], which: &[usize], pres: &Presentation) -> Result<PptxFile, Error> {
    let (mut theirs, file) = crate::open(from)?;
    let ids = theirs.slide_ids().to_vec();
    for (i, id) in ids.into_iter().enumerate() {
        if !which.contains(&i) {
            theirs.apply(&SlideOp::DeleteSlide { id }).map_err(model)?;
        }
    }
    if theirs.size != pres.size {
        let op = theirs.resize_op(pres.size, false).map_err(model)?;
        theirs.apply(&op).map_err(model)?;
    }
    Ok(crate::open(&file.save(&theirs)?)?.1)
}

struct Copier<'a> {
    from: &'a Package,
    to: &'a mut Package,
    /// The names of the parts copied, by their names in `from`.
    names: HashMap<String, String>,
    taken: Vec<String>,
    /// Names the presentation has given to media not saved yet.
    media: &'a BTreeMap<String, Media>,
}

impl Copier<'_> {
    /// Copies a part with all it needs, once, and returns its new name.
    fn part(&mut self, from: &str) -> Result<String, Error> {
        let key = from.to_lowercase();
        if let Some(name) = self.names.get(&key) {
            return Ok(name.clone());
        }
        let bytes = self.from.part(from).unwrap_or_default();
        let kind = self.from.content_type(from);
        let kind = kind.unwrap_or("application/octet-stream");
        let rels = self.from.relationships(Some(from))?;
        if key.starts_with("/ppt/media/") && rels.is_empty() {
            let mut own = self.to.part_names().into_iter();
            let same = own.find(|n| {
                n.to_lowercase().starts_with("/ppt/media/") && self.to.part(n) == Some(bytes)
            });
            if let Some(same) = same.map(str::to_string) {
                self.names.insert(key, same.clone());
                return Ok(same);
            }
        }
        let mut avoid = Vec::new();
        let name = loop {
            let name = unused_name_but(self.to, from, &avoid);
            if !self.media.contains_key(&name) {
                break name;
            }
            avoid.push(name);
        };
        self.to.set_part(&name, kind, bytes)?;
        self.names.insert(key, name.clone());
        self.taken.push(name.clone());
        for r in rels {
            // The model holds notes and comments.
            if comments::is_comments(&r.rel_type) || r.rel_type.ends_with("/notesSlide") {
                continue;
            }
            let target = if r.external {
                r.target.clone()
            } else {
                let there = resolve_target(Some(from), &r.target).ok();
                match there.filter(|t| self.from.part(t).is_some()) {
                    Some(t) => relative(&name, &self.part(&t)?),
                    // What programs write for a part that is missing.
                    None => "NULL".to_string(),
                }
            };
            let to = Relationship { target, ..r };
            self.to.add_relationship(Some(&name), to)?;
        }
        Ok(name)
    }
}

/// The markup of a master whose layouts have the numbers from `next` on.
fn renumbered(text: &str, part: &str, next: &mut u32) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let mut edits = Vec::new();
    if let Some(list) = children.iter().find(|c| c.local == "sldLayoutIdLst") {
        for l in xml::children(text, list, part)? {
            *next = next
                .checked_add(1)
                .ok_or(Error::Missing("room for a layout"))?;
            let id = ("id".to_string(), Some(next.to_string()));
            let tag = xml::set_attrs(l.tag(text), &[id], part)?;
            edits.push((l.start..l.tag_end, tag));
        }
    }
    Ok(xml::splice(text, edits))
}

impl PptxFile {
    /// Takes slides out of the file `from`, by their places in it. They keep
    /// their own design, which comes as another master, or get that of the
    /// slide `after`, which they are to follow.
    pub fn reuse(
        &self,
        pres: &Presentation,
        from: &[u8],
        which: &[usize],
        keep_design: bool,
        after: Option<SlideId>,
    ) -> Result<Reused, Error> {
        let theirs = only(from, which, pres)?;
        let mut file = self.clone();
        let mut copier = Copier {
            from: &theirs.package,
            to: &mut file.package,
            names: HashMap::new(),
            taken: Vec::new(),
            media: &pres.media,
        };
        let mut work = pres.without_slides();
        let mut parts = Vec::new();
        for s in &theirs.slides {
            parts.push((work.new_slide_id(), copier.part(&s.part)?));
        }
        let taken = copier.taken;
        let (layouts, masters) = read::read_more(&file.package, &mut work, &parts)?;
        let mut slides = Vec::new();
        for ((id, part), o) in parts.iter().zip(&theirs.slides) {
            let mut slide = work.slide(*id).cloned().ok_or(Error::Missing("slide"))?;
            let known = file.taken.slides.entry(part.clone());
            known.or_insert((*id, slide.clone()));
            if let Some(their) = theirs.snapshot.slide(o.id) {
                slide.notes = their.notes.clone();
                slide.comments = renewed_comments(&their.comments);
            }
            slides.push((*id, slide));
        }

        // The master to follow: that of the slide before, else the first.
        let near = after.and_then(|id| pres.layouts.get(&pres.slide(id)?.layout));
        let master = near.map(|l| l.master);
        let master = master.or_else(|| pres.masters.keys().next().copied());
        let mut pages = None;
        match master.filter(|_| !keep_design) {
            Some(master) => {
                for (id, slide) in &mut slides {
                    let own: Layout = work
                        .layouts
                        .get(&slide.layout)
                        .cloned()
                        .ok_or(Error::Missing("layout"))?;
                    let to = pres
                        .layout_like(&own, master)
                        .ok_or(Error::Missing("layout"))?;
                    work.move_to_layout(*id, to).map_err(model)?;
                    let moved = work.slide(*id).ok_or(Error::Missing("slide"))?;
                    slide.layout = to;
                    slide.shapes = moved.shapes.clone();
                }
                // Their masters stay behind.
                let any = self.layout_parts.values().next();
                let any = any.ok_or(Error::Missing("layout"))?.clone();
                for (_, part) in &parts {
                    for r in file.package.relationships(Some(part))? {
                        if r.rel_type.ends_with("/slideLayout") {
                            file.package.remove_relationship(Some(part), &r.id)?;
                            let target = relative(part, &any);
                            let to = Relationship { target, ..r };
                            file.package.add_relationship(Some(part), to)?;
                        }
                    }
                }
                let used = reached(&file.package, parts.iter().map(|p| p.1.as_str()))?;
                for part in taken {
                    if used.contains(&part.to_lowercase()) {
                        file.taken.parts.push(part);
                    } else {
                        file.package.remove_part(&part);
                        file.package.remove_part(&rels_part_name(Some(&part)));
                    }
                }
            }
            None => {
                file.taken.parts.extend(taken);
                let mut new = MasterPages::default();
                let mut last = file.last_number()?;
                for (part, id) in masters {
                    last = last
                        .checked_add(1)
                        .ok_or(Error::Missing("room for a master"))?;
                    file.taken.masters.push(TakenMaster {
                        part: part.clone(),
                        number: last,
                        rescales: pres.rescales.len(),
                    });
                    let text = renumbered(part_text(&file.package, &part)?, &part, &mut last)?;
                    let kind = file.package.content_type(&part).unwrap_or_default();
                    let kind = kind.to_string();
                    file.package.set_part(&part, &kind, text)?;
                    if let Some(m) = work.masters.get(&id) {
                        file.snapshot.masters.insert(id, m.clone());
                        new.added.push((id, m.clone()));
                    }
                }
                for (part, id) in layouts {
                    let Some(layout) = work.layouts.get(&id).cloned() else {
                        continue;
                    };
                    let background = work.layout_backgrounds.get(&id).cloned();
                    if let Some(d) = &background {
                        file.snapshot.layout_backgrounds.insert(id, d.clone());
                    }
                    file.snapshot.layouts.insert(id, layout.clone());
                    file.layout_parts.insert(id, part);
                    let page = LayoutPage { layout, background };
                    new.layouts.push((id, Some(page)));
                }
                pages = Some(new);
            }
        }
        let mut media = std::mem::take(&mut work.media);
        let used: HashSet<&str> = slides.iter().flat_map(|(_, s)| s.media()).collect();
        media.retain(|k, _| {
            !pres.media.contains_key(k) && (pages.is_some() || used.contains(k.as_str()))
        });
        Ok(Reused {
            file,
            pages,
            slides,
            media,
        })
    }

    /// The highest number a master or layout has.
    fn last_number(&self) -> Result<u32, Error> {
        let mut last = crate::write::FIRST_ID;
        let main = listed_ids(&self.xml, "sldMasterIdLst", &self.main_part)?;
        last = main.into_iter().fold(last, u32::max);
        for m in &self.taken.masters {
            last = last.max(m.number);
        }
        for part in self
            .snapshot
            .masters
            .values()
            .filter_map(|m| m.source.as_deref())
        {
            let text = part_text(&self.package, part)?;
            let own = listed_ids(text, "sldLayoutIdLst", part)?;
            last = own.into_iter().fold(last, u32::max);
        }
        Ok(last)
    }
}

/// All parts that these need, themselves too, in small letters.
fn reached<'a>(
    package: &Package,
    from: impl Iterator<Item = &'a str>,
) -> Result<HashSet<String>, Error> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = from.map(str::to_string).collect();
    while let Some(part) = stack.pop() {
        if !seen.insert(part.to_lowercase()) {
            continue;
        }
        for r in package.relationships(Some(&part))? {
            if !r.external
                && let Ok(t) = resolve_target(Some(&part), &r.target)
                && package.part(&t).is_some()
            {
                stack.push(t);
            }
        }
    }
    Ok(seen)
}

/// The masters and layouts read with slides, by their parts.
pub(crate) type NewPages = (Vec<(String, LayoutId)>, Vec<(String, MasterId)>);

#[cfg(test)]
#[path = "form_reuse_tests.rs"]
mod tests;
