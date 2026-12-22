//! Animations: the main sequence of a slide's `p:timing`.
//!
//! The file nests time nodes: a `p:par` per click, in it one per group of
//! effects that start together, in it one per effect, whose `presetClass`
//! and `presetID` say what it is. Effects the model does not know keep
//! their markup. Sequences other than the main one (on a click on a shape)
//! stay as they are.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ed_model::slides::{
    Animation, AnimationEffect, AnimationKind, AnimationStart, Edge, FOREVER, MAX_ANIMATIONS,
    ShapeId,
};

use crate::props::{attrs, toggle, u32v};
use crate::xml::{self, Tree};
use crate::{Error, effects};

/// Preset subtypes of the edges.
const EDGES: [(u32, Edge); 4] = [
    (1, Edge::Top),
    (2, Edge::Right),
    (4, Edge::Bottom),
    (8, Edge::Left),
];
const APPEAR: u32 = 1;
const FLY: u32 = 2;
const FADE: u32 = 10;

/// Names of other effects, to show in the list.
const NAMES: [(&str, u32, &str); 14] = [
    ("entr", 3, "Blinds"),
    ("entr", 14, "Random bars"),
    ("entr", 16, "Split"),
    ("entr", 21, "Wheel"),
    ("entr", 22, "Wipe"),
    ("entr", 23, "Zoom"),
    ("entr", 26, "Bounce"),
    ("entr", 31, "Grow and turn"),
    ("entr", 42, "Float in"),
    ("entr", 45, "Swivel"),
    ("emph", 6, "Grow or shrink"),
    ("emph", 8, "Spin"),
    ("emph", 26, "Pulse"),
    ("emph", 27, "Color pulse"),
];

fn parse(element: &str) -> Result<Tree, Error> {
    Tree::parse(element, 0..element.len(), "p:timing")
}

fn child(tree: &Tree, i: usize, local: &str) -> Option<usize> {
    let mut kids = tree.nodes[i].children.iter().copied();
    kids.find(|c| tree.nodes[*c].local == local)
}

fn number(element: &str, tree: &Tree, i: usize, name: &str) -> Option<u32> {
    u32v(xml::attr(element, &tree.nodes[i], name).as_deref())
}

/// Everything under a node, itself first.
fn under(tree: &Tree, i: usize) -> Vec<usize> {
    let mut all = vec![i];
    let mut k = 0;
    while k < all.len() {
        all.extend(&tree.nodes[all[k]].children);
        k += 1;
    }
    all
}

/// The `p:cTn` of the main sequence.
fn main_sequence(element: &str, tree: &Tree) -> Option<usize> {
    (0..tree.nodes.len()).find(|i| {
        tree.nodes[*i].local == "cTn"
            && xml::attr(element, &tree.nodes[*i], "nodeType").as_deref() == Some("mainSeq")
    })
}

/// The effects of a `p:timing`, in order. `shape` gives the shape with an id
/// in the file.
pub(crate) fn read(element: &str, shape: &HashMap<u32, ShapeId>) -> Vec<Animation> {
    let Ok(tree) = parse(element) else {
        return Vec::new();
    };
    let Some(main) = main_sequence(element, &tree) else {
        return Vec::new();
    };
    let mut inside: Vec<usize> = under(&tree, main);
    // Nodes are numbered in the order of the file.
    inside.sort_unstable();
    inside
        .into_iter()
        .filter(|i| tree.nodes[*i].local == "par")
        .filter_map(|par| {
            let node = child(&tree, par, "cTn")?;
            effect(element, &tree, par, node, shape)
        })
        .take(MAX_ANIMATIONS)
        .collect()
}

