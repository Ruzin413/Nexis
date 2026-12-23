//! Reads a package into the model: the presentation part, masters with
//! their themes, layouts, slides and their notes.

use std::collections::HashMap;
use std::sync::Arc;

use ed_model::doc::{Media, Theme, ThemeColor, ThemeFonts};
use ed_model::slides::*;
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::{self, Ctx, attrs, emu, parts, u32v};
use crate::shapes;
use crate::xml::{self, Node};
use crate::{
    Error, OrigSlide, PptxFile, anim, charts, clips, comments, headers, look, notes, show,
};

pub(crate) fn part_text<'a>(package: &'a Package, part: &str) -> Result<&'a str, Error> {
    let bytes = package
        .part(part)
        .ok_or_else(|| Error::Xml(format!("{part} is missing")))?;
    xml::utf8(bytes, part)
}

fn child<'a>(children: &'a [Node], local: &str) -> Option<&'a Node> {
    children.iter().find(|c| c.local == local)
}

fn kids(element: &str, node: &Node) -> Vec<Node> {
    xml::children(element, node, "").unwrap_or_default()
}

/// The target part of the relationship with this id.
pub(crate) fn rel_target(rels: &[Relationship], source: &str, id: &str) -> Option<String> {
    let r = rels.iter().find(|r| r.id == id && !r.external)?;
    resolve_target(Some(source), &r.target).ok()
}

/// The target part of the first relationship of a type.
pub(crate) fn rel_of_type(rels: &[Relationship], source: &str, suffix: &str) -> Option<String> {
    let r = rels
        .iter()
        .find(|r| !r.external && r.rel_type.ends_with(suffix))?;
    resolve_target(Some(source), &r.target).ok()
}

const THEME_SLOTS: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// The edit that gives the element another `name`, the only thing its tag
/// says.
fn renamed(text: &str, n: &xml::Node, to: &str) -> Option<(std::ops::Range<usize>, String)> {
    let start = n.range().start;
    let tag = &text[start..start + text[start..].find('>')?];
    let from = tag.find(" name=\"")? + " name=\"".len();
    let long = tag[from..].find('"')?;
    let at = start + from;
    Some((at..at + long, xml::escape_attr(to).to_string()))
}

