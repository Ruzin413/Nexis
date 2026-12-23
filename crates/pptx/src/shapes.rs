//! Shapes in a shape tree (`p:spTree`).
//!
//! Read as the model knows them: `p:sp` and `p:cxnSp` are ordinary shapes,
//! `p:pic` a picture, a `p:graphicFrame` holding `a:tbl` a table. Opaque,
//! with their position where they have one: charts, SmartArt, embedded
//! objects, groups, ink, video and audio, linked pictures, and anything in
//! `mc:AlternateContent`. A group also has the shapes it holds.
//!
//! Writing starts from the shape's original markup and changes only the
//! position, fill, outline, shadow, link or text that differ from it.

use std::sync::Arc;

use ed_model::doc::*;
use ed_model::slides::*;
use ed_model::slides::{Crop, Shape};

use crate::props::{self, Ctx, attrs, emu, i32v, parts, set_children, toggle, u32v};
use crate::text::{self, TextOut};
use crate::xml::{self, Node};
use crate::{Error, clips, comments, form, form_cell, look, masters};

const TABLE_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";

/// How a shape's picture relationship resolves: rId to media key.
pub(crate) type MediaOf<'a> = &'a dyn Fn(&str) -> Option<String>;

fn child<'a>(children: &'a [Node], local: &str) -> Option<&'a Node> {
    children.iter().find(|c| c.local == local)
}

fn kids(element: &str, node: &Node) -> Vec<Node> {
    xml::children(element, node, "").unwrap_or_default()
}

fn read_xfrm(element: &str) -> Option<Transform> {
    let (root, children) = parts(element).ok()?;
    let a = attrs(element, &root);
    let mut t = Transform {
        rotation: i32v(xml::get(&a, "rot")).unwrap_or(0),
        flip_h: toggle(xml::get(&a, "flipH")).unwrap_or(false),
        flip_v: toggle(xml::get(&a, "flipV")).unwrap_or(false),
        ..Transform::default()
    };
    if let Some(off) = child(&children, "off") {
        let oa = attrs(element, off);
        t.x = emu(xml::get(&oa, "x")).unwrap_or(0);
        t.y = emu(xml::get(&oa, "y")).unwrap_or(0);
    }
    if let Some(ext) = child(&children, "ext") {
        let ea = attrs(element, ext);
        t.width = emu(xml::get(&ea, "cx")).unwrap_or(0).max(0);
        t.height = emu(xml::get(&ea, "cy")).unwrap_or(0).max(0);
    }
    Some(t)
}