fn effect(
    element: &str,
    tree: &Tree,
    par: usize,
    node: usize,
    shape: &HashMap<u32, ShapeId>,
) -> Option<Animation> {
    let a = attrs(element, &tree.nodes[node]);
    let class = xml::get(&a, "presetClass")?;
    let all = under(tree, node);
    let target = *all.iter().find(|i| tree.nodes[**i].local == "spTgt")?;
    let shape = *shape.get(&number(element, tree, target, "spid")?)?;
    let delay_of = |i: usize| {
        let cond = child(tree, child(tree, i, "stCondLst")?, "cond")?;
        number(element, tree, cond, "delay")
    };
    // How long the parts inside take.
    let long = all[1..]
        .iter()
        .filter(|i| tree.nodes[**i].local == "cTn")
        .map(|i| {
            let long = number(element, tree, *i, "dur").unwrap_or(0);
            long.saturating_add(delay_of(*i).unwrap_or(0))
        });
    let long = long.max().unwrap_or(0);
    let preset = u32v(xml::get(&a, "presetID")).unwrap_or(0);
    let subtype = u32v(xml::get(&a, "presetSubtype")).unwrap_or(0);
    let plain = a.iter().all(|(k, _)| {
        matches!(
            k.as_str(),
            "id" | "presetID"
                | "presetClass"
                | "presetSubtype"
                | "fill"
                | "grpId"
                | "nodeType"
                | "repeatCount"
                | "autoRev"
        )
    }) && all.iter().all(|i| {
        !matches!(
            tree.nodes[*i].local.as_str(),
            "txEl" | "graphicEl" | "iterate"
        )
    });
    let edge = EDGES.iter().find(|e| e.0 == subtype).map(|e| e.1);
    let known = match (class, preset, edge) {
        _ if !plain => None,
        ("entr" | "exit", APPEAR, _) => Some(AnimationEffect::Appear),
        ("entr" | "exit", FADE, _) => Some(AnimationEffect::Fade),
        ("entr" | "exit", FLY, Some(edge)) => Some(AnimationEffect::Fly(edge)),
        _ => None,
    };
    let effect = known.unwrap_or_else(|| {
        let known = match preset {
            APPEAR => Some("Appear"),
            FLY => Some("Fly"),
            FADE => Some("Fade"),
            // Exits have the numbers of the entrances.
            _ => NAMES
                .iter()
                .find(|n| (n.0 == "emph") == (class == "emph") && n.1 == preset)
                .map(|n| n.2),
        };
        let text = all.iter().any(|i| tree.nodes[*i].local == "txEl");
        AnimationEffect::Other {
            name: match (known.unwrap_or("Effect"), text) {
                (n, true) => format!("{n}, part of the text"),
                (n, false) => n.to_string(),
            },
            raw: Arc::from(tree.nodes[par].text(element)),
        }
    });
    Some(Animation {
        shape,
        kind: match class {
            "entr" => AnimationKind::Entrance,
            "exit" => AnimationKind::Exit,
            _ => AnimationKind::Emphasis,
        },
        start: match xml::get(&a, "nodeType") {
            Some("clickEffect" | "clickPar") => AnimationStart::OnClick,
            Some("afterEffect" | "afterGroup") => AnimationStart::AfterPrevious,
            _ => AnimationStart::WithPrevious,
        },
        duration: match effect {
            AnimationEffect::Appear => 0,
            _ => long.min(3_600_000),
        },
        delay: delay_of(node).unwrap_or(0).min(3_600_000),
        repeat: match xml::get(&a, "repeatCount") {
            Some("indefinite") => FOREVER,
            v => u32v(v).unwrap_or(1000).min(100_000_000),
        },
        back: toggle(xml::get(&a, "autoRev")).unwrap_or(false),
        effect,
    })
}

/// A shape as the timing names it.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub id: u32,
    /// It has text of its own, so the file lists how that is built.
    pub text: bool,
    /// Which of the shape's builds the effect belongs to; [`write`] gives
    /// the numbers.
    pub group: u32,
}

/// The attributes for how often an effect plays.
fn repeats(a: &Animation) -> [(String, Option<String>); 2] {
    let count = match a.repeat {
        1000 => None,
        FOREVER => Some("indefinite".to_string()),
        n => Some(n.to_string()),
    };
    [
        ("repeatCount".into(), count),
        ("autoRev".into(), a.back.then(|| "1".into())),
    ]
}

struct Writer {
    next: u32,
}

