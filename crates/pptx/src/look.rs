//! Gradient and picture fills, shadows, transitions and links.

use std::sync::Arc;

use ed_model::doc::Color;
use ed_model::slides::*;

use crate::props::{self, Ctx, attrs, emu, i32v, parts, set_children, u32v};
use crate::shapes::{MediaOf, read_blip_fill};
use crate::xml::{self, Node};
use crate::{Error, actions, transitions};

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const FULL_TURN: i32 = 21_600_000;

fn child<'a>(children: &'a [Node], local: &str) -> Option<&'a Node> {
    children.iter().find(|c| c.local == local)
}

// ---------------------------------------------------------------------------
// Fills

/// A colour's opacity.
pub(crate) fn alpha_of(color: &str) -> u32 {
    let Ok((_, children)) = parts(color) else {
        return OPAQUE;
    };
    child(&children, "alpha")
        .and_then(|c| u32v(xml::get(&attrs(color, c), "val")))
        .map_or(OPAQUE, |v| v.min(OPAQUE))
}

pub(crate) fn color_xml(c: &Color, alpha: u32) -> Result<String, Error> {
    let s = props::color_xml(c);
    if alpha >= OPAQUE {
        return Ok(s);
    }
    set_children(&s, &["alpha"], &format!(r#"<a:alpha val="{alpha}"/>"#), &[])
}

/// What a gradient, picture or see-through fill element holds.
pub(crate) fn read_detail(element: &str, ctx: &Ctx, media_of: MediaOf) -> Option<FillDetail> {
    let (root, children) = parts(element).ok()?;
    match root.local.as_str() {
        "solidFill" => {
            let color = children.first()?.text(element);
            let alpha = alpha_of(color);
            (alpha < OPAQUE).then(|| {
                Some(FillDetail::see_through(
                    props::read_color(color, ctx)?,
                    alpha,
                ))
            })?
        }
        "gradFill" => {
            let list = child(&children, "gsLst")?.text(element);
            let mut stops = Vec::new();
            for g in parts(list).ok()?.1.iter().filter(|g| g.local == "gs") {
                let t = g.text(list);
                let (_, colors) = parts(t).ok()?;
                let color = colors.first()?.text(t);
                stops.push(GradientStop {
                    position: u32v(xml::get(&attrs(list, g), "pos"))
                        .unwrap_or(0)
                        .min(100_000),
                    color: props::read_color(color, ctx)?,
                    alpha: alpha_of(color),
                });
            }
            let shape = match child(&children, "path") {
                Some(p) => match xml::get(&attrs(element, p), "path") {
                    Some("circle") => GradientShape::Circle,
                    Some("shape") => GradientShape::Outline,
                    _ => GradientShape::Rectangle,
                },
                None => GradientShape::Linear {
                    angle: child(&children, "lin")
                        .and_then(|l| i32v(xml::get(&attrs(element, l), "ang")))
                        .unwrap_or(0),
                },
            };
            (stops.len() >= 2).then_some(FillDetail::Gradient(Gradient { stops, shape }))
        }
        "blipFill" => {
            let p = read_blip_fill(element, media_of)?;
            let blip = child(&children, "blip")?.text(element);
            let alpha = parts(blip)
                .ok()
                .and_then(|(_, k)| u32v(xml::get(&attrs(blip, child(&k, "alphaModFix")?), "amt")));
            Some(FillDetail::Picture(PictureFill {
                media: p.media,
                crop: p.crop,
                tile: child(&children, "tile").is_some(),
                alpha: alpha.map_or(OPAQUE, |v| v.min(OPAQUE)),
            }))
        }
        _ => None,
    }
}

pub(crate) fn detail_xml(
    d: &FillDetail,
    media_id: &mut dyn FnMut(&str) -> String,
) -> Result<String, Error> {
    if let Some((color, alpha)) = d.one_color() {
        let color = color_xml(color, alpha)?;
        return Ok(format!("<a:solidFill>{color}</a:solidFill>"));
    }
    Ok(match d {
        FillDetail::Gradient(g) => {
            let mut s = String::from(r#"<a:gradFill rotWithShape="1"><a:gsLst>"#);
            for stop in &g.stops {
                s.push_str(&format!(
                    r#"<a:gs pos="{}">{}</a:gs>"#,
                    stop.position,
                    color_xml(&stop.color, stop.alpha)?
                ));
            }
            s.push_str("</a:gsLst>");
            let path = match g.shape {
                GradientShape::Linear { angle } => {
                    s.push_str(&format!(
                        r#"<a:lin ang="{}" scaled="0"/>"#,
                        angle.rem_euclid(FULL_TURN)
                    ));
                    None
                }
                GradientShape::Circle => Some("circle"),
                GradientShape::Rectangle => Some("rect"),
                GradientShape::Outline => Some("shape"),
            };
            if let Some(p) = path {
                s.push_str(&format!(
                    r#"<a:path path="{p}"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>"#
                ));
            }
            s.push_str("</a:gradFill>");
            s
        }
        FillDetail::Picture(p) => {
            let rid = media_id(&p.media);
            let blip = if p.alpha < OPAQUE {
                format!(
                    r#"<a:blip r:embed="{rid}"><a:alphaModFix amt="{}"/></a:blip>"#,
                    p.alpha
                )
            } else {
                format!(r#"<a:blip r:embed="{rid}"/>"#)
            };
            let fit = if p.tile {
                r#"<a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/>"#
            } else {
                "<a:stretch><a:fillRect/></a:stretch>"
            };
            format!(
                r#"<a:blipFill dpi="0" rotWithShape="1">{blip}{}{fit}</a:blipFill>"#,
                crop_xml(&p.crop)
            )
        }
    })
}

pub(crate) fn crop_xml(c: &Crop) -> String {
    if *c == Crop::default() {
        return String::new();
    }
    format!(
        r#"<a:srcRect l="{}" t="{}" r="{}" b="{}"/>"#,
        c.left, c.top, c.right, c.bottom
    )
}

/// The markup of a fill, from its detail when it has one.
pub(crate) fn fill_xml(
    fill: Option<&Fill>,
    detail: Option<&FillDetail>,
    media_id: &mut dyn FnMut(&str) -> String,
) -> Result<String, Error> {
    match (fill, detail) {
        (Some(_), Some(d)) => detail_xml(d, media_id),
        (Some(f), None) => Ok(props::fill_xml(f)),
        (None, _) => Ok(String::new()),
    }
}

// ---------------------------------------------------------------------------
// Shadow

const EFFECT_ORDER: &[&str] = &[
    "blur",
    "fillOverlay",
    "glow",
    "innerShdw",
    "outerShdw",
    "prstShdw",
    "reflection",
    "softEdge",
];

const COLORS: &[&str] = &[
    "srgbClr",
    "schemeClr",
    "sysClr",
    "prstClr",
    "scrgbClr",
    "hslClr",
];

/// The shadow set by an `a:effectLst`.
pub(crate) fn read_shadow(element: &str, ctx: &Ctx) -> Option<ShadowSetting> {
    let (_, children) = parts(element).ok()?;
    let Some(s) = child(&children, "outerShdw") else {
        return Some(ShadowSetting::Off);
    };
    let a = attrs(element, s);
    let t = s.text(element);
    let (_, inner) = parts(t).ok()?;
    let color = inner
        .iter()
        .find(|c| COLORS.contains(&c.local.as_str()))?
        .text(t);
    Some(ShadowSetting::On(Shadow {
        color: props::read_color(color, ctx).unwrap_or(Color::Rgb(0)),
        alpha: alpha_of(color),
        blur: emu(xml::get(&a, "blurRad")).unwrap_or(0),
        distance: emu(xml::get(&a, "dist")).unwrap_or(0),
        direction: i32v(xml::get(&a, "dir")).unwrap_or(0),
    }))
}

/// `a:effectLst` for a new shadow setting, keeping the other effects and
/// what the old shadow's markup says besides. Empty to remove it.
pub(crate) fn write_shadow(
    base: Option<&str>,
    old: Option<&ShadowSetting>,
    new: Option<&ShadowSetting>,
) -> Result<String, Error> {
    let list = base.unwrap_or("<a:effectLst/>");
    let (_, children) = parts(list)?;
    let shadow = match new {
        Some(ShadowSetting::On(s)) => {
            let kept = child(&children, "outerShdw").map(|c| c.text(list));
            let mut e = kept
                .unwrap_or(r#"<a:outerShdw algn="ctr" rotWithShape="0"/>"#)
                .to_string();
            e = props::set_root_attrs(
                &e,
                &[
                    ("blurRad", Some(s.blur.max(0).to_string())),
                    ("dist", Some(s.distance.max(0).to_string())),
                    ("dir", Some(s.direction.rem_euclid(FULL_TURN).to_string())),
                ],
            )?;
            let same_color = matches!(old, Some(ShadowSetting::On(o))
                if kept.is_some() && o.color == s.color && o.alpha == s.alpha);
            if !same_color {
                e = set_children(&e, COLORS, &color_xml(&s.color, s.alpha)?, COLORS)?;
            }
            e
        }
        _ => String::new(),
    };
    let others = children.iter().any(|c| c.local != "outerShdw");
    if new.is_none() && !others {
        return Ok(String::new());
    }
    set_children(list, &["outerShdw"], &shadow, EFFECT_ORDER)
}

// ---------------------------------------------------------------------------
// Transitions

/// The slide speeds of the first file format, in milliseconds.
const SPEEDS: [(&str, u32); 3] = [("fast", 500), ("med", 750), ("slow", 1000)];

fn speed(duration: u32) -> &'static str {
    match duration {
        0..=600 => "fast",
        601..=875 => "med",
        _ => "slow",
    }
}

const DIRECTIONS: [(&str, MoveDirection); 4] = [
    ("l", MoveDirection::Left),
    ("r", MoveDirection::Right),
    ("u", MoveDirection::Up),
    ("d", MoveDirection::Down),
];

/// The child of a slide that holds its transition.
pub(crate) fn transition_node<'a>(text: &str, children: &'a [Node]) -> Option<&'a Node> {
    children.iter().find(|c| {
        c.local == "transition"
            || (c.local == "AlternateContent" && !transitions_in(c.text(text)).is_empty())
    })
}

/// The `p:transition` elements in a transition or its alternatives.
fn transitions_in(element: &str) -> Vec<Node> {
    let Ok(tree) = xml::Tree::parse(element, 0..element.len(), "") else {
        return Vec::new();
    };
    tree.nodes
        .into_iter()
        .filter(|n| n.local == "transition")
        .collect()
}

pub(crate) fn read_transition(element: &str) -> Option<Transition> {
    // The first alternative is the one PowerPoint shows.
    let nodes = transitions_in(element);
    let node = nodes.first()?;
    let a = attrs(element, node);
    let children = xml::children(element, node, "").ok()?;
    let effect = children
        .iter()
        .find(|c| !matches!(c.local.as_str(), "sndAc" | "extLst"));
    let known = |e: &Node| {
        let ea = attrs(element, e);
        let dir = || {
            let d = xml::get(&ea, "dir").unwrap_or("l");
            DIRECTIONS.iter().find(|(n, _)| *n == d).map(|(_, d)| *d)
        };
        if e.prefix != node.prefix {
            return None;
        }
        match e.local.as_str() {
            "fade" => Some(TransitionKind::Fade {
                through_black: props::toggle(xml::get(&ea, "thruBlk")).unwrap_or(false),
            }),
            "push" => dir().map(TransitionKind::Push),
            "wipe" => dir().map(TransitionKind::Wipe),
            _ => None,
        }
    };
    let kind = match effect {
        None => TransitionKind::None,
        Some(e) => known(e).unwrap_or_else(|| TransitionKind::Other {
            name: transitions::key(element, e),
            // The sound is on its own, with an id only this slide knows.
            raw: Arc::from(without_sound(element)),
        }),
    };
    let spd = xml::get(&a, "spd").unwrap_or("fast");
    Some(Transition {
        kind,
        duration: u32v(xml::get(&a, "dur")).unwrap_or_else(|| {
            SPEEDS
                .iter()
                .find(|(n, _)| *n == spd)
                .map_or(500, |(_, d)| *d)
        }),
        on_click: props::toggle(xml::get(&a, "advClick")).unwrap_or(true),
        after: u32v(xml::get(&a, "advTm")),
        sound: None,
    })
}

/// The `p:sndAc` elements in a transition or its alternatives.
fn sounds_in(element: &str) -> Vec<Node> {
    let all = transitions_in(element).into_iter();
    let sound = |n: Node| {
        let c = xml::children(element, &n, "").ok()?;
        c.into_iter().find(|c| c.local == "sndAc")
    };
    all.filter_map(sound).collect()
}

/// The sound of a transition.
pub(crate) fn read_sound(element: &str, media_of: MediaOf) -> Option<TransitionSound> {
    let node = sounds_in(element).into_iter().next()?;
    let kids = xml::children(element, &node, "").ok()?;
    if child(&kids, "endSnd").is_some() {
        return Some(TransitionSound::Stop);
    }
    let start = child(&kids, "stSnd")?;
    let inner = xml::children(element, start, "").ok()?;
    let file = attrs(element, child(&inner, "snd")?);
    Some(TransitionSound::Play {
        name: xml::get(&file, "name").unwrap_or("Sound").to_string(),
        media: media_of(xml::get(&file, "embed")?)?,
        repeat: props::toggle(xml::get(&attrs(element, start), "loop")).unwrap_or(false),
    })
}

/// The markup of a sound, in the part whose relationships `media_id` gives.
pub(crate) fn sound_xml(sound: &TransitionSound, media_id: impl FnOnce(&str) -> String) -> String {
    match sound {
        TransitionSound::Stop => "<p:sndAc><p:endSnd/></p:sndAc>".into(),
        TransitionSound::Play {
            name,
            media,
            repeat,
        } => format!(
            r#"<p:sndAc><p:stSnd{}><p:snd r:embed="{}" name="{}"/></p:stSnd></p:sndAc>"#,
            if *repeat { r#" loop="1""# } else { "" },
            media_id(media),
            xml::escape_attr(name)
        ),
    }
}

fn without_sound(element: &str) -> String {
    let sounds = sounds_in(element).into_iter();
    xml::splice(
        element,
        sounds.map(|n| (n.range(), String::new())).collect(),
    )
}

/// The transition's markup, with that of its sound.
pub(crate) fn transition_xml(t: &Transition, sound: &str) -> Result<String, Error> {
    let mut timing = String::new();
    if !t.on_click {
        timing.push_str(r#" advClick="0""#);
    }
    if let Some(ms) = t.after {
        timing.push_str(&format!(r#" advTm="{ms}""#));
    }
    let dir = |d: &MoveDirection| {
        DIRECTIONS
            .iter()
            .find(|(_, x)| x == d)
            .map_or("l", |(n, _)| n)
    };
    let mut newer = None;
    let effect = match &t.kind {
        TransitionKind::None => String::new(),
        TransitionKind::Fade { through_black } => match through_black {
            true => r#"<p:fade thruBlk="1"/>"#.into(),
            false => "<p:fade/>".into(),
        },
        TransitionKind::Push(d) => format!(r#"<p:push dir="{}"/>"#, dir(d)),
        TransitionKind::Wipe(d) => format!(r#"<p:wipe dir="{}"/>"#, dir(d)),
        // Chosen here, it has only its key.
        TransitionKind::Other { name, raw } if raw.is_empty() => {
            let (e, space) = transitions::element(name).unwrap_or(("<p:fade/>".into(), None));
            newer = space;
            e
        }
        TransitionKind::Other { raw, .. } => return with_sound(&retime(raw, t)?, sound),
    };
    let spd = speed(t.duration);
    if let Some((prefix, space)) = newer {
        return Ok(format!(
            r#"<mc:AlternateContent xmlns:mc="{MC}"><mc:Choice xmlns:{prefix}="{space}" Requires="{prefix}"><p:transition xmlns:p14="{P14}" spd="{spd}" p14:dur="{}"{timing}>{effect}{sound}</p:transition></mc:Choice><mc:Fallback><p:transition spd="{spd}"{timing}><p:fade/>{sound}</p:transition></mc:Fallback></mc:AlternateContent>"#,
            t.duration
        ));
    }
    let plain = format!(r#"<p:transition spd="{spd}"{timing}>{effect}{sound}</p:transition>"#);
    if SPEEDS.contains(&(spd, t.duration)) {
        return Ok(plain);
    }
    Ok(format!(
        r#"<mc:AlternateContent xmlns:mc="{MC}"><mc:Choice xmlns:p14="{P14}" Requires="p14"><p:transition spd="{spd}" p14:dur="{}"{timing}>{effect}{sound}</p:transition></mc:Choice><mc:Fallback>{plain}</mc:Fallback></mc:AlternateContent>"#,
        t.duration
    ))
}

/// An effect the model does not know, with its timing changed.
fn retime(raw: &str, t: &Transition) -> Result<String, Error> {
    let silent = Transition {
        sound: None,
        ..t.clone()
    };
    if read_transition(raw) == Some(silent) {
        return Ok(raw.to_string());
    }
    let mut edits = Vec::new();
    for n in transitions_in(raw) {
        let tag = n.tag(raw);
        let mut changes = vec![
            ("spd".to_string(), Some(speed(t.duration).to_string())),
            ("advClick".into(), (!t.on_click).then(|| "0".into())),
            ("advTm".into(), t.after.map(|v| v.to_string())),
        ];
        let dur = xml::tag_attrs(tag, "")?
            .into_iter()
            .find(|(k, _)| k.ends_with(":dur"));
        if let Some((k, _)) = dur {
            changes.push((k, Some(t.duration.to_string())));
        }
        edits.push((n.start..n.tag_end, xml::set_attrs(tag, &changes, "")?));
    }
    Ok(xml::splice(raw, edits))
}

/// The sound put after the effect in each of the alternatives.
fn with_sound(element: &str, sound: &str) -> Result<String, Error> {
    if sound.is_empty() {
        return Ok(element.to_string());
    }
    let mut edits = Vec::new();
    for n in transitions_in(element) {
        let kids = xml::children(element, &n, "")?;
        if let Some(last) = kids.iter().rfind(|c| c.local != "extLst") {
            edits.push((last.end..last.end, sound.to_string()));
        }
    }
    Ok(xml::splice(element, edits))
}

// ---------------------------------------------------------------------------
// Links

/// The slide a relationship leads to.
pub(crate) fn linked_slide(id: &str, ctx: &Ctx) -> Option<SlideId> {
    let part = crate::read::rel_target(ctx.rels, ctx.part, id)?;
    ctx.slides.get(&part).copied()
}

/// The click action of a shape (`a:hlinkClick` in its `p:cNvPr`).
pub(crate) fn read_link(element: &str, ctx: &Ctx) -> Option<ShapeLink> {
    let (root, _) = parts(element).ok()?;
    let a = attrs(element, &root);
    let id = xml::get(&a, "id").unwrap_or("");
    let action = xml::get(&a, "action").unwrap_or("");
    let url = ctx
        .rels
        .iter()
        .find(|r| r.id == id && r.external)
        .and_then(|r| match action {
            "" => Some(LinkTarget::Url(r.target.clone())),
            a if actions::opens_file(a) => Some(LinkTarget::File(actions::path_of(&r.target))),
            _ => None,
        });
    let link = ShapeLink {
        target: url
            .or_else(|| linked_slide(id, ctx).map(LinkTarget::Slide))
            .or_else(|| LinkTarget::from_action(action))
            .unwrap_or_else(|| LinkTarget::Other(element.into())),
        tooltip: xml::get(&a, "tooltip").map(str::to_string),
    };
    Some(if link.check().is_ok() {
        link
    } else {
        ShapeLink::new(LinkTarget::Other(element.into()))
    })
}

/// `a:hlinkClick` for a target; empty when it leads nowhere. `rel_id` gives
/// the relationship id of an address or a slide.
pub(crate) fn link_xml(
    target: &LinkTarget,
    tooltip: Option<&str>,
    rel_id: &mut dyn FnMut(&LinkTarget) -> Option<String>,
) -> String {
    let (id, action) = match target {
        LinkTarget::Other(raw) => return raw.to_string(),
        LinkTarget::Url(_) | LinkTarget::File(_) | LinkTarget::Slide(_) => match rel_id(target) {
            Some(id) => (id, None),
            None => return String::new(),
        },
        jump => (String::new(), jump.action()),
    };
    let action = match target {
        LinkTarget::Slide(_) => Some("ppaction://hlinksldjump"),
        LinkTarget::File(_) => Some(actions::OPEN_FILE),
        _ => action,
    };
    let mut s = format!(r#"<a:hlinkClick r:id="{}""#, xml::escape_attr(&id));
    if let Some(a) = action {
        s.push_str(&format!(r#" action="{a}""#));
    }
    if let Some(t) = tooltip {
        s.push_str(&format!(r#" tooltip="{}""#, xml::escape_attr(t)));
    }
    s.push_str("/>");
    s
}

/// A shape's markup with the link in its first `p:cNvPr` replaced.
pub(crate) fn set_link(shape: &str, link: &str) -> Result<String, Error> {
    let tree = xml::Tree::parse(shape, 0..shape.len(), "")?;
    let Some(n) = tree.nodes.iter().find(|n| n.local == "cNvPr") else {
        return Ok(shape.to_string());
    };
    let new = set_children(
        n.text(shape),
        &["hlinkClick"],
        link,
        &["hlinkClick", "hlinkHover", "extLst"],
    )?;
    Ok(xml::splice(shape, vec![(n.range(), new)]))
}

#[cfg(test)]
#[path = "look_sound_tests.rs"]
mod sound_tests;