fn xfrm_xml(name: &str, t: &Transform) -> String {
    let mut attrs = String::new();
    if t.rotation != 0 {
        attrs.push_str(&format!(r#" rot="{}""#, t.rotation));
    }
    if t.flip_h {
        attrs.push_str(r#" flipH="1""#);
    }
    if t.flip_v {
        attrs.push_str(r#" flipV="1""#);
    }
    format!(
        r#"<{name}{attrs}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></{name}>"#,
        t.x, t.y, t.width, t.height
    )
}

/// The xfrm patched to `t`, keeping child offsets of groups.
fn patch_xfrm(element: &str, t: &Transform) -> Result<String, Error> {
    let flag = |b: bool| b.then(|| "1".to_string());
    let mut s = props::set_root_attrs(
        element,
        &[
            ("rot", (t.rotation != 0).then(|| t.rotation.to_string())),
            ("flipH", flag(t.flip_h)),
            ("flipV", flag(t.flip_v)),
        ],
    )?;
    let order = ["off", "ext", "chOff", "chExt"];
    s = set_children(
        &s,
        &["off"],
        &format!(r#"<a:off x="{}" y="{}"/>"#, t.x, t.y),
        &order,
    )?;
    set_children(
        &s,
        &["ext"],
        &format!(r#"<a:ext cx="{}" cy="{}"/>"#, t.width, t.height),
        &order,
    )
}

fn read_style(element: &str, ctx: &Ctx) -> ShapeStyle {
    let mut st = ShapeStyle::default();
    let Ok((_, children)) = parts(element) else {
        return st;
    };
    for c in &children {
        let t = c.text(element);
        let a = attrs(element, c);
        let index = u32v(xml::get(&a, "idx"));
        let color = parts(t).ok().and_then(|(_, k)| {
            let first = k.first()?;
            // Office writes this black where the style gives nothing.
            let nothing = index == Some(0) && first.local == "scrgbClr";
            let color = props::read_color(first.text(t), ctx);
            color.filter(|c| !(nothing && *c == Color::Rgb(0)))
        });
        match c.local.as_str() {
            "lnRef" => {
                st.line_ref = u32v(xml::get(&a, "idx")).unwrap_or(0);
                st.line_color = color;
            }
            "fillRef" => {
                st.fill_ref = u32v(xml::get(&a, "idx")).unwrap_or(0);
                st.fill_color = color;
            }
            "effectRef" => {
                st.effect_ref = u32v(xml::get(&a, "idx")).unwrap_or(0);
                st.effect_color = color;
            }
            "fontRef" => {
                st.font_major = match xml::get(&a, "idx") {
                    Some("major") => Some(true),
                    Some("minor") => Some(false),
                    _ => None,
                };
                st.font_color = color;
            }
            _ => {}
        }
    }
    st
}

fn style_xml(st: &ShapeStyle) -> String {
    let color = |c: &Option<Color>| match c {
        Some(c) => props::color_xml(c),
        None => r#"<a:scrgbClr r="0" g="0" b="0"/>"#.into(),
    };
    let font = match st.font_major {
        Some(true) => "major",
        Some(false) => "minor",
        None => "none",
    };
    format!(
        r#"<p:style><a:lnRef idx="{}">{}</a:lnRef><a:fillRef idx="{}">{}</a:fillRef><a:effectRef idx="{}">{}</a:effectRef><a:fontRef idx="{font}">{}</a:fontRef></p:style>"#,
        st.line_ref,
        color(&st.line_color),
        st.fill_ref,
        color(&st.fill_color),
        st.effect_ref,
        color(&st.effect_color),
        color(&st.font_color),
    )
}

/// Name, description, text box flag and placeholder from a non-visual
/// properties element (`p:nvSpPr`, `p:nvPicPr`, ...).
fn read_nv(element: &str, shape: &mut Shape, ctx: &Ctx) -> (bool, Vec<String>) {
    let mut text_box = false;
    let mut media = Vec::new();
    let Ok((_, children)) = parts(element) else {
        return (false, media);
    };
    for c in &children {
        let a = attrs(element, c);
        match c.local.as_str() {
            "cNvPr" => {
                shape.name = xml::get(&a, "name").unwrap_or("").to_string();
                shape.description = xml::get(&a, "descr").unwrap_or("").to_string();
                shape.hidden = toggle(xml::get(&a, "hidden")).unwrap_or(false);
                shape.link = kids(element, c)
                    .iter()
                    .find(|k| k.local == "hlinkClick")
                    .and_then(|k| look::read_link(k.text(element), ctx));
            }
            "cNvSpPr" => text_box = toggle(xml::get(&a, "txBox")).unwrap_or(false),
            "nvPr" => {
                for n in kids(element, c) {
                    let na = attrs(element, &n);
                    match n.local.as_str() {
                        "ph" => {
                            shape.placeholder = Some(Placeholder {
                                kind: PlaceholderKind::from_name(
                                    xml::get(&na, "type").unwrap_or("obj"),
                                ),
                                index: u32v(xml::get(&na, "idx")).unwrap_or(0),
                            })
                        }
                        "videoFile" | "quickTimeFile" => media.push("video".into()),
                        "audioFile" | "audioCd" | "wavAudioFile" => media.push("audio".into()),
                        // Media embedded through the PowerPoint 2010 extension.
                        "extLst" if n.text(element).contains(":media ") => {
                            media.push("video".into())
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (text_box, media)
}

/// Transform, geometry, fill and outline from `p:spPr`.
fn read_sp_pr(element: &str, shape: &mut Shape, ctx: &Ctx, media_of: MediaOf) -> Geometry {
    let mut geometry = Geometry::Rect;
    let Ok((_, children)) = parts(element) else {
        return geometry;
    };
    for c in &children {
        let t = c.text(element);
        match c.local.as_str() {
            "xfrm" => shape.transform = read_xfrm(t),
            "prstGeom" => (geometry, shape.form) = form::read_preset(t),
            "custGeom" => (geometry, shape.form) = form::read_custom(t),
            "ln" => shape.outline = props::read_outline(t, ctx),
            "effectLst" => shape.shadow = look::read_shadow(t, ctx),
            l if props::FILLS.contains(&l) => {
                shape.fill = props::read_fill(t, ctx);
                shape.fill_detail = look::read_detail(t, ctx, media_of);
            }
            _ => {}
        }
    }
    geometry
}

fn opaque(element: &str, kind: &str) -> ShapeKind {
    ShapeKind::Opaque(Opaque {
        kind: kind.to_string(),
        text: text::all_text(element),
        raw: Arc::from(element),
    })
}

/// The relationship a shape that is a chart names its part by.
pub(crate) fn chart_id(shape: &Shape) -> Option<String> {
    let ShapeKind::Opaque(o) = &shape.kind else {
        return None;
    };
    if o.kind != "chart" {
        return None;
    }
    let (_, children) = parts(&o.raw).ok()?;
    let graphic = child(&children, "graphic")?.text(&o.raw);
    let (_, inner, _) = graphic_data(graphic)?;
    let chart = child(&inner, "chart")?;
    Some(xml::get(&attrs(graphic, chart), "id")?.to_string())
}

/// The first `xfrm` in an element, for opaque content.
fn first_xfrm(element: &str) -> Option<Transform> {
    let tree = xml::Tree::parse(element, 0..element.len(), "").ok()?;
    let n = tree.nodes.iter().find(|n| n.local == "xfrm")?;
    read_xfrm(n.text(element))
}

/// Reads one element of a shape tree. The shapes in a group all get the id
/// 0; the caller renews them.
pub(crate) fn read_shape(element: &str, id: ShapeId, ctx: &Ctx, media_of: MediaOf) -> Shape {
    read_at_depth(element, id, ctx, media_of, 0)
}

/// The shapes and the area of a group; `None` for one the model does not
/// open: without a position, nested too deep, or with namespaces its shapes
/// would lose outside it.
fn read_group(
    element: &str,
    t: Option<&Transform>,
    ctx: &Ctx,
    media_of: MediaOf,
    depth: usize,
) -> Option<Group> {
    let (root, children) = parts(element).ok()?;
    let t = t?;
    if depth >= MAX_GROUP_DEPTH || root.tag(element).contains("xmlns") {
        return None;
    }
    let pr = child(&children, "grpSpPr")?.text(element);
    let (_, pk) = parts(pr).ok()?;
    let xfrm = child(&pk, "xfrm")?.text(pr);
    let (_, xk) = parts(xfrm).ok()?;
    let pair = |name: &str, a: &str, b: &str| {
        let n = child(&xk, name)?;
        let at = attrs(xfrm, n);
        Some((emu(xml::get(&at, a))?, emu(xml::get(&at, b))?))
    };
    let (x, y) = pair("chOff", "x", "y").unwrap_or((t.x, t.y));
    let (width, height) = pair("chExt", "cx", "cy").unwrap_or((t.width, t.height));
    Some(Group {
        x,
        y,
        width: width.max(0),
        height: height.max(0),
        shapes: group_nodes(&children)
            .map(|c| read_at_depth(c.text(element), ShapeId(0), ctx, media_of, depth + 1))
            .collect(),
    })
}

fn group_nodes(children: &[Node]) -> impl Iterator<Item = &Node> {
    children
        .iter()
        .filter(|n| !matches!(n.local.as_str(), "nvGrpSpPr" | "grpSpPr" | "extLst"))
}

fn read_at_depth(element: &str, id: ShapeId, ctx: &Ctx, media_of: MediaOf, depth: usize) -> Shape {
    let mut shape = Shape::new(id, "", opaque(element, "unknown"));
    shape.origin = Some(Arc::from(element));
    let Ok((root, children)) = parts(element) else {
        return shape;
    };
    match root.local.as_str() {
        "sp" | "cxnSp" => {
            let mut text_box = false;
            let mut geometry = Geometry::Rect;
            let mut body = None;
            for c in &children {
                let t = c.text(element);
                match c.local.as_str() {
                    "nvSpPr" | "nvCxnSpPr" => text_box = read_nv(t, &mut shape, ctx).0,
                    "spPr" => geometry = read_sp_pr(t, &mut shape, ctx, media_of),
                    "style" => shape.style = Some(read_style(t, ctx)),
                    "txBody" => body = Some(text::read_body(t, ctx)),
                    _ => {}
                }
            }
            shape.kind = ShapeKind::Auto(AutoShape {
                geometry,
                text: body,
                text_box,
                connector: root.local == "cxnSp",
            });
        }
        "pic" => {
            let mut kind = None;
            let mut picture = None;
            let mut clip = None;
            for c in &children {
                let t = c.text(element);
                match c.local.as_str() {
                    "nvPicPr" => {
                        let (_, media) = read_nv(t, &mut shape, ctx);
                        if let Some(m) = media.first() {
                            kind = Some(m.clone());
                        }
                        let all = parts(t).map(|p| p.1).unwrap_or_default();
                        let own = child(&all, "nvPr");
                        clip = own.and_then(|n| clips::read(n.text(t), ctx, media_of));
                    }
                    "blipFill" => picture = read_blip_fill(t, media_of),
                    "spPr" => {
                        read_sp_pr(t, &mut shape, ctx, media_of);
                    }
                    "style" => shape.style = Some(read_style(t, ctx)),
                    _ => {}
                }
            }
            let plays = |l: &ShapeLink| matches!(&l.target, LinkTarget::Other(raw) if raw.contains(clips::ACTION));
            if clip.is_some() && shape.link.as_ref().is_some_and(plays) {
                shape.link = None;
            }
            shape.kind = match (kind, picture) {
                (None, Some(p)) => ShapeKind::Picture(p),
                (_, Some(p)) if clip.is_some() => ShapeKind::Picture(Picture {
                    clip: clip.map(Arc::new),
                    ..p
                }),
                (Some(k), _) => opaque(element, &k),
                (None, None) => opaque(element, "linked picture"),
            };
        }
        "graphicFrame" => {
            let mut kind = opaque(element, "graphic");
            for c in &children {
                let t = c.text(element);
                match c.local.as_str() {
                    "nvGraphicFramePr" => {
                        read_nv(t, &mut shape, ctx);
                    }
                    "xfrm" => shape.transform = read_xfrm(t),
                    "graphic" => kind = read_graphic(t, element, ctx),
                    _ => {}
                }
            }
            shape.kind = kind;
        }
        "grpSp" => {
            for c in &children {
                let t = c.text(element);
                match c.local.as_str() {
                    "nvGrpSpPr" => {
                        read_nv(t, &mut shape, ctx);
                    }
                    "grpSpPr" => {
                        let (_, k) = parts(t).unwrap_or((root.clone(), Vec::new()));
                        shape.transform = child(&k, "xfrm").and_then(|x| read_xfrm(x.text(t)));
                    }
                    _ => {}
                }
            }
            shape.kind = opaque(element, "group");
            let t = shape.transform;
            shape.group = read_group(element, t.as_ref(), ctx, media_of, depth).map(Box::new);
        }
        "AlternateContent" => {
            shape.transform = first_xfrm(element);
            let tree = xml::Tree::parse(element, 0..element.len(), "").ok();
            let what = tree.and_then(|t| {
                t.nodes
                    .iter()
                    .find(|n| n.local == "cNvPr")
                    .and_then(|n| xml::attr(element, n, "name"))
            });
            shape.name = what.unwrap_or_default();
            shape.kind = opaque(element, "alternate content");
        }
        "contentPart" => shape.kind = opaque(element, "ink"),
        other => shape.kind = opaque(element, other),
    }
    shape
}

pub(crate) fn read_blip_fill(element: &str, media_of: MediaOf) -> Option<Picture> {
    let (_, children) = parts(element).ok()?;
    let blip = child(&children, "blip")?;
    let id = xml::get(&attrs(element, blip), "embed")?.to_string();
    let media = media_of(&id)?;
    let mut crop = Crop::default();
    if let Some(r) = child(&children, "srcRect") {
        let a = attrs(element, r);
        let v = |k: &str| i32v(xml::get(&a, k)).unwrap_or(0);
        crop = Crop {
            left: v("l"),
            top: v("t"),
            right: v("r"),
            bottom: v("b"),
        };
    }
    Some(Picture {
        media,
        crop,
        clip: None,
    })
}

fn graphic_data(element: &str) -> Option<(Node, Vec<Node>, String)> {
    let (_, children) = parts(element).ok()?;
    let data = child(&children, "graphicData")?.clone();
    let uri = xml::get(&attrs(element, &data), "uri")
        .unwrap_or("")
        .to_string();
    let inner = kids(element, &data);
    Some((data, inner, uri))
}

fn read_graphic(element: &str, frame: &str, ctx: &Ctx) -> ShapeKind {
    let Some((_, inner, uri)) = graphic_data(element) else {
        return opaque(frame, "graphic");
    };
    if uri == TABLE_URI
        && let Some(tbl) = child(&inner, "tbl")
        && let Some(t) = read_table(tbl.text(element), ctx)
    {
        return ShapeKind::Table(t);
    }
    let kind = if uri.ends_with("/chart") || uri.contains("chartex") {
        "chart"
    } else if uri.ends_with("/diagram") {
        "SmartArt"
    } else if uri.ends_with("/ole") {
        "embedded object"
    } else if uri == TABLE_URI {
        "table"
    } else {
        "graphic"
    };
    opaque(frame, kind)
}

fn read_table(element: &str, ctx: &Ctx) -> Option<SlideTable> {
    let (_, children) = parts(element).ok()?;
    let mut t = SlideTable::default();
    for c in &children {
        match c.local.as_str() {
            "tblPr" => {
                for (k, v) in attrs(element, c) {
                    if toggle(Some(&v)) == Some(true) {
                        t.options.push(xml::local_of(&k).to_string());
                    }
                }
                if let Some(id) = kids(element, c).iter().find(|k| k.local == "tableStyleId") {
                    t.style = xml::text_in(element, id.inner(), "").ok();
                }
            }
            "tblGrid" => {
                for g in kids(element, c).iter().filter(|k| k.local == "gridCol") {
                    t.columns
                        .push(emu(xml::get(&attrs(element, g), "w")).unwrap_or(0));
                }
            }
            "tr" => {
                let mut row = SlideRow {
                    height: emu(xml::get(&attrs(element, c), "h")).unwrap_or(0),
                    cells: Vec::new(),
                };
                for tc in kids(element, c).iter().filter(|k| k.local == "tc") {
                    let a = attrs(element, tc);
                    let tkids = kids(element, tc);
                    let text = child(&tkids, "txBody")
                        .map(|b| text::read_body(b.text(element), ctx))
                        .unwrap_or_default();
                    let mut cell = SlideCell {
                        text,
                        grid_span: u32v(xml::get(&a, "gridSpan")).unwrap_or(1).max(1),
                        row_span: u32v(xml::get(&a, "rowSpan")).unwrap_or(1).max(1),
                        h_merge: toggle(xml::get(&a, "hMerge")).unwrap_or(false),
                        v_merge: toggle(xml::get(&a, "vMerge")).unwrap_or(false),
                        ..SlideCell::new("")
                    };
                    if let Some(p) = child(&tkids, "tcPr") {
                        form_cell::read(p.text(element), ctx, &mut cell);
                    }
                    row.cells.push(cell);
                }
                t.rows.push(row);
            }
            _ => {}
        }
    }
    t.check().is_ok().then_some(t)
}

// ---------------------------------------------------------------------------
// Writing

/// What writing a shape needs besides the shape.
pub(crate) struct ShapeOut<'a, 'b> {
    pub text: TextOut<'a, 'b>,
    /// The relationship id of a picture's media, added when needed.
    pub media_id: &'b mut dyn FnMut(&str) -> String,
    /// The relationships of a clip; `None` where there can be none.
    pub clip_ids: &'b mut dyn FnMut(&Clip) -> Option<clips::Ids>,
    /// The `cNvPr` id for a new shape.
    pub file_id: u32,
}

/// Shapes compare equal when everything but the model id is.
pub(crate) fn same(a: &Shape, b: &Shape) -> bool {
    Shape {
        id: b.id,
        ..a.clone()
    } == *b
}

/// The markup for `new`. `old` is the shape as read from `new.origin`;
/// `inside` is the markup of a group's shapes.
pub(crate) fn write_shape(
    old: Option<&Shape>,
    new: &Shape,
    inside: &[String],
    out: &mut ShapeOut,
) -> Result<String, Error> {
    let s = match (&new.group, &new.origin, old) {
        (Some(g), Some(origin), Some(old)) if old.group.is_some() => {
            patch_group(origin, old, new, g, inside)?
        }
        (Some(g), ..) => generate_group(new, g, inside, out.file_id),
        (None, ..) => write_single(old, new, out)?,
    };
    let s = match old.is_some_and(|o| o.description == new.description) {
        true => s,
        false => comments::set_description(s, &new.description)?,
    };
    let s = match old.is_some_and(|o| o.name == new.name) {
        true => s,
        false => comments::set_own(s, "name", Some(new.name.clone()))?,
    };
    let s = match old.is_some_and(|o| o.hidden == new.hidden) {
        true => s,
        false => comments::set_own(s, "hidden", new.hidden.then(|| "1".into()))?,
    };
    let s = match (old.and_then(|o| o.placeholder.as_ref()), &new.placeholder) {
        (Some(a), Some(b)) if a != b => masters::set_placeholder(s, b)?,
        _ => s,
    };
    let old_link = new.origin.as_ref().and(old).and_then(|o| o.link.as_ref());
    if old_link == new.link.as_ref() {
        return Ok(s);
    }
    let link = new.link.as_ref().map_or(String::new(), |l| {
        look::link_xml(&l.target, l.tooltip.as_deref(), out.text.link_id)
    });
    look::set_link(&s, &link)
}

fn child_area(g: &Group) -> String {
    format!(
        r#"<a:chOff x="{}" y="{}"/><a:chExt cx="{}" cy="{}"/>"#,
        g.x, g.y, g.width, g.height
    )
}

fn generate_group(shape: &Shape, g: &Group, inside: &[String], id: u32) -> String {
    let t = shape.transform.unwrap_or_default();
    let xfrm = xfrm_xml("a:xfrm", &t).replace("</a:xfrm>", &(child_area(g) + "</a:xfrm>"));
    format!(
        "<p:grpSp><p:nvGrpSpPr>{}<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>{xfrm}</p:grpSpPr>{}</p:grpSp>",
        c_nv_pr(shape, id),
        inside.concat()
    )
}

fn patch_group(
    origin: &str,
    old: &Shape,
    new: &Shape,
    g: &Group,
    inside: &[String],
) -> Result<String, Error> {
    let (root, children) = parts(origin)?;
    let mut edits = Vec::new();
    let nodes: Vec<&Node> = group_nodes(&children).collect();
    if !nodes.iter().map(|n| n.text(origin)).eq(inside) {
        let range = match (nodes.first(), nodes.last()) {
            (Some(a), Some(b)) => a.start..b.end,
            _ => {
                let at = child(&children, "extLst").map_or(root.inner_end, |e| e.start);
                at..at
            }
        };
        edits.push((range, inside.concat()));
    }
    let area = |g: &Group| (g.x, g.y, g.width, g.height);
    let same_area = old.group.as_deref().is_some_and(|o| area(o) == area(g));
    if (old.transform != new.transform || !same_area)
        && let (Some(t), Some(pr)) = (&new.transform, child(&children, "grpSpPr"))
    {
        let raw = pr.text(origin);
        let (_, pk) = parts(raw)?;
        if let Some(x) = child(&pk, "xfrm") {
            let mut e = patch_xfrm(x.text(raw), t)?;
            if !same_area {
                e = set_children(&e, &["chOff", "chExt"], &child_area(g), &["off", "ext"])?;
            }
            edits.push((pr.range(), xml::splice(raw, vec![(x.range(), e)])));
        }
    }
    Ok(xml::splice(origin, edits))
}

fn write_single(old: Option<&Shape>, new: &Shape, out: &mut ShapeOut) -> Result<String, Error> {
    let (Some(origin), Some(old)) = (&new.origin, old) else {
        return generate(new, out);
    };
    if same(old, new) {
        return Ok(origin.to_string());
    }
    if let ShapeKind::Opaque(_) = new.kind {
        return match (&old.transform, &new.transform) {
            (a, Some(b)) if a.as_ref() != Some(b) => move_opaque(origin, b),
            _ => Ok(origin.to_string()),
        };
    }
    // One from another slide, whose relationships are not here.
    if let ShapeKind::Picture(new_picture) = &new.kind
        && !matches!(&old.kind, ShapeKind::Picture(p) if p.clip.is_some() == new_picture.clip.is_some())
    {
        return generate(new, out);
    }
    let (root, children) = parts(origin)?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let pr_name = match root.local.as_str() {
        "graphicFrame" => None,
        _ => Some("spPr"),
    };
    match pr_name.and_then(|n| child(&children, n)) {
        Some(sp_pr) => {
            let t = sp_pr.text(origin);
            let patched = patch_sp_pr(t, old, new, out.media_id)?;
            if patched != t {
                edits.push((sp_pr.range(), patched));
            }
        }
        None => {
            if old.transform != new.transform
                && let Some(x) = child(&children, "xfrm")
                && let Some(t) = &new.transform
            {
                edits.push((x.range(), patch_xfrm(x.text(origin), t)?));
            }
        }
    }
    if old.style != new.style {
        let style = new.style.as_ref().map(style_xml).unwrap_or_default();
        let place = match (child(&children, "style"), child(&children, "spPr")) {
            (Some(s), _) => s.range(),
            (None, Some(p)) => p.end..p.end,
            (None, None) => root.inner_end..root.inner_end,
        };
        edits.push((place, style));
    }
    match (&old.kind, &new.kind) {
        (ShapeKind::Auto(a), ShapeKind::Auto(b)) if a.text != b.text => {
            let body = child(&children, "txBody");
            match (&b.text, body) {
                (Some(t), Some(raw)) => {
                    let s = text::write_body(
                        "p:txBody",
                        Some(raw.text(origin)),
                        a.text.as_ref(),
                        t,
                        &mut out.text,
                    )?;
                    edits.push((raw.range(), s));
                }
                (Some(t), None) => {
                    let s = text::write_body("p:txBody", None, None, t, &mut out.text)?;
                    let at = child(&children, "extLst").map_or(root.inner_end, |e| e.start);
                    edits.push((at..at, s));
                }
                (None, Some(raw)) => edits.push((raw.range(), String::new())),
                (None, None) => {}
            }
        }
        (ShapeKind::Picture(a), ShapeKind::Picture(b)) => {
            if let (Some(old), Some(clip)) = (&a.clip, &b.clip)
                && !clips::same_file(old, clip)
                && let Some(ids) = (out.clip_ids)(clip)
                && let Some(nv) = child(&children, "nvPicPr")
                && let Some(own) = child(&kids(origin, nv), "nvPr")
            {
                edits.push((own.range(), clips::write(own.text(origin), clip, &ids)?));
            }
            let fill = child(&children, "blipFill");
            let fill = fill.map(|f| (f, kids(origin, f)));
            // What else a picture has in its extensions is of the old one.
            if a.media != b.media
                && let Some((_, inner)) = &fill
                && let Some(blip) = child(inner, "blip")
            {
                let set = [("r:embed".to_string(), Some((out.media_id)(&b.media)))];
                let tag = xml::open_tag(&xml::set_attrs(blip.tag(origin), &set, "")?);
                let effects = kids(origin, blip);
                let effects = effects.iter().filter(|e| e.local != "extLst");
                let effects: String = effects.map(|e| e.text(origin)).collect();
                edits.push((blip.range(), format!("{tag}{effects}</a:blip>")));
            }
            if a.crop != b.crop
                && let Some((fill, inner)) = &fill
            {
                let crop = look::crop_xml(&b.crop);
                match child(inner, "srcRect") {
                    Some(r) => edits.push((r.range(), crop)),
                    None => {
                        let at = child(inner, "blip").map_or(fill.tag_end, |n| n.end);
                        edits.push((at..at, crop));
                    }
                }
            }
        }
        (ShapeKind::Table(a), ShapeKind::Table(b)) if a != b => {
            if let Some((range, s)) = patch_table(origin, a, b, out)? {
                edits.push((range, s));
            }
        }
        _ => {}
    }
    Ok(xml::splice(origin, edits))
}

const SP_PR_ORDER: &[&str] = &[
    "xfrm",
    "custGeom",
    "prstGeom",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "ln",
    "effectLst",
    "effectDag",
    "scene3d",
    "sp3d",
    "extLst",
];

fn patch_sp_pr(
    element: &str,
    old: &Shape,
    new: &Shape,
    media_id: &mut dyn FnMut(&str) -> String,
) -> Result<String, Error> {
    let mut s = element.to_string();
    if old.transform != new.transform {
        let (_, children) = parts(&s)?;
        let x = child(&children, "xfrm").map(|x| x.text(&s).to_string());
        let e = match (&new.transform, x) {
            (Some(t), Some(raw)) => patch_xfrm(&raw, t)?,
            (Some(t), None) => xfrm_xml("a:xfrm", t),
            (None, _) => String::new(),
        };
        s = set_children(&s, &["xfrm"], &e, SP_PR_ORDER)?;
    }
    s = form::patch(s, old, new, SP_PR_ORDER)?;
    if old.fill != new.fill || old.fill_detail != new.fill_detail {
        let e = look::fill_xml(new.fill.as_ref(), new.fill_detail.as_ref(), media_id)?;
        s = set_children(&s, props::FILLS, &e, SP_PR_ORDER)?;
    }
    if old.outline != new.outline {
        let (_, children) = parts(&s)?;
        let ln = child(&children, "ln").map(|x| x.text(&s).to_string());
        let e = match &new.outline {
            Some(o) => props::write_outline(
                ln.as_deref(),
                old.outline.as_ref().unwrap_or(&Outline::default()),
                o,
            )?,
            None => String::new(),
        };
        s = set_children(&s, &["ln"], &e, SP_PR_ORDER)?;
    }
    if old.shadow != new.shadow {
        let (_, children) = parts(&s)?;
        let list = child(&children, "effectLst").map(|x| x.text(&s).to_string());
        let e = look::write_shadow(list.as_deref(), old.shadow.as_ref(), new.shadow.as_ref())?;
        s = set_children(&s, &["effectLst"], &e, SP_PR_ORDER)?;
    }
    Ok(s)
}

/// An opaque shape moved: its own `xfrm`, or in alternate content that of
/// every choice.
fn move_opaque(element: &str, t: &Transform) -> Result<String, Error> {
    let (root, children) = parts(element)?;
    let mut edits = Vec::new();
    match root.local.as_str() {
        "AlternateContent" => {
            for c in &children {
                for inner in kids(element, c) {
                    let moved = move_opaque(inner.text(element), t)?;
                    edits.push((inner.range(), moved));
                }
            }
        }
        "graphicFrame" => {
            if let Some(x) = child(&children, "xfrm") {
                edits.push((x.range(), patch_xfrm(x.text(element), t)?));
            }
        }
        _ => {
            let pr = children
                .iter()
                .find(|c| c.local == "spPr" || c.local == "grpSpPr");
            if let Some(pr) = pr {
                let pt = pr.text(element);
                let (_, pk) = parts(pt)?;
                if let Some(x) = child(&pk, "xfrm") {
                    let s = xml::splice(pt, vec![(x.range(), patch_xfrm(x.text(pt), t)?)]);
                    edits.push((pr.range(), s));
                }
            }
        }
    }
    Ok(xml::splice(element, edits))
}

/// What makes a table's grid: column widths, row heights, and each cell's
/// spans.
#[allow(clippy::type_complexity)]
fn grid(t: &SlideTable) -> (&[i64], Vec<(i64, Vec<(u32, u32, bool, bool)>)>) {
    let cell = |c: &SlideCell| (c.grid_span, c.row_span, c.h_merge, c.v_merge);
    let rows = t.rows.iter();
    let rows = rows.map(|r| (r.height, r.cells.iter().map(cell).collect()));
    (&t.columns, rows.collect())
}

/// The `a:tblPr` of `new`, from that of `old`, whose other properties stay.
fn table_props(had: &str, old: &SlideTable, new: &SlideTable) -> Result<String, Error> {
    let gone = old.options.iter().filter(|o| !new.options.contains(o));
    let come = new.options.iter().filter(|o| !old.options.contains(o));
    let mut changes: Vec<_> = gone.map(|o| (o.as_str(), None)).collect();
    changes.extend(come.map(|o| (o.as_str(), Some("1".to_string()))));
    let mut s = props::set_root_attrs(had, &changes)?;
    if old.style != new.style {
        let id = new.style.as_ref().map(|id| {
            let id = xml::escape_text(id);
            format!("<a:tableStyleId>{id}</a:tableStyleId>")
        });
        let names = ["tableStyleId", "tableStyle"];
        let order = ["tableStyleId", "extLst"];
        let before = [
            "noFill",
            "solidFill",
            "gradFill",
            "blipFill",
            "pattFill",
            "grpFill",
            "effectLst",
            "effectDag",
        ];
        let order = [&before[..], &order[..]].concat();
        s = set_children(&s, &names, &id.unwrap_or_default(), &order)?;
    }
    Ok(s)
}

/// A whole `a:tbl` with this `a:tblPr`.
fn table_xml(t: &SlideTable, props: &str, out: &mut ShapeOut) -> Result<String, Error> {
    let mut s = String::from("<a:tbl>");
    s.push_str(props);
    s.push_str("<a:tblGrid>");
    for w in &t.columns {
        s.push_str(&format!(r#"<a:gridCol w="{w}"/>"#));
    }
    s.push_str("</a:tblGrid>");
    for r in &t.rows {
        s.push_str(&format!(r#"<a:tr h="{}">"#, r.height));
        for c in &r.cells {
            let mut a = String::new();
            if c.grid_span > 1 {
                a.push_str(&format!(r#" gridSpan="{}""#, c.grid_span));
            }
            if c.row_span > 1 {
                a.push_str(&format!(r#" rowSpan="{}""#, c.row_span));
            }
            if c.h_merge {
                a.push_str(r#" hMerge="1""#);
            }
            if c.v_merge {
                a.push_str(r#" vMerge="1""#);
            }
            let words = form_cell::only_text(&c.text);
            let body = text::write_body("a:txBody", None, None, &words, &mut out.text)?;
            let look = form_cell::write(c, out.text.ctx)?;
            s.push_str(&format!("<a:tc{a}>{body}{look}</a:tc>"));
        }
        s.push_str("</a:tr>");
    }
    s.push_str("</a:tbl>");
    Ok(s)
}

/// The changed cells' text written into the table markup: the range of the
/// `a:tbl` element and its new text.
fn patch_table(
    frame: &str,
    old: &SlideTable,
    new: &SlideTable,
    out: &mut ShapeOut,
) -> Result<Option<(std::ops::Range<usize>, String)>, Error> {
    let tree = xml::Tree::parse(frame, 0..frame.len(), "")?;
    let Some(tbl) = tree.nodes.iter().position(|n| n.local == "tbl") else {
        return Ok(None);
    };
    let had = tree.children(tbl).find(|n| n.local == "tblPr");
    let props = match had {
        Some(n) if (&old.style, &old.options) == (&new.style, &new.options) => {
            n.text(frame).to_string()
        }
        Some(n) => table_props(n.text(frame), old, new)?,
        None => table_props("<a:tblPr/>", old, new)?,
    };
    if grid(old) != grid(new) {
        let n = &tree.nodes[tbl];
        return Ok(Some((n.range(), table_xml(new, &props, out)?)));
    }
    let rows: Vec<usize> = tree.nodes[tbl]
        .children
        .iter()
        .copied()
        .filter(|c| tree.nodes[*c].local == "tr")
        .collect();
    let mut edits = Vec::new();
    match had {
        Some(n) if n.text(frame) != props => edits.push((n.range(), props)),
        None if props != "<a:tblPr/>" => {
            let at = tree.nodes[tbl].tag_end;
            edits.push((at..at, props));
        }
        _ => {}
    }
    for (r, (a, b)) in old.rows.iter().zip(&new.rows).enumerate() {
        let Some(&tr) = rows.get(r) else { continue };
        let cells: Vec<usize> = tree.nodes[tr]
            .children
            .iter()
            .copied()
            .filter(|c| tree.nodes[*c].local == "tc")
            .collect();
        for (c, (ca, cb)) in a.cells.iter().zip(&b.cells).enumerate() {
            if ca == cb {
                continue;
            }
            let Some(&tc) = cells.get(c) else { continue };
            let look = form_cell::write(cb, out.text.ctx)?;
            let mut had = tree.nodes[tc].children.iter().map(|k| &tree.nodes[*k]);
            let look = match had.find(|n| n.local == "tcPr") {
                Some(n) if n.text(frame) != look => Some((n.range(), look)),
                None if look != "<a:tcPr/>" => {
                    let at = tree.nodes[tc].inner_end;
                    Some((at..at, look))
                }
                _ => None,
            };
            let (was, now) = (
                form_cell::only_text(&ca.text),
                form_cell::only_text(&cb.text),
            );
            if was == now {
                edits.extend(look);
                continue;
            }
            let body = tree.child(tc, "a", "txBody").or_else(|| {
                tree.nodes[tc]
                    .children
                    .iter()
                    .copied()
                    .find(|k| tree.nodes[*k].local == "txBody")
            });
            match body {
                Some(bi) => {
                    let n = &tree.nodes[bi];
                    let s = text::write_body(
                        "a:txBody",
                        Some(n.text(frame)),
                        Some(&was),
                        &now,
                        &mut out.text,
                    )?;
                    edits.push((n.range(), s));
                }
                None => {
                    let s = text::write_body("a:txBody", None, None, &now, &mut out.text)?;
                    let at = tree.nodes[tc].tag_end;
                    edits.push((at..at, s));
                }
            }
            edits.extend(look);
        }
    }
    let n = &tree.nodes[tbl];
    let inner = xml::splice(frame, edits);
    // The table's range in the new text: everything before it is unchanged.
    let grown = inner.len() as isize - frame.len() as isize;
    let end = (n.end as isize + grown) as usize;
    Ok(Some((n.start..n.end, inner[n.start..end].to_string())))
}

fn nv_pr(shape: &Shape) -> String {
    match &shape.placeholder {
        None => "<p:nvPr/>".into(),
        Some(p) => {
            let mut a = String::new();
            if p.kind != PlaceholderKind::Object {
                a.push_str(&format!(r#" type="{}""#, xml::escape_attr(p.kind.name())));
            }
            if p.index != 0 {
                a.push_str(&format!(r#" idx="{}""#, p.index));
            }
            format!("<p:nvPr><p:ph{a}/></p:nvPr>")
        }
    }
}

fn c_nv_pr(shape: &Shape, id: u32) -> String {
    let descr = if shape.description.is_empty() {
        String::new()
    } else {
        format!(r#" descr="{}""#, xml::escape_attr(&shape.description))
    };
    format!(
        r#"<p:cNvPr id="{id}" name="{}"{descr}/>"#,
        xml::escape_attr(&shape.name)
    )
}

fn sp_pr(shape: &Shape, media_id: &mut dyn FnMut(&str) -> String) -> Result<String, Error> {
    let mut s = String::from("<p:spPr>");
    if let Some(t) = &shape.transform {
        s.push_str(&xfrm_xml("a:xfrm", t));
    }
    s.push_str(&form::write(shape));
    s.push_str(&look::fill_xml(
        shape.fill.as_ref(),
        shape.fill_detail.as_ref(),
        media_id,
    )?);
    if let Some(o) = &shape.outline {
        s.push_str(&props::write_outline(None, &Outline::default(), o)?);
    }
    s.push_str(&look::write_shadow(None, None, shape.shadow.as_ref())?);
    s.push_str("</p:spPr>");
    Ok(s)
}

/// Markup for a shape made in the editor.
fn generate(shape: &Shape, out: &mut ShapeOut) -> Result<String, Error> {
    let id = out.file_id;
    let style = shape.style.as_ref().map(style_xml).unwrap_or_default();
    Ok(match &shape.kind {
        ShapeKind::Auto(a) if a.connector => format!(
            "<p:cxnSp><p:nvCxnSpPr>{}<p:cNvCxnSpPr/>{}</p:nvCxnSpPr>{}{style}</p:cxnSp>",
            c_nv_pr(shape, id),
            nv_pr(shape),
            sp_pr(shape, out.media_id)?
        ),
        ShapeKind::Auto(a) => {
            let c_nv_sp = if a.text_box {
                r#"<p:cNvSpPr txBox="1"/>"#
            } else if shape.placeholder.is_some() {
                r#"<p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr>"#
            } else {
                "<p:cNvSpPr/>"
            };
            let body = match &a.text {
                Some(t) => text::write_body("p:txBody", None, None, t, &mut out.text)?,
                None => String::new(),
            };
            format!(
                "<p:sp><p:nvSpPr>{}{c_nv_sp}{}</p:nvSpPr>{}{style}{body}</p:sp>",
                c_nv_pr(shape, id),
                nv_pr(shape),
                sp_pr(shape, out.media_id)?
            )
        }
        ShapeKind::Picture(p) => {
            let rid = (out.media_id)(&p.media);
            let mut own = (c_nv_pr(shape, id), nv_pr(shape));
            if let Some(clip) = &p.clip
                && let Some(ids) = (out.clip_ids)(clip)
            {
                let tag = xml::open_tag(&own.0);
                own.0 = format!(
                    r#"{tag}<a:hlinkClick r:id="" action="{}"/></p:cNvPr>"#,
                    clips::ACTION
                );
                own.1 = clips::write(&own.1, clip, &ids)?;
            }
            let crop = look::crop_xml(&p.crop);
            format!(
                r#"<p:pic><p:nvPicPr>{}<p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr>{}</p:nvPicPr><p:blipFill><a:blip r:embed="{rid}"/>{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill>{}{style}</p:pic>"#,
                own.0,
                own.1,
                sp_pr(shape, out.media_id)?
            )
        }
        ShapeKind::Table(t) => {
            let tr = shape.transform.unwrap_or_default();
            let mut s = format!(
                r#"<p:graphicFrame><p:nvGraphicFramePr>{}<p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr>{}</p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri="{TABLE_URI}">"#,
                c_nv_pr(shape, id),
                nv_pr(shape),
                xfrm_xml("p:xfrm", &tr)
            );
            let props = table_props("<a:tblPr/>", &SlideTable::default(), t)?;
            s.push_str(&table_xml(t, &props, out)?);
            s.push_str("</a:graphicData></a:graphic></p:graphicFrame>");
            s
        }
        ShapeKind::Opaque(o) => o.raw.to_string(),
    })
}

/// Every `cNvPr` id in some markup.
pub(crate) fn all_file_ids(element: &str) -> Vec<u32> {
    let Ok(tree) = xml::Tree::parse(element, 0..element.len(), "") else {
        return Vec::new();
    };
    tree.nodes
        .iter()
        .filter(|n| n.local == "cNvPr")
        .filter_map(|n| u32v(xml::attr(element, n, "id").as_deref()))
        .collect()
}

/// The `cNvPr` id of a shape's markup, if it has one.
pub(crate) fn file_id(element: &str) -> Option<u32> {
    let tree = xml::Tree::parse(element, 0..element.len(), "").ok()?;
    let n = tree.nodes.iter().find(|n| n.local == "cNvPr")?;
    u32v(xml::attr(element, n, "id").as_deref())
}

/// The markup with its first `cNvPr` id replaced.
pub(crate) fn set_file_id(element: &str, id: u32) -> Result<String, Error> {
    let tree = xml::Tree::parse(element, 0..element.len(), "")?;
    let Some(n) = tree.nodes.iter().find(|n| n.local == "cNvPr") else {
        return Ok(element.to_string());
    };
    let tag = xml::set_attrs(
        n.tag(element),
        &[("id".to_string(), Some(id.to_string()))],
        "",
    )?;
    Ok(xml::splice(element, vec![(n.start..n.tag_end, tag)]))
}