impl Writer {
    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// One effect's `p:par`.
    fn effect(
        &mut self,
        a: &Animation,
        to: Target,
        start: AnimationStart,
    ) -> Result<String, Error> {
        let node = match start {
            AnimationStart::OnClick => "clickEffect",
            AnimationStart::WithPrevious => "withEffect",
            AnimationStart::AfterPrevious => "afterEffect",
        };
        if let AnimationEffect::Other { raw, .. } = &a.effect {
            return self.raw_effect(raw, to, node, a);
        }
        let (preset, subtype) = match &a.effect {
            AnimationEffect::Fade => (FADE, 0),
            AnimationEffect::Fly(edge) => {
                let s = EDGES.iter().find(|e| e.1 == *edge).map_or(4, |e| e.0);
                (FLY, s)
            }
            _ => (APPEAR, 0),
        };
        let exit = a.kind == AnimationKind::Exit;
        let class = if exit { "exit" } else { "entr" };
        let group = match to.text {
            true => format!(r#" grpId="{}""#, to.group),
            false => String::new(),
        };
        let again: String = repeats(a)
            .into_iter()
            .filter_map(|(name, v)| Some(format!(r#" {name}="{}""#, v?)))
            .collect();
        let mut s = format!(
            r#"<p:par><p:cTn id="{}" presetID="{preset}" presetClass="{class}" presetSubtype="{subtype}"{again} fill="hold"{group} nodeType="{node}"><p:stCondLst><p:cond delay="{}"/></p:stCondLst><p:childTnLst>"#,
            self.id(),
            a.delay
        );
        let target = format!(r#"<p:tgtEl><p:spTgt spid="{}"/></p:tgtEl>"#, to.id);
        let dur = a.duration.max(1);
        let set = |this: &mut Self, value: &str, delay: u32| {
            format!(
                r#"<p:set><p:cBhvr><p:cTn id="{}" dur="1" fill="hold"><p:stCondLst><p:cond delay="{delay}"/></p:stCondLst></p:cTn>{target}<p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="{value}"/></p:to></p:set>"#,
                this.id()
            )
        };
        if !exit {
            s.push_str(&set(self, "visible", 0));
        }
        let mut moves = String::new();
        match &a.effect {
            AnimationEffect::Fade => moves.push_str(&format!(
                r#"<p:animEffect transition="{}" filter="fade"><p:cBhvr><p:cTn id="{}" dur="{dur}"/>{target}</p:cBhvr></p:animEffect>"#,
                if exit { "out" } else { "in" },
                self.id()
            )),
            AnimationEffect::Fly(edge) => {
                let (x, y) = match edge {
                    Edge::Left => ("0-#ppt_w/2", "#ppt_y"),
                    Edge::Right => ("1+#ppt_w/2", "#ppt_y"),
                    Edge::Top => ("#ppt_x", "0-#ppt_h/2"),
                    Edge::Bottom => ("#ppt_x", "1+#ppt_h/2"),
                };
                for (name, away, home) in [("ppt_x", x, "#ppt_x"), ("ppt_y", y, "#ppt_y")] {
                    // On the way out the file names the values without `#`.
                    let (from, to) = if exit {
                        (home.replace('#', ""), away.replace('#', ""))
                    } else {
                        (away.to_string(), home.to_string())
                    };
                    let additive = if exit { "" } else { r#" additive="base""# };
                    let hold = if exit { "" } else { r#" fill="hold""# };
                    moves.push_str(&format!(
                        r#"<p:anim calcmode="lin" valueType="num"><p:cBhvr{additive}><p:cTn id="{}" dur="{dur}"{hold}/>{target}<p:attrNameLst><p:attrName>{name}</p:attrName></p:attrNameLst></p:cBhvr><p:tavLst><p:tav tm="0"><p:val><p:strVal val="{from}"/></p:val></p:tav><p:tav tm="100000"><p:val><p:strVal val="{to}"/></p:val></p:tav></p:tavLst></p:anim>"#,
                        self.id()
                    ));
                }
            }
            _ => {}
        }
        // Out: the movement first, then it goes. In: there first, then moved.
        s.push_str(&moves);
        if exit {
            let hide = if a.effect == AnimationEffect::Appear {
                0
            } else {
                dur - 1
            };
            s.push_str(&set(self, "hidden", hide));
        }
        s.push_str("</p:childTnLst></p:cTn></p:par>");
        Ok(s)
    }

    /// An unknown effect with new ids, its shape and its start put in.
    fn raw_effect(
        &mut self,
        raw: &str,
        to: Target,
        node: &str,
        a: &Animation,
    ) -> Result<String, Error> {
        let long = effects::effect(raw).map_or(0, |e| e.long);
        let longer;
        let raw = if long == 0 || long == a.duration {
            raw
        } else {
            longer = effects::stretch(raw, f64::from(a.duration) / f64::from(long))?;
            longer.as_str()
        };
        let part = is_part(raw);
        let tree = parse(raw)?;
        let mut edits = Vec::new();
        let first = tree.nodes.iter().position(|n| n.local == "cTn");
        let cond = first
            .and_then(|i| child(&tree, i, "stCondLst"))
            .and_then(|i| child(&tree, i, "cond"));
        for (i, n) in tree.nodes.iter().enumerate() {
            let changes = match n.local.as_str() {
                "cTn" => {
                    let mut c = vec![("id".to_string(), Some(self.id().to_string()))];
                    if Some(i) == first {
                        c.push(("nodeType".into(), Some(node.into())));
                        c.extend(repeats(a));
                        // What the shape's own build is for.
                        if to.text && !part {
                            c.push(("grpId".into(), Some(to.group.to_string())));
                        }
                    }
                    c
                }
                "spTgt" => vec![("spid".to_string(), Some(to.id.to_string()))],
                "cond" if Some(i) == cond => vec![("delay".into(), Some(a.delay.to_string()))],
                _ => continue,
            };
            edits.push((
                n.start..n.tag_end,
                xml::set_attrs(n.tag(raw), &changes, "")?,
            ));
        }
        Ok(xml::splice(raw, edits))
    }

    /// The steps of the main sequence, whose node has the id `main`.
    fn steps(&mut self, list: &[(&Animation, Target)], main: u32) -> Result<String, Error> {
        let mut out = String::new();
        let mut i = 0;
        while i < list.len() {
            let click = list[i].0.start == AnimationStart::OnClick;
            let len = list[i + 1..]
                .iter()
                .take_while(|a| a.0.start != AnimationStart::OnClick)
                .count();
            // The first step may start by itself with the slide.
            let begin = if click {
                String::new()
            } else {
                format!(r#"<p:cond evt="onBegin" delay="0"><p:tn val="{main}"/></p:cond>"#)
            };
            out.push_str(&format!(
                r#"<p:par><p:cTn id="{}" fill="hold"><p:stCondLst><p:cond delay="indefinite"/>{begin}</p:stCondLst><p:childTnLst>"#,
                self.id()
            ));
            let (mut from, mut end) = (0u32, 0u32);
            for (k, (a, to)) in list[i..=i + len].iter().enumerate() {
                let new = k == 0 || a.start == AnimationStart::AfterPrevious;
                if new {
                    if k > 0 {
                        out.push_str("</p:childTnLst></p:cTn></p:par>");
                    }
                    from = end;
                    out.push_str(&format!(
                        r#"<p:par><p:cTn id="{}" fill="hold"><p:stCondLst><p:cond delay="{from}"/></p:stCondLst><p:childTnLst>"#,
                        self.id()
                    ));
                }
                let long = from.saturating_add(a.delay).saturating_add(a.length());
                end = end.max(long);
                out.push_str(&self.effect(a, *to, a.start)?);
            }
            out.push_str("</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>");
            i += len + 1;
        }
        Ok(out)
    }

    fn sequence(&mut self, list: &[(&Animation, Target)]) -> Result<String, Error> {
        let main = self.id();
        let steps = self.steps(list, main)?;
        let turn = |list: &str, event: &str| {
            format!(
                r#"<p:{list}><p:cond evt="{event}" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:{list}>"#
            )
        };
        Ok(format!(
            r#"<p:seq concurrent="1" nextAc="seek"><p:cTn id="{main}" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{steps}</p:childTnLst></p:cTn>{}{}</p:seq>"#,
            turn("prevCondLst", "onPrev"),
            turn("nextCondLst", "onNext")
        ))
    }
}

/// Whether an effect is for some of a shape's text, or only for what is
/// behind it.
fn is_part(raw: &str) -> bool {
    raw.contains("<p:txEl>") || raw.contains("<p:bg/>")
}

/// Which build an effect on a part of a shape belongs to in its markup.
fn part_group(a: &Animation) -> Option<u32> {
    let AnimationEffect::Other { raw, .. } = &a.effect else {
        return None;
    };
    if !is_part(raw) {
        return None;
    }
    let tree = parse(raw).ok()?;
    let first = tree.nodes.iter().position(|n| n.local == "cTn")?;
    Some(number(raw, &tree, first, "grpId").unwrap_or(0))
}

/// Gives every effect on a whole shape with text a build of its own:
/// PowerPoint drops the second effect with the same number.
fn grouped<'a>(list: &[(&'a Animation, Target)]) -> Vec<(&'a Animation, Target)> {
    let parts = list.iter().map(|(a, to)| Some((to.id, part_group(a)?)));
    let parts: Vec<Option<(u32, u32)>> = parts.collect();
    let mut used: HashSet<(u32, u32)> = parts.iter().flatten().copied().collect();
    let mut next: HashMap<u32, u32> = HashMap::new();
    let mut out = Vec::with_capacity(list.len());
    for ((a, to), part) in list.iter().zip(&parts) {
        let group = part.map_or_else(
            || {
                let n = next.entry(to.id).or_default();
                while !used.insert((to.id, *n)) {
                    *n += 1;
                }
                *n
            },
            |p| p.1,
        );
        out.push((*a, Target { group, ..*to }));
    }
    out
}

/// The builds of the animated shapes, as they were where there are such.
fn builds(old: Option<(&str, &Tree)>, list: &[(&Animation, Target)]) -> String {
    let animated: HashSet<u32> = list.iter().map(|a| a.1.id).collect();
    let mut had: BTreeMap<(u32, u32), &str> = BTreeMap::new();
    if let Some((element, tree)) = old
        && let Some(all) = tree.nodes.iter().position(|n| n.local == "bldLst")
    {
        for i in &tree.nodes[all].children {
            if let Some(id) = number(element, tree, *i, "spid")
                && animated.contains(&id)
            {
                let group = number(element, tree, *i, "grpId").unwrap_or(0);
                had.insert((id, group), tree.nodes[*i].text(element));
            }
        }
    }
    let mut out: BTreeMap<(u32, u32), String> = BTreeMap::new();
    // Those of charts and other frames, which are not numbered here.
    for (key, text) in &had {
        if !text.starts_with("<p:bldP ") {
            out.insert(*key, text.to_string());
        }
    }
    for (a, to) in list.iter().filter(|a| a.1.text) {
        let key = (to.id, to.group);
        let part = part_group(a).is_some();
        let own = had.get(&key).filter(|t| t.contains("build=") == part);
        let new = if part { "build=\"p\"" } else { "animBg=\"1\"" };
        out.entry(key).or_insert_with(|| match own {
            Some(text) => text.to_string(),
            None => format!(r#"<p:bldP spid="{}" grpId="{}" {new}/>"#, key.0, key.1),
        });
    }
    if out.is_empty() {
        return String::new();
    }
    let out: String = out.into_values().collect();
    format!("<p:bldLst>{out}</p:bldLst>")
}

/// `p:timing` with these effects as its main sequence. `old` is what the
/// slide has now. Empty when nothing is left.
pub(crate) fn write(old: Option<&str>, list: &[(&Animation, Target)]) -> Result<String, Error> {
    let tree = old.map(parse).transpose()?;
    let old = old.zip(tree.as_ref());
    let list = &grouped(list);
    let highest = old.map_or(0, |(element, tree)| {
        (0..tree.nodes.len())
            .filter(|i| tree.nodes[*i].local == "cTn")
            .filter_map(|i| number(element, tree, i, "id"))
            .max()
            .unwrap_or(0)
    });
    let mut w = Writer {
        // Ids need only differ; a damaged file must not run them over.
        next: if highest > u32::MAX / 2 { 0 } else { highest },
    };
    let root_list = old.and_then(|(element, tree)| {
        let root = (0..tree.nodes.len()).find(|i| {
            tree.nodes[*i].local == "cTn"
                && xml::attr(element, &tree.nodes[*i], "nodeType").as_deref() == Some("tmRoot")
        })?;
        child(tree, root, "childTnLst")
    });
    let builds = builds(old, list);
    let (Some((element, tree)), Some(root_list)) = (old, root_list) else {
        if list.is_empty() {
            return Ok(old.map_or(String::new(), |o| o.0.to_string()));
        }
        let root = w.id();
        let sequence = w.sequence(list)?;
        return Ok(format!(
            r#"<p:timing><p:tnLst><p:par><p:cTn id="{root}" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>{sequence}</p:childTnLst></p:cTn></p:par></p:tnLst>{builds}</p:timing>"#
        ));
    };
    let main = tree.nodes[root_list].children.iter().copied().find(|i| {
        let node = child(tree, *i, "cTn").map(|c| &tree.nodes[c]);
        node.is_some_and(|c| xml::attr(element, c, "nodeType").as_deref() == Some("mainSeq"))
    });
    let others = tree.nodes[root_list].children.len() - usize::from(main.is_some());
    if list.is_empty() && others == 0 {
        return Ok(String::new());
    }
    let sequence = if list.is_empty() {
        String::new()
    } else {
        w.sequence(list)?
    };
    let start = tree.nodes[root_list].tag_end;
    let mut edits = vec![(
        main.map_or(start..start, |i| tree.nodes[i].range()),
        sequence,
    )];
    match tree.nodes.iter().find(|n| n.local == "bldLst") {
        Some(b) => edits.push((b.range(), builds)),
        None => {
            if let Some(n) = tree.nodes.iter().find(|n| n.local == "tnLst") {
                edits.push((n.end..n.end, builds));
            }
        }
    }
    Ok(xml::splice(element, edits))
}