/// Theme markup with the colours, the fonts and their names that differ
/// between `old` and `new` changed.
pub(crate) fn patch_theme(
    text: &str,
    part: &str,
    old: &Theme,
    new: &Theme,
) -> Result<String, Error> {
    let tree = xml::Tree::parse(text, 0..text.len(), part)?;
    let mut edits = Vec::new();
    let find = |name: &str| tree.nodes.iter().position(|n| n.local == name);
    if let Some(scheme) = find("clrScheme") {
        if old.color_name != new.color_name {
            edits.extend(renamed(text, &tree.nodes[scheme], &new.color_name));
        }
        for c in tree.children(scheme) {
            let Some(slot) = THEME_SLOTS.iter().position(|s| *s == c.local) else {
                continue;
            };
            if old.colors[slot] != new.colors[slot]
                && let Some(&inner) = c.children.first()
            {
                let color = format!(r#"<a:srgbClr val="{:06X}"/>"#, new.colors[slot]);
                edits.push((tree.nodes[inner].range(), color));
            }
        }
    }
    if let Some(fonts) = find("fontScheme") {
        if old.font_name != new.font_name {
            edits.extend(renamed(text, &tree.nodes[fonts], &new.font_name));
        }
        for (name, a, b) in [
            ("majorFont", &old.major, &new.major),
            ("minorFont", &old.minor, &new.minor),
        ] {
            let Some(group) = tree.nodes[fonts]
                .children
                .iter()
                .copied()
                .find(|c| tree.nodes[*c].local == name)
            else {
                continue;
            };
            let faces = [
                ("latin", &a.latin, &b.latin),
                ("ea", &a.east_asia, &b.east_asia),
                ("cs", &a.cs, &b.cs),
            ];
            for (local, a, b) in faces {
                if a != b
                    && let Some(n) = tree.children(group).find(|n| n.local == local)
                {
                    let face = xml::escape_attr(b);
                    edits.push((n.range(), format!(r#"<a:{local} typeface="{face}"/>"#)));
                }
            }
        }
    }
    Ok(xml::splice(text, edits))
}

pub(crate) fn read_theme(text: &str) -> Theme {
    let mut theme = Theme::default();
    let Ok(tree) = xml::Tree::parse(text, 0..text.len(), "") else {
        return theme;
    };
    if let Some(scheme) = tree.nodes.iter().position(|n| n.local == "clrScheme") {
        theme.color_name = xml::attr(text, &tree.nodes[scheme], "name").unwrap_or_default();
        for c in tree.children(scheme) {
            let Some(slot) = THEME_SLOTS.iter().position(|s| *s == c.local) else {
                continue;
            };
            let Some(&inner) = c.children.first() else {
                continue;
            };
            let n = &tree.nodes[inner];
            let value = match n.local.as_str() {
                "srgbClr" => xml::attr(text, n, "val"),
                "sysClr" => xml::attr(text, n, "lastClr"),
                _ => None,
            };
            if let Some(v) = value.and_then(|v| u32::from_str_radix(&v, 16).ok()) {
                theme.colors[slot] = v & 0xFF_FFFF;
            }
        }
    }
    if let Some(fonts) = tree.nodes.iter().position(|n| n.local == "fontScheme") {
        theme.font_name = xml::attr(text, &tree.nodes[fonts], "name").unwrap_or_default();
        for (name, major) in [("majorFont", true), ("minorFont", false)] {
            let Some(group) = tree.nodes[fonts]
                .children
                .iter()
                .copied()
                .find(|c| tree.nodes[*c].local == name)
            else {
                continue;
            };
            let mut f = ThemeFonts::default();
            for c in tree.children(group) {
                let face = xml::attr(text, c, "typeface").unwrap_or_default();
                match c.local.as_str() {
                    "latin" => f.latin = face,
                    "ea" => f.east_asia = face,
                    "cs" => f.cs = face,
                    "font" => {
                        if let Some(script) = xml::attr(text, c, "script") {
                            f.scripts.insert(script, face);
                        }
                    }
                    _ => {}
                }
            }
            if major {
                theme.major = f;
            } else {
                theme.minor = f;
            }
        }
    }
    crate::form_theme::read(text, &tree, &mut theme);
    theme
}

pub(crate) fn read_color_map(element: &str) -> Option<ColorMap> {
    let (root, _) = parts(element).ok()?;
    let a = attrs(element, &root);
    let get = |k: &str, d: ThemeColor| xml::get(&a, k).and_then(props::scheme_color).unwrap_or(d);
    let d = ColorMap::default();
    Some(ColorMap {
        background1: get("bg1", d.background1),
        text1: get("tx1", d.text1),
        background2: get("bg2", d.background2),
        text2: get("tx2", d.text2),
    })
}

/// `p:clrMapOvr`: `None` keeps the master's mapping.
fn read_color_override(element: &str) -> Option<ColorMap> {
    let (_, children) = parts(element).ok()?;
    let o = child(&children, "overrideClrMapping")?;
    read_color_map(o.text(element))
}

/// What a background that is not one colour holds.
fn background_detail(element: &str, ctx: &Ctx, media_of: shapes::MediaOf) -> Option<FillDetail> {
    let (_, children) = parts(element).ok()?;
    let pr = child(&children, "bgPr")?.text(element);
    let (_, fills) = parts(pr).ok()?;
    let fill = fills
        .iter()
        .find(|c| props::FILLS.contains(&c.local.as_str()))?;
    look::read_detail(fill.text(pr), ctx, media_of)
}

pub(crate) fn read_background(element: &str, ctx: &Ctx) -> Background {
    let Ok((_, children)) = parts(element) else {
        return Background::Inherit;
    };
    if let Some(pr) = child(&children, "bgPr") {
        let t = pr.text(element);
        if let Ok((_, k)) = parts(t)
            && let Some(Fill::Solid(c)) = props::fill_of(t, &k, ctx)
        {
            return Background::Solid(c);
        }
    }
    Background::Other(Arc::from(element))
}

/// What a slide-like part (slide, layout, master) holds.
pub(crate) struct SlideParts {
    pub background: Background,
    pub background_detail: Option<FillDetail>,
    pub shapes: Vec<Shape>,
    pub color_map: Option<ColorMap>,
    pub name: String,
    pub transition: Option<Transition>,
    pub animations: Vec<Animation>,
}

/// Reads `p:cSld` and the colour map override of a slide-like part.
pub(crate) fn read_slide_like(
    text: &str,
    ctx: &Ctx,
    part: &str,
    package: &Package,
    pres: &mut Presentation,
) -> Result<SlideParts, Error> {
    let root = xml::root(text, part)?;
    let children = xml::children(text, &root, part)?;
    let mut out = SlideParts {
        background: Background::Inherit,
        background_detail: None,
        shapes: Vec::new(),
        color_map: None,
        name: String::new(),
        transition: look::transition_node(text, &children)
            .and_then(|n| look::read_transition(n.text(text))),
        animations: Vec::new(),
    };
    let media_of = |rid: &str| media_key(ctx.rels, part, rid, package);
    if let (Some(t), Some(n)) = (&mut out.transition, look::transition_node(text, &children)) {
        t.sound = look::read_sound(n.text(text), &media_of);
    }
    if let Some(c) = child(&children, "clrMapOvr") {
        out.color_map = read_color_override(c.text(text));
    }
    let Some(c_sld) = child(&children, "cSld") else {
        return Ok(out);
    };
    out.name = xml::attr(text, c_sld, "name").unwrap_or_default();
    for c in kids(text, c_sld) {
        match c.local.as_str() {
            "bg" => {
                out.background = read_background(c.text(text), ctx);
                if matches!(out.background, Background::Other(_)) {
                    out.background_detail = background_detail(c.text(text), ctx, &media_of);
                }
            }
            "spTree" => {
                for s in shape_nodes(text, &c)? {
                    let mut shape = shapes::read_shape(s.text(text), ShapeId(0), ctx, &media_of);
                    shape.visit_mut(&mut |s| {
                        let target = shapes::chart_id(s)
                            .and_then(|rid| rel_target(ctx.rels, part, &rid))
                            .filter(|t| package.part(t).is_some());
                        if let Some(t) = target {
                            s.chart = package.part(&t).map(|b| ChartPart(Arc::from(b)));
                            s.chart_data = charts::data(package, &t);
                        }
                    });
                    pres.renew_shape_ids(&mut shape);
                    out.shapes.push(shape);
                }
            }
            _ => {}
        }
    }
    if let Some(timing) = child(&children, "timing") {
        let mut ids = HashMap::new();
        for s in &out.shapes {
            s.visit(&mut |s| {
                if let Some(id) = s.origin.as_deref().and_then(shapes::file_id) {
                    ids.entry(id).or_insert(s.id);
                }
            });
        }
        out.animations = anim::read(timing.text(text), &ids);
        let players = clips::read_timing(timing.text(text), &ids);
        for s in out.shapes.iter_mut().filter(|_| !players.is_empty()) {
            s.visit_mut(&mut |s| {
                if let ShapeKind::Picture(p) = &mut s.kind
                    && let Some(clip) = &mut p.clip
                    && let Some(how) = players.get(&s.id)
                {
                    *clip = Arc::new(clips::played(clip, how));
                }
            });
        }
    }
    let background = out.background_detail.as_ref().and_then(FillDetail::media);
    let sound = out.transition.as_ref().and_then(|t| t.sound.as_ref());
    let sound = sound.and_then(TransitionSound::media);
    let shapes = out.shapes.iter().flat_map(Shape::media);
    for key in shapes.chain(background).chain(sound) {
        if !pres.media.contains_key(key)
            && let Some(bytes) = package.part(key)
        {
            let content_type = package
                .content_type(key)
                .unwrap_or("application/octet-stream")
                .to_string();
            pres.media.insert(
                key.to_string(),
                Media {
                    content_type,
                    bytes: Arc::from(bytes),
                },
            );
        }
    }
    Ok(out)
}

/// The media key (part name) a picture relationship points to, if the part
/// exists.
pub(crate) fn media_key(
    rels: &[Relationship],
    part: &str,
    rid: &str,
    package: &Package,
) -> Option<String> {
    let target = rel_target(rels, part, rid)?;
    package.part(&target).map(|_| target)
}

/// The shape elements of a shape tree, without its own properties.
pub(crate) fn shape_nodes(text: &str, tree: &Node) -> Result<Vec<Node>, Error> {
    Ok(xml::children(text, tree, "")?
        .into_iter()
        .filter(|n| !matches!(n.local.as_str(), "nvGrpSpPr" | "grpSpPr" | "extLst"))
        .collect())
}

struct Reader<'a> {
    package: &'a Package,
    pres: Presentation,
    layouts: HashMap<String, LayoutId>,
    masters: HashMap<String, MasterId>,
    /// The slides to be read, by part.
    slides: HashMap<String, SlideId>,
}

impl Reader<'_> {
    fn master(&mut self, part: &str) -> Result<MasterId, Error> {
        if let Some(id) = self.masters.get(part) {
            return Ok(*id);
        }
        let text = part_text(self.package, part)?;
        let rels = self.package.relationships(Some(part))?;
        let theme = match rel_of_type(&rels, part, "/theme") {
            Some(t) => read_theme(part_text(self.package, &t)?),
            None => Theme::default(),
        };
        let root = xml::root(text, part)?;
        let children = xml::children(text, &root, part)?;
        let map = child(&children, "clrMap")
            .and_then(|c| read_color_map(c.text(text)))
            .unwrap_or_default();
        let ctx = Ctx {
            theme: &theme,
            map,
            rels: &rels,
            part,
            slides: &self.slides,
        };
        let sp = read_slide_like(text, &ctx, part, self.package, &mut self.pres)?;
        let mut master = Master::new(theme.clone());
        master.name = sp.name;
        master.background = sp.background;
        master.background_detail = sp.background_detail;
        master.shapes = sp.shapes;
        master.color_map = map;
        master.source = Some(Arc::from(part));
        if let Some(styles) = child(&children, "txStyles") {
            for s in kids(text, styles) {
                let style = props::read_list_style(s.text(text), &ctx);
                match s.local.as_str() {
                    "titleStyle" => master.title_style = style,
                    "bodyStyle" => master.body_style = style,
                    "otherStyle" => master.other_style = style,
                    _ => {}
                }
            }
        }
        let id = self.pres.add_master(master);
        self.masters.insert(part.to_string(), id);
        if let Some(list) = child(&children, "sldLayoutIdLst") {
            for l in kids(text, list) {
                let Some(rid) = r_id(text, &l) else {
                    continue;
                };
                if let Some(target) = rel_target(&rels, part, &rid)
                    && self.package.part(&target).is_some()
                {
                    self.layout(&target)?;
                }
            }
        }
        Ok(id)
    }

    fn layout(&mut self, part: &str) -> Result<LayoutId, Error> {
        if let Some(id) = self.layouts.get(part) {
            return Ok(*id);
        }
        let text = part_text(self.package, part)?;
        let rels = self.package.relationships(Some(part))?;
        let master_part = rel_of_type(&rels, part, "/slideMaster")
            .ok_or_else(|| Error::Xml(format!("{part} has no master")))?;
        let master = self.master(&master_part)?;
        if let Some(id) = self.layouts.get(part) {
            return Ok(*id);
        }
        let m = &self.pres.masters[&master];
        let theme = m.theme.clone();
        let root = xml::root(text, part)?;
        let ctx = Ctx {
            theme: &theme,
            map: m.color_map,
            rels: &rels,
            part,
            slides: &self.slides,
        };
        let sp = read_slide_like(text, &ctx, part, self.package, &mut self.pres)?;
        let tag = root.tag(text);
        let a = xml::tag_attrs(tag, part)?;
        let layout = Layout {
            name: sp.name,
            kind: xml::get(&a, "type").map(str::to_string),
            master,
            background: sp.background,
            shapes: sp.shapes,
            show_master_shapes: props::toggle(xml::get(&a, "showMasterSp")).unwrap_or(true),
            color_map: sp.color_map,
            source: Some(Arc::from(part)),
        };
        let id = self
            .pres
            .add_layout(layout)
            .map_err(|e| Error::Model(e.to_string()))?;
        if let Some(d) = sp.background_detail {
            self.pres.layout_backgrounds.insert(id, d);
        }
        self.layouts.insert(part.to_string(), id);
        Ok(id)
    }

    fn slide(&mut self, part: &str) -> Result<Slide, Error> {
        let text = part_text(self.package, part)?;
        let rels = self.package.relationships(Some(part))?;
        let layout_part = rel_of_type(&rels, part, "/slideLayout")
            .ok_or_else(|| Error::Xml(format!("{part} has no layout")))?;
        let layout = self.layout(&layout_part)?;
        let master = &self.pres.masters[&self.pres.layouts[&layout].master];
        let theme = master.theme.clone();
        let map = self.pres.layouts[&layout]
            .color_map
            .unwrap_or(master.color_map);
        let root = xml::root(text, part)?;
        let a = xml::tag_attrs(root.tag(text), part)?;
        let ctx = Ctx {
            theme: &theme,
            map,
            rels: &rels,
            part,
            slides: &self.slides,
        };
        let sp = read_slide_like(text, &ctx, part, self.package, &mut self.pres)?;
        let notes = match rel_of_type(&rels, part, "/notesSlide") {
            Some(n) if self.package.part(&n).is_some() => {
                Some(notes::read(part_text(self.package, &n)?, &n)?)
            }
            _ => None,
        };
        Ok(Slide {
            layout,
            background: sp.background,
            background_detail: sp.background_detail,
            shapes: sp.shapes,
            transition: sp.transition,
            animations: sp.animations,
            hidden: props::toggle(xml::get(&a, "show")) == Some(false),
            notes,
            comments: Vec::new(),
            color_map: sp.color_map,
            source: Some(Arc::from(part)),
        })
    }
}

/// The relationship id attribute (`r:id`) of an element.
pub(crate) fn r_id(text: &str, node: &Node) -> Option<String> {
    attrs(text, node)
        .into_iter()
        .find(|(k, _)| k.ends_with(":id"))
        .map(|(_, v)| v)
}

pub(crate) fn read_package(
    package: Package,
    main_part: String,
) -> Result<(Presentation, PptxFile), Error> {
    let text = part_text(&package, &main_part)?.to_string();
    let rels = package.relationships(Some(&main_part))?;
    let root = xml::root(&text, &main_part)?;
    let children = xml::children(&text, &root, &main_part)?;
    let mut reader = Reader {
        package: &package,
        pres: Presentation::default(),
        layouts: HashMap::new(),
        masters: HashMap::new(),
        slides: HashMap::new(),
    };
    reader.pres.no_title_footers = headers::read_no_title(&text, &root);
    if let Some(sz) = child(&children, "sldSz") {
        let a = attrs(&text, sz);
        let size = SlideSize {
            width: emu(xml::get(&a, "cx")).unwrap_or(SlideSize::WIDESCREEN.width),
            height: emu(xml::get(&a, "cy")).unwrap_or(SlideSize::WIDESCREEN.height),
        };
        reader.pres.size = size;
    }
    // Links name slides, so the slides get their ids before anything is read.
    let mut slides = Vec::new();
    if let Some(list) = child(&children, "sldIdLst") {
        for s in kids(&text, list) {
            let Some(rid) = r_id(&text, &s) else { continue };
            let Some(target) = rel_target(&rels, &main_part, &rid) else {
                continue;
            };
            if package.part(&target).is_none() {
                continue;
            }
            let id = reader.pres.new_slide_id();
            reader.slides.entry(target.clone()).or_insert(id);
            slides.push(OrigSlide {
                id,
                part: target,
                number: u32v(xml::attr(&text, &s, "id").as_deref()).unwrap_or(0),
                rel_id: rid,
            });
        }
    }
    if let Some(list) = child(&children, "sldMasterIdLst") {
        for m in kids(&text, list) {
            if let Some(target) = r_id(&text, &m).and_then(|id| rel_target(&rels, &main_part, &id))
                && package.part(&target).is_some()
            {
                reader.master(&target)?;
            }
        }
    }
    let first_theme = reader
        .pres
        .masters
        .values()
        .next()
        .map(|m| m.theme.clone())
        .unwrap_or_default();
    if let Some(d) = child(&children, "defaultTextStyle") {
        let ctx = Ctx {
            theme: &first_theme,
            map: ColorMap::default(),
            rels: &rels,
            part: &main_part,
            slides: &HashMap::new(),
        };
        reader.pres.default_text = props::read_list_style(d.text(&text), &ctx);
    }
    for s in &slides {
        let slide = reader.slide(&s.part)?;
        reader
            .pres
            .push_slide_as(s.id, slide)
            .map_err(|e| Error::Model(e.to_string()))?;
    }
    comments::read_all(&package, &main_part, &mut reader.pres, &slides);
    let sections = read_sections(&text, &children, &slides);
    if let Some(s) = &sections {
        reader.pres.set_sections(s.clone());
    }
    if let Some(list) = children.iter().find(|c| c.local == "custShowLst") {
        let by_rel = slides.iter().map(|s| (s.rel_id.as_str(), s.id)).collect();
        reader.pres.show.shows = show::read_shows(&text, list, &by_rel);
    }
    if let Some(part) = show::settings_part(&package, &main_part)
        && let Some(bytes) = package.part(&part)
        && let Ok(text) = xml::utf8(bytes, &part)
    {
        show::read_settings(text, &mut reader.pres.show);
    }
    let styles = rels
        .iter()
        .find(|r| !r.external && r.rel_type.ends_with("/tableStyles"));
    if let Some(part) = styles.and_then(|r| resolve_target(Some(&main_part), &r.target).ok())
        && let Ok(text) = part_text(&package, &part)
        && let Ok(styles) = crate::form_table::read(text, &part)
    {
        reader.pres.table_styles = styles;
    }
    let layout_parts = reader
        .layouts
        .iter()
        .map(|(p, id)| (*id, p.clone()))
        .collect();
    let pres = reader.pres;
    let file = PptxFile {
        snapshot: pres.clone(),
        main_part,
        xml: text,
        slides,
        layout_parts,
        sections,
        package,
        taken: Default::default(),
    };
    Ok((pres, file))
}

/// Reads more slides of a package into a presentation that has none, with the
/// masters and layouts they bring.
pub(crate) fn read_more(
    package: &Package,
    pres: &mut Presentation,
    slides: &[(SlideId, String)],
) -> Result<crate::form_reuse::NewPages, Error> {
    let mut reader = Reader {
        package,
        pres: std::mem::take(pres),
        layouts: HashMap::new(),
        masters: HashMap::new(),
        slides: slides.iter().map(|(id, p)| (p.clone(), *id)).collect(),
    };
    for (id, part) in slides {
        let slide = reader.slide(part)?;
        let pushed = reader.pres.push_slide_as(*id, slide);
        pushed.map_err(|e| Error::Model(e.to_string()))?;
    }
    *pres = reader.pres;
    let mut layouts: Vec<_> = reader.layouts.into_iter().collect();
    let mut masters: Vec<_> = reader.masters.into_iter().collect();
    layouts.sort_by_key(|l| l.1);
    masters.sort_by_key(|m| m.1);
    Ok((layouts, masters))
}

/// Sections as (name, id, number of slides), when they cover the slides in
/// order.
fn read_sections(
    text: &str,
    children: &[Node],
    slides: &[OrigSlide],
) -> Option<Vec<(String, String, usize)>> {
    let ext = child(children, "extLst")?;
    let tree = xml::Tree::parse(text, ext.range(), "").ok()?;
    let list = tree.nodes.iter().position(|n| n.local == "sectionLst")?;
    let mut out = Vec::new();
    let mut at = 0;
    for s in tree.children(list).filter(|n| n.local == "section") {
        let name = xml::attr(text, s, "name").unwrap_or_default();
        let id = xml::attr(text, s, "id").unwrap_or_default();
        let ids: Vec<u32> = s
            .children
            .iter()
            .filter(|c| tree.nodes[**c].local == "sldIdLst")
            .flat_map(|c| tree.nodes[*c].children.iter())
            .filter_map(|c| u32v(xml::attr(text, &tree.nodes[*c], "id").as_deref()))
            .collect();
        let len = ids.len();
        if slides.get(at..at + len)?.iter().map(|s| s.number).ne(ids) {
            return None;
        }
        at += len;
        out.push((name, id, len));
    }
    (at == slides.len() && !out.is_empty()).then_some(out)
}
