//! Videos and sounds: what a picture's `p:nvPr` says of its clip, and the
//! `p:video` and `p:audio` of the slide's `p:timing` that say how it plays.

use std::collections::{HashMap, HashSet};

use ed_model::slides::{Clip, ClipSource, ShapeId};

use crate::anim::{number, parse, root_list, under};
use crate::props::{Ctx, attrs, parts, toggle, u32v};
use crate::shapes::MediaOf;
use crate::xml::{self, Node};
use crate::{Error, actions};

/// The link of the picture of a clip.
pub(crate) const ACTION: &str = "ppaction://media";
const EXTENSION: &str = "{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}";
const FILES: [&str; 5] = [
    "videoFile",
    "quickTimeFile",
    "audioFile",
    "wavAudioFile",
    "audioCd",
];

/// The relationships of a clip: as `videoFile` or `audioFile` names it, and
/// as its extension does.
pub(crate) type Ids = [String; 2];

/// Milliseconds, which may have a fraction in the file.
fn time(v: Option<&str>) -> u32 {
    v.and_then(|v| v.parse::<f64>().ok())
        .map_or(0, |v| v.round() as u32)
}

fn extensions(element: &str) -> Vec<Node> {
    let Ok((_, children)) = parts(element) else {
        return Vec::new();
    };
    let list = children.iter().find(|c| c.local == "extLst");
    list.and_then(|l| xml::children(element, l, "").ok())
        .unwrap_or_default()
}

fn is_ours(element: &str, extension: &Node) -> bool {
    xml::attr(element, extension, "uri").is_some_and(|u| u.eq_ignore_ascii_case(EXTENSION))
}

/// The `p14:media` of a `p:nvPr`.
fn media_node(element: &str) -> Option<Node> {
    let all = extensions(element);
    let own = all.iter().find(|e| is_ours(element, e))?;
    let inside = xml::children(element, own, "").ok()?;
    inside.into_iter().find(|n| n.local == "media")
}

/// The clip in a `p:nvPr`.
pub(crate) fn read(element: &str, ctx: &Ctx, media_of: MediaOf) -> Option<Clip> {
    let (_, children) = parts(element).ok()?;
    let file = children.iter().find(|c| FILES.contains(&c.local.as_str()));
    let media = media_node(element);
    let source = |node: &Node| {
        let a = attrs(element, node);
        ["embed", "link"].iter().find_map(|name| {
            let id = xml::get(&a, name)?;
            let inside = media_of(id).map(ClipSource::Inside);
            inside.or_else(|| {
                let r = ctx.rels.iter().find(|r| r.id == id && r.external)?;
                // What stands there when only the extension has the file.
                let known = !r.target.eq_ignore_ascii_case("NULL");
                known.then(|| ClipSource::Linked(actions::path_of(&r.target)))
            })
        })
    };
    let from = media.as_ref().and_then(source);
    let from = from.or_else(|| file.and_then(source))?;
    let sound = file.is_some_and(|f| f.local.contains("udio"));
    let mut clip = Clip::new(sound, from);
    let inside = media.and_then(|m| xml::children(element, &m, "").ok());
    for n in inside.unwrap_or_default() {
        let a = attrs(element, &n);
        match n.local.as_str() {
            "trim" => clip.cut = [time(xml::get(&a, "st")), time(xml::get(&a, "end"))],
            "fade" => clip.fade = [time(xml::get(&a, "in")), time(xml::get(&a, "out"))],
            _ => {}
        }
    }
    Some(clip)
}

