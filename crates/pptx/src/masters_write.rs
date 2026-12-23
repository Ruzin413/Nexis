//! Writes changed layouts and masters, new layouts, and the list of layouts
//! a master has.

use super::*;

const LAYOUT_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const MASTER_CT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const LEVELS: [&str; 9] = [
    "lvl1pPr", "lvl2pPr", "lvl3pPr", "lvl4pPr", "lvl5pPr", "lvl6pPr", "lvl7pPr", "lvl8pPr",
    "lvl9pPr",
];
/// The smallest id a layout may have.
pub(crate) const FIRST_ID: u32 = 2_147_483_648;

/// What a layout or a master shares with a slide.
fn layout_page(id: LayoutId, l: &Layout, pres: &Presentation) -> Slide {
    let mut s = Slide::new(id);
    s.background = l.background.clone();
    s.background_detail = pres.layout_backgrounds.get(&id).cloned();
    s.shapes = l.shapes.clone();
    s
}

fn master_page(m: &Master) -> Slide {
    let mut s = Slide::new(LayoutId(0));
    s.background = m.background.clone();
    s.background_detail = m.background_detail.clone();
    s.shapes = m.shapes.clone();
    s
}

fn blank_layout() -> String {
    BLANK_SLIDE
        .replacen("<p:sld ", r#"<p:sldLayout preserve="1" userDrawn="1" "#, 1)
        .replacen("</p:sld>", "</p:sldLayout>", 1)
}

/// The markup with this name on its `cSld`, and on its root these
/// attributes.
fn named(
    text: &str,
    name: &str,
    root_attrs: &[(String, Option<String>)],
    part: &str,
) -> Result<String, Error> {
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let mut edits = Vec::new();
    if !root_attrs.is_empty() {
        let tag = xml::set_attrs(root.tag(text), root_attrs, part)?;
        edits.push((root.start..root.tag_end, tag));
    }
    if let Some(c) = children.iter().find(|c| c.local == "cSld") {
        let value = (!name.is_empty()).then(|| name.to_string());
        let tag = xml::set_attrs(c.tag(text), &[("name".into(), value)], part)?;
        edits.push((c.start..c.tag_end, tag));
    }
    Ok(xml::splice(text, edits))
}

/// The master's markup with other styles for its text.
fn styled(text: &str, old: &Master, new: &Master, ctx: &Ctx, part: &str) -> Result<String, Error> {
    let all = [
        ("titleStyle", &old.title_style, &new.title_style),
        ("bodyStyle", &old.body_style, &new.body_style),
        ("otherStyle", &old.other_style, &new.other_style),
    ];
    if all.iter().all(|(_, old, new)| old == new) {
        return Ok(text.to_string());
    }
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let node = children.iter().find(|c| c.local == "txStyles");
    let had = match node {
        Some(n) => xml::children(text, n, part)?,
        None => Vec::new(),
    };
    let mut out = String::from("<p:txStyles>");
    for (name, old, new) in all {
        let before = had.iter().find(|c| c.local == name).map(|n| n.text(text));
        let empty = format!("<p:{name}></p:{name}>");
        if old == new {
            out.push_str(before.unwrap_or(&empty));
            continue;
        }
        let list = props::write_list_style(new, ctx)?;
        let levels = list
            .strip_prefix("<a:lstStyle>")
            .and_then(|l| l.strip_suffix("</a:lstStyle>"))
            .unwrap_or_default();
        let mut order = vec!["defPPr"];
        order.extend(LEVELS);
        let element = before.unwrap_or(&empty);
        out.push_str(&props::set_children(element, &LEVELS, levels, &order)?);
    }
    out.push_str("</p:txStyles>");
    let at = match node {
        Some(n) => n.range(),
        None => {
            let next = children.iter().find(|c| c.local == "extLst");
            let at = next.map_or(root.inner_end, |c| c.start);
            at..at
        }
    };
    Ok(xml::splice(text, vec![(at, out)]))
}

/// The ids of the masters or layouts that the markup lists.
pub(crate) fn listed_ids(text: &str, list: &str, part: &str) -> Result<Vec<u32>, Error> {
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let Some(l) = children.iter().find(|c| c.local == list) else {
        return Ok(Vec::new());
    };
    let items = xml::children(text, l, part)?;
    let id = |n: &Node| xml::attr(text, n, "id")?.parse().ok();
    Ok(items.iter().filter_map(id).collect())
}

impl Writer<'_> {
    /// Gives new layouts the names of their parts, for the slides that use
    /// them.
    pub(super) fn name_layouts(&mut self) {
        let mut taken = Vec::new();
        for id in self.pres.layouts.keys() {
            if !self.layout_parts.contains_key(id) {
                let like = "/ppt/slideLayouts/slideLayout1.xml";
                let part = unused_name_but(&self.package, like, &taken);
                taken.push(part.clone());
                self.layout_parts.insert(*id, part);
            }
        }
    }

    pub(super) fn write_pages(&mut self) -> Result<(), Error> {
        let read = &self.file.snapshot;
        if read.masters == self.pres.masters
            && read.layouts == self.pres.layouts
            && read.layout_backgrounds == self.pres.layout_backgrounds
        {
            return Ok(());
        }
        let pres = self.pres;
        for (id, m) in &pres.masters {
            let (Some(old), Some(part)) = (read.masters.get(id), m.source.as_deref()) else {
                return Err(Error::Model(format!("master {id:?} is not in the file")));
            };
            for l in &m.layouts {
                self.write_layout(*l, m, part)?;
            }
            let (before, now) = (master_page(old), master_page(m));
            if before != now {
                self.write_page((part, part, MASTER_CT), Some(&before), now, (m, None))?;
            }
            let rels = self.package.relationships(Some(part))?;
            let ctx = Ctx {
                theme: &m.theme,
                map: m.color_map,
                rels: &rels,
                part,
                slides: &self.read_slides,
            };
            let text = part_text(&self.package, part)?;
            let new = styled(text, old, m, &ctx, part)?;
            if new != text {
                self.package.set_part(part, MASTER_CT, new)?;
            }
            if old.layouts != m.layouts {
                self.write_layout_list(part, old, m)?;
            }
        }
        Ok(())
    }

    fn write_layout(&mut self, id: LayoutId, m: &Master, master: &str) -> Result<(), Error> {
        let (read, pres) = (&self.file.snapshot, self.pres);
        let l = pres.layouts.get(&id).ok_or(Error::Missing("layout"))?;
        let part = self.layout_part(id)?;
        let old = read.layouts.get(&id);
        let now = layout_page(id, l, pres);
        let (base, before) = match old {
            Some(old) => {
                let before = layout_page(id, old, read);
                let same = old.name == l.name
                    && old.kind == l.kind
                    && old.show_master_shapes == l.show_master_shapes;
                if before == now && same {
                    return Ok(());
                }
                (part.clone(), Some(before))
            }
            None => {
                let like = l.source.as_deref();
                let like = like.filter(|s| self.file.package.part(s).is_some());
                match like {
                    Some(base) => {
                        // As it was read: the layout it is a copy of may have
                        // changed since.
                        let text = part_text(&self.file.package, base)?.to_string();
                        self.package.set_part(&part, LAYOUT_CT, text)?;
                        self.copy_rels(base, &part)?;
                        let same = read
                            .layouts
                            .iter()
                            .find(|(_, x)| x.source.as_deref() == Some(base));
                        let before = same.map(|(id, x)| layout_page(*id, x, read));
                        (base.to_string(), before)
                    }
                    None => {
                        self.package.set_part(&part, LAYOUT_CT, blank_layout())?;
                        self.relate(&part, master, "slideMaster")?;
                        (part.clone(), None)
                    }
                }
            }
        };
        if before.as_ref() != Some(&now) {
            let map = l.color_map;
            self.write_page((&part, &base, LAYOUT_CT), before.as_ref(), now, (m, map))?;
        }
        let hides = (!l.show_master_shapes).then(|| "0".to_string());
        let own = [
            ("type".to_string(), l.kind.clone()),
            ("showMasterSp".to_string(), hides),
        ];
        let new = named(part_text(&self.package, &part)?, &l.name, &own, &part)?;
        self.package.set_part(&part, LAYOUT_CT, new)?;
        Ok(())
    }

    /// Writes what a page shares with slides. `to` is the part, the one it
    /// starts from, and the type of both.
    fn write_page(
        &mut self,
        (part, base, content_type): (&str, &str, &str),
        old: Option<&Slide>,
        mut page: Slide,
        (master, map): (&Master, Option<ColorMap>),
    ) -> Result<(), Error> {
        // As it is by now: it may have followed another slide size.
        let text = part_text(&self.package, part)?.to_string();
        let src_rels = self.file.package.relationships(Some(base))?;
        let ctx = Ctx {
            theme: &master.theme,
            map: map.unwrap_or(master.color_map),
            rels: &src_rels,
            part: base,
            slides: &self.read_slides,
        };
        // The model does not hold the animations of a page. They stay.
        let root = xml::root(&text, part)?;
        let children = xml::children(&text, &root, part)?;
        if let Some(timing) = children.iter().find(|c| c.local == "timing") {
            let mut ids = HashMap::new();
            for s in &page.shapes {
                s.visit(&mut |s| {
                    if let Some(id) = s.origin.as_deref().and_then(shapes::file_id) {
                        ids.entry(id).or_insert(s.id);
                    }
                });
            }
            page.animations = anim::read(timing.text(&text), &ids);
        }
        let charts = charts::write(&mut self.package, part, old, &page, part != base)?;
        let rels = RefCell::new(NewRels {
            existing: self.package.relationships(Some(part))?,
            added: Vec::new(),
        });
        let out = slide_xml(
            &text,
            part,
            base,
            old,
            &page,
            &ctx,
            &self.file.package,
            &rels,
            &self.parts,
            charts,
        )?;
        self.package.set_part(part, content_type, out.as_str())?;
        for r in rels.into_inner().added {
            self.package.add_relationship(Some(part), r)?;
        }
        self.write_media(&page)?;
        self.drop_slide_links(part, &out)
    }

    /// Lists the layouts of a master in their order.
    fn write_layout_list(&mut self, part: &str, old: &Master, new: &Master) -> Result<(), Error> {
        let main = part_text(&self.package, &self.file.main_part)?;
        let taken = self.file.taken.masters.iter().map(|m| m.number);
        let mut last = taken.fold(FIRST_ID, u32::max);
        for id in listed_ids(main, "sldMasterIdLst", &self.file.main_part)? {
            last = last.max(id);
        }
        for m in self.pres.masters.values() {
            if let Some(p) = m.source.as_deref() {
                for id in listed_ids(part_text(&self.package, p)?, "sldLayoutIdLst", p)? {
                    last = last.max(id);
                }
            }
        }
        let text = part_text(&self.package, part)?.to_string();
        let root = xml::root(&text, part)?;
        let children = xml::children(&text, &root, part)?;
        let node = children.iter().find(|c| c.local == "sldLayoutIdLst");
        let items = match node {
            Some(n) => xml::children(&text, n, part)?,
            None => Vec::new(),
        };
        let rels = self.package.relationships(Some(part))?;
        let rel_of = |to: &str| {
            rels.iter().find(|r| {
                r.rel_type.ends_with("/slideLayout")
                    && resolve_target(Some(part), &r.target)
                        .is_ok_and(|t| t.eq_ignore_ascii_case(to))
            })
        };
        let mut list = String::from("<p:sldLayoutIdLst>");
        for l in &new.layouts {
            let to = self.layout_part(*l)?;
            let rid = match rel_of(&to) {
                Some(r) => r.id.clone(),
                None => self.relate(part, &to, "slideLayout")?,
            };
            let item = items
                .iter()
                .find(|n| r_id(&text, n).as_deref() == Some(rid.as_str()));
            match item {
                Some(n) => list.push_str(n.text(&text)),
                None => {
                    last = last
                        .checked_add(1)
                        .ok_or(Error::Missing("room for a layout"))?;
                    list.push_str(&format!(r#"<p:sldLayoutId id="{last}" r:id="{rid}"/>"#));
                }
            }
        }
        list.push_str("</p:sldLayoutIdLst>");
        for l in old.layouts.iter().filter(|l| !new.layouts.contains(l)) {
            let gone = self.layout_part(*l)?;
            if let Some(r) = rel_of(&gone) {
                self.package.remove_relationship(Some(part), &r.id)?;
                self.dropped = true;
            }
        }
        let at = match node {
            Some(n) => n.range(),
            None => {
                let before = children.iter().find(|c| c.local == "clrMap");
                let at = before.map_or(root.tag_end, |c| c.end);
                at..at
            }
        };
        let out = xml::splice(&text, vec![(at, list)]);
        self.package.set_part(part, MASTER_CT, out)?;
        Ok(())
    }
}