/// The markup of a clip in `p:nvPr`: the file, and the extension.
fn markup(clip: &Clip, ids: &Ids, more: &str) -> (String, String) {
    let name = if clip.sound { "audioFile" } else { "videoFile" };
    let file = format!(r#"<a:{name} r:link="{}"/>"#, xml::escape_attr(&ids[0]));
    let pair = |tag: &str, names: [&str; 2], v: [u32; 2]| {
        let one = |i: usize| match v[i] {
            0 => String::new(),
            ms => format!(r#" {}="{ms}""#, names[i]),
        };
        match v {
            [0, 0] => String::new(),
            _ => format!("<p14:{tag}{}{}/>", one(0), one(1)),
        }
    };
    let how = match clip.source {
        ClipSource::Inside(_) => "embed",
        ClipSource::Linked(_) => "link",
    };
    let extension = format!(
        r#"<p:ext uri="{EXTENSION}"><p14:media xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" r:{how}="{}">{}{}{more}</p14:media></p:ext>"#,
        xml::escape_attr(&ids[1]),
        pair("trim", ["st", "end"], clip.cut),
        pair("fade", ["in", "out"], clip.fade),
    );
    (file, extension)
}

/// A `p:nvPr` with this clip in place of the one it has; an empty `p:nvPr`
/// for a new picture.
pub(crate) fn write(element: &str, clip: &Clip, ids: &Ids) -> Result<String, Error> {
    let (root, children) = parts(element)?;
    // Bookmarks and the like stay.
    let media = media_node(element);
    let inside = media.map(|m| xml::children(element, &m, "")).transpose()?;
    let more: String = inside
        .iter()
        .flatten()
        .filter(|n| !matches!(n.local.as_str(), "trim" | "fade"))
        .map(|n| n.text(element))
        .collect();
    let (file, extension) = markup(clip, ids, &more);
    let mut out = xml::open_tag(root.tag(element));
    let place = children.iter().filter(|c| c.local == "ph");
    out.extend(place.map(|c| c.text(element)));
    out.push_str(&file);
    let rest = children
        .iter()
        .filter(|c| !matches!(c.local.as_str(), "ph" | "extLst"));
    let rest = rest.filter(|c| !FILES.contains(&c.local.as_str()));
    out.extend(rest.map(|c| c.text(element)));
    out.push_str("<p:extLst>");
    out.push_str(&extension);
    let others = extensions(element);
    let others = others.iter().filter(|e| !is_ours(element, e));
    out.extend(others.map(|e| e.text(element)));
    out.push_str("</p:extLst></p:nvPr>");
    Ok(out)
}

/// Whether two clips are the same in `p:nvPr`.
pub(crate) fn same_file(a: &Clip, b: &Clip) -> bool {
    (a.sound, &a.source, a.cut, a.fade) == (b.sound, &b.source, b.cut, b.fade)
}

/// Takes over how `from` plays, which the slide's timing says.
fn play_like(to: &mut Clip, from: &Clip) {
    *to = Clip {
        sound: to.sound,
        source: to.source.clone(),
        cut: to.cut,
        fade: to.fade,
        ..from.clone()
    };
}

/// The `p:video` and `p:audio` of a `p:timing`: where each is, the shape's id
/// in the file, and how it plays, as a clip without a file.
fn players(element: &str, tree: &xml::Tree) -> Vec<(usize, u32, Clip)> {
    let Some(list) = root_list(element, tree) else {
        return Vec::new();
    };
    let all = tree.nodes[list].children.iter().copied();
    let all = all.filter(|i| matches!(tree.nodes[*i].local.as_str(), "video" | "audio"));
    let one = |i: usize| {
        let inside = under(tree, i);
        let find = |local: &str| {
            inside
                .iter()
                .copied()
                .find(|n| tree.nodes[*n].local == local)
        };
        let shape = number(element, tree, find("spTgt")?, "spid")?;
        let node = attrs(element, &tree.nodes[find("cMediaNode")?]);
        let time = attrs(element, &tree.nodes[find("cTn")?]);
        let sound = tree.nodes[i].local == "audio";
        let mut clip = Clip::new(sound, ClipSource::Linked(String::new()));
        let own = attrs(element, &tree.nodes[i]);
        clip.volume = u32v(xml::get(&node, "vol")).unwrap_or(50_000).min(100_000);
        clip.mute = toggle(xml::get(&node, "mute")).unwrap_or(false);
        clip.hide = toggle(xml::get(&node, "showWhenStopped")) == Some(false);
        clip.slides = u32v(xml::get(&node, "numSld")).unwrap_or(1).clamp(1, 999);
        clip.repeat = xml::get(&time, "repeatCount") == Some("indefinite");
        clip.full_screen = toggle(xml::get(&own, "fullScrn")).unwrap_or(false);
        clip.narration = sound && toggle(xml::get(&own, "isNarration")).unwrap_or(false);
        Some((i, shape, clip))
    };
    all.filter_map(one).collect()
}

/// How the clips of a slide play, by shape.
pub(crate) fn read_timing(element: &str, ids: &HashMap<u32, ShapeId>) -> HashMap<ShapeId, Clip> {
    let Ok(tree) = parse(element) else {
        return HashMap::new();
    };
    let all = players(element, &tree).into_iter();
    all.filter_map(|(_, id, clip)| Some((*ids.get(&id)?, clip)))
        .collect()
}

/// A clip that plays as the slide's timing says.
pub(crate) fn played(clip: &Clip, how: &Clip) -> Clip {
    let mut clip = clip.clone();
    play_like(&mut clip, how);
    clip
}

fn player(clip: &Clip, shape: u32, id: u32) -> String {
    let flag = |on: bool, text: &'static str| if on { text } else { "" };
    let kind = if clip.sound { "audio" } else { "video" };
    let full = flag(clip.full_screen && !clip.sound, r#" fullScrn="1""#);
    let said = flag(clip.narration && clip.sound, r#" isNarration="1""#);
    let mute = flag(clip.mute, r#" mute="1""#);
    let hide = flag(clip.hide, r#" showWhenStopped="0""#);
    let slides = match clip.slides {
        1 => String::new(),
        n => format!(r#" numSld="{n}""#),
    };
    let repeat = flag(clip.repeat, r#" repeatCount="indefinite""#);
    let end = match clip.sound {
        true => {
            r#"<p:endCondLst><p:cond evt="onStopAudio" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:endCondLst>"#
        }
        false => "",
    };
    format!(
        r#"<p:{kind}{full}{said}><p:cMediaNode vol="{}"{mute}{slides}{hide}><p:cTn id="{id}"{repeat} fill="hold" display="0"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst>{end}</p:cTn><p:tgtEl><p:spTgt spid="{shape}"/></p:tgtEl></p:cMediaNode></p:{kind}>"#,
        clip.volume,
    )
}

/// `p:timing` with a player for each of these clips, by the shape's id in
/// the file, and none for the shapes in `gone`. Empty when nothing is left.
pub(crate) fn write_timing(
    element: String,
    clips: &[(u32, &Clip)],
    gone: &HashSet<u32>,
) -> Result<String, Error> {
    if element.is_empty() {
        if clips.is_empty() {
            return Ok(element);
        }
        let all = clips.iter().zip(2..);
        let all: String = all.map(|((shape, c), id)| player(c, *shape, id)).collect();
        return Ok(format!(
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>{all}</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
        ));
    }
    let tree = parse(&element)?;
    let Some(list) = root_list(&element, &tree) else {
        return Ok(element);
    };
    let ids = (0..tree.nodes.len()).filter(|i| tree.nodes[*i].local == "cTn");
    let ids = ids.filter_map(|i| number(&element, &tree, i, "id"));
    let highest = ids.max().unwrap_or(0);
    let mut next = if highest > u32::MAX / 2 { 0 } else { highest };
    let mut id = || {
        next += 1;
        next
    };
    let mut left = tree.nodes[list].children.len();
    let mut edits = Vec::new();
    let mut seen = HashSet::new();
    for (i, shape, how) in players(&element, &tree) {
        let range = tree.nodes[i].range();
        match clips.iter().find(|c| c.0 == shape) {
            Some((_, clip)) if seen.insert(shape) => {
                if how.sound != clip.sound || played(clip, &how) != **clip {
                    edits.push((range, player(clip, shape, id())));
                }
            }
            None if !gone.contains(&shape) => {}
            _ => {
                left -= 1;
                edits.push((range, String::new()));
            }
        }
    }
    let new = clips.iter().filter(|c| !seen.contains(&c.0));
    let new: String = new.map(|(shape, c)| player(c, *shape, id())).collect();
    if left == 0 && new.is_empty() {
        return Ok(String::new());
    }
    if !new.is_empty() {
        let end = tree.nodes[list].inner_end;
        edits.push((end..end, new));
    }
    Ok(xml::splice(&element, edits))
}

#[cfg(test)]
#[path = "clips_tests.rs"]
mod tests;
