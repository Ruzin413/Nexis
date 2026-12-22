//! What an effect's markup does, for whoever plays it, and the markup of
//! the effects PowerPoint knows, to put them on a shape.

use std::collections::HashMap;
use std::sync::LazyLock;

use ed_model::doc::{Color, Theme};
use ed_model::slides::{AnimationKind, ColorMap};

use crate::props::{self, Ctx};
use crate::xml::{self, Tree};

/// Parts of one effect that are read; a damaged file may have any number.
const MOST_TRACKS: usize = 300;
const MOST_KEYS: usize = 200;

/// The look of a shape that a track changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
    /// The middle, in widths and heights of the slide.
    X,
    Y,
    /// In widths and heights of the slide.
    Width,
    Height,
    /// Degrees, clockwise.
    Turn,
    Shear,
    Opacity,
    Fill,
    Line,
    Text,
    Visible,
}

/// A value on the way, at a part of the time from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub at: f32,
    /// A number or a formula with the shape's place and size in it.
    pub value: String,
    /// Uses the value as `$`.
    pub formula: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToColor {
    To(Color),
    /// Degrees around the color circle, and parts of full saturation and
    /// lightness, to add.
    By(f32, f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Set(Trait, String),
    Keys {
        of: Trait,
        keys: Vec<Key>,
        /// Jumps from key to key.
        steps: bool,
    },
    Color(Trait, ToColor),
    /// Shows a part of the shape: the name of a mask, and whether the shape
    /// goes.
    Mask {
        filter: String,
        out: bool,
    },
    /// Points in widths and heights of the slide from where the shape is.
    Path(Vec<(f32, f32)>),
    /// Times as wide and high.
    Scale {
        from: (f32, f32),
        to: (f32, f32),
    },
    /// Degrees.
    Turn {
        from: f32,
        to: f32,
    },
}

/// One change of a shape and when it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Milliseconds after the effect begins.
    pub from: u32,
    /// Milliseconds one run takes.
    pub long: u32,
    pub times: f32,
    /// Every run goes there and back.
    pub back: bool,
    /// Parts of the time it gets faster and slower.
    pub accel: f32,
    pub decel: f32,
    /// Bends the time: pairs of when and how far.
    pub bend: Vec<(f32, f32)>,
    /// The change stays when it is over.
    pub stays: bool,
    pub act: Act,
}

/// An effect as its markup describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub tracks: Vec<Track>,
    /// Milliseconds the longest track takes once.
    pub long: u32,
    /// How often all of it runs; infinite until something else happens.
    pub times: f32,
    pub back: bool,
    pub stays: bool,
}

fn number(v: Option<&str>) -> Option<f32> {
    v?.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// A number in thousandths, `indefinite` as infinite.
fn times(v: Option<&str>) -> f32 {
    match v {
        Some("indefinite") => f32::INFINITY,
        v => number(v).map_or(1.0, |v| (v / 1000.0).clamp(0.0, 100_000.0)),
    }
}

fn yes(v: Option<&str>) -> bool {
    matches!(v, Some("1" | "true"))
}

struct Reader<'a> {
    text: &'a str,
    tree: &'a Tree,
}

impl Reader<'_> {
    fn child(&self, i: usize, local: &str) -> Option<usize> {
        let mut kids = self.tree.nodes[i].children.iter().copied();
        kids.find(|c| self.tree.nodes[*c].local == local)
    }

    fn attr(&self, i: usize, name: &str) -> Option<String> {
        xml::attr(self.text, &self.tree.nodes[i], name)
    }

    fn delay(&self, time: usize) -> u32 {
        let cond = self.child(time, "stCondLst");
        let cond = cond.and_then(|i| self.child(i, "cond"));
        let delay = cond.and_then(|i| self.attr(i, "delay"));
        delay.and_then(|d| d.parse().ok()).unwrap_or(0)
    }

    fn pair(&self, i: usize, local: &str) -> Option<(f32, f32)> {
        let c = self.child(i, local)?;
        let part = |name| number(self.attr(c, name).as_deref()).map(|v| v / 100_000.0);
        Some((part("x")?, part("y")?))
    }

    /// The one value inside a `p:to`, `p:from` or `p:val`.
    fn value(&self, i: usize) -> Option<String> {
        let inside = *self.tree.nodes[i].children.first()?;
        self.attr(inside, "val")
    }

    fn color(&self, i: usize, by: bool) -> Option<ToColor> {
        let inside = *self.tree.nodes[i].children.first()?;
        if by {
            let part = |name| number(self.attr(inside, name).as_deref()).unwrap_or(0.0);
            return (self.tree.nodes[inside].local == "hsl").then(|| {
                ToColor::By(
                    part("h") / 60_000.0,
                    part("s") / 100_000.0,
                    part("l") / 100_000.0,
                )
            });
        }
        let text = self.tree.nodes[inside].text(self.text);
        let ctx = Ctx {
            theme: &Theme::default(),
            map: ColorMap::default(),
            rels: &[],
            part: "",
            slides: &HashMap::new(),
        };
        props::read_color(text, &ctx).map(ToColor::To)
    }

    fn act(&self, i: usize, behavior: usize) -> Option<Act> {
        let name = self
            .child(behavior, "attrNameLst")
            .and_then(|l| self.child(l, "attrName"))
            .and_then(|n| xml::text_in(self.text, self.tree.nodes[n].inner(), "").ok());
        let of = name.as_deref().and_then(|n| {
            Some(match n.trim() {
                "ppt_x" => Trait::X,
                "ppt_y" => Trait::Y,
                "ppt_w" => Trait::Width,
                "ppt_h" => Trait::Height,
                "r" | "style.rotation" => Trait::Turn,
                "xshear" => Trait::Shear,
                "style.opacity" => Trait::Opacity,
                "fillcolor" | "fillColor" => Trait::Fill,
                "stroke.color" => Trait::Line,
                "style.color" => Trait::Text,
                "style.visibility" => Trait::Visible,
                _ => return None,
            })
        });
        match self.tree.nodes[i].local.as_str() {
            "set" => {
                let to = self.child(i, "to")?;
                match of? {
                    of @ (Trait::Fill | Trait::Line | Trait::Text) => {
                        Some(Act::Color(of, self.color(to, false)?))
                    }
                    of => Some(Act::Set(of, self.value(to)?)),
                }
            }
            "anim" => {
                let steps = self.attr(i, "calcmode").as_deref() == Some("discrete");
                if let Some(list) = self.child(i, "tavLst") {
                    let kids = &self.tree.nodes[list].children;
                    let keys = kids.iter().take(MOST_KEYS).filter_map(|k| {
                        let at = number(self.attr(*k, "tm").as_deref())? / 100_000.0;
                        let value = self.child(*k, "val").and_then(|v| self.value(v))?;
                        let formula = self.attr(*k, "fmla").filter(|f| !f.is_empty());
                        Some(Key { at, value, formula })
                    });
                    let keys: Vec<Key> = keys.collect();
                    return (!keys.is_empty()).then_some(Act::Keys {
                        of: of?,
                        keys,
                        steps,
                    });
                }
                let of = of?;
                let now = match of {
                    Trait::X => "ppt_x",
                    Trait::Y => "ppt_y",
                    Trait::Width => "ppt_w",
                    Trait::Height => "ppt_h",
                    _ => "0",
                };
                let from = self.attr(i, "from").unwrap_or_else(|| now.to_string());
                let to = match (self.attr(i, "to"), self.attr(i, "by")) {
                    (Some(to), _) => to,
                    (_, Some(by)) => format!("({from})+({by})"),
                    _ => return None,
                };
                let key = |at, value| Key {
                    at,
                    value,
                    formula: None,
                };
                Some(Act::Keys {
                    of,
                    keys: vec![key(0.0, from), key(1.0, to)],
                    steps,
                })
            }
            "animClr" => {
                let to = self.child(i, "to").and_then(|c| self.color(c, false));
                let by = || self.child(i, "by").and_then(|c| self.color(c, true));
                Some(Act::Color(of?, to.or_else(by)?))
            }
            "animEffect" => {
                let filter = self.attr(i, "filter")?;
                if filter.starts_with("image") {
                    return None;
                }
                Some(Act::Mask {
                    filter,
                    out: self.attr(i, "transition").as_deref() == Some("out"),
                })
            }
            "animMotion" => {
                if let Some(path) = self.attr(i, "path") {
                    return Some(Act::Path(path_points(&path)));
                }
                let from = self.pair(i, "from").unwrap_or((0.0, 0.0));
                let to = self.pair(i, "to").or_else(|| self.pair(i, "by"))?;
                Some(Act::Path(vec![from, to]))
            }
            "animScale" => {
                let from = self.pair(i, "from").unwrap_or((1.0, 1.0));
                let by = || {
                    let by = self.pair(i, "by")?;
                    Some((from.0 * by.0, from.1 * by.1))
                };
                let to = self.pair(i, "to").or_else(by)?;
                Some(Act::Scale { from, to })
            }
            "animRot" => {
                let degrees = |n| number(self.attr(i, n).as_deref()).map(|v| v / 60_000.0);
                let from = degrees("from").unwrap_or(0.0);
                let to = degrees("to").or_else(|| degrees("by").map(|by| from + by))?;
                Some(Act::Turn { from, to })
            }
            _ => None,
        }
    }

    fn track(&self, i: usize, wait: u32, outer: bool) -> Option<Track> {
        let behavior = self.child(i, "cBhvr")?;
        let time = self.child(behavior, "cTn")?;
        let part = |name| {
            let v = number(self.attr(time, name).as_deref()).unwrap_or(0.0);
            (v / 100_000.0).clamp(0.0, 1.0)
        };
        let bend = self.attr(time, "tmFilter").unwrap_or_default();
        let bend = bend.split(';').take(MOST_KEYS).filter_map(|p| {
            let (a, b) = p.split_once(',')?;
            Some((number(Some(a))?, number(Some(b))?))
        });
        let act = self.act(i, behavior)?;
        let dur = self.attr(time, "dur");
        let endless = dur.as_deref() == Some("indefinite");
        let fill = self.attr(time, "fill");
        Some(Track {
            from: wait.saturating_add(self.delay(time)).min(3_600_000),
            long: dur.and_then(|d| d.parse().ok()).unwrap_or(0).min(3_600_000),
            times: times(self.attr(time, "repeatCount").as_deref()),
            back: yes(self.attr(time, "autoRev").as_deref()),
            accel: part("accel"),
            decel: part("decel"),
            bend: bend.collect(),
            // Without a word it is as the effect around it.
            stays: endless || fill.map_or(outer, |f| f == "hold" || f == "freeze"),
            act,
        })
    }
}

/// What the markup of one effect does; `None` when it cannot be read.
pub fn effect(raw: &str) -> Option<Effect> {
    let tree = Tree::parse(raw, 0..raw.len(), "").ok()?;
    let r = Reader {
        text: raw,
        tree: &tree,
    };
    let time = tree.nodes.iter().position(|n| n.local == "cTn")?;
    let stays = matches!(r.attr(time, "fill").as_deref(), Some("hold" | "freeze"));
    let mut tracks = Vec::new();
    // Groups of tracks may stand inside each other.
    let mut open = vec![(time, 0u32, 0)];
    while let Some((group, wait, depth)) = open.pop() {
        let Some(list) = r.child(group, "childTnLst") else {
            continue;
        };
        for i in &tree.nodes[list].children {
            if tracks.len() >= MOST_TRACKS {
                break;
            }
            match tree.nodes[*i].local.as_str() {
                "par" | "seq" | "excl" if depth < 8 => {
                    if let Some(inner) = r.child(*i, "cTn") {
                        open.push((inner, wait.saturating_add(r.delay(inner)), depth + 1));
                    }
                }
                _ => tracks.extend(r.track(*i, wait, false)),
            }
        }
    }
    let long = tracks.iter().map(|t| t.from.saturating_add(t.long)).max();
    Some(Effect {
        tracks,
        long: long.unwrap_or(0),
        times: times(r.attr(time, "repeatCount").as_deref()),
        back: yes(r.attr(time, "autoRev").as_deref()),
        stays,
    })
}

/// The points of a path such as `M 0 0 L 0.25 0 E`; curves in short lines.
pub fn path_points(path: &str) -> Vec<(f32, f32)> {
    const MOST: usize = 20_000;
    let mut out: Vec<(f32, f32)> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    for c in path.chars() {
        let letter = c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E');
        let end = c == 'E' && words.last().is_none_or(String::is_empty);
        match c {
            _ if letter || end => words.extend([c.to_string(), String::new()]),
            ',' | ' ' | '\t' | '\n' | '\r' => words.push(String::new()),
            c => match words.last_mut() {
                Some(w) => w.push(c),
                None => words.push(c.to_string()),
            },
        }
    }
    words.retain(|w| !w.is_empty());
    let mut start = (0.0, 0.0);
    let mut command = 'M';
    let mut at = 0;
    while at < words.len() && out.len() < MOST {
        let word = &words[at];
        if word.len() == 1 && word.starts_with(|c: char| c.is_ascii_alphabetic()) {
            command = word.chars().next().unwrap_or('E');
            at += 1;
            match command {
                'Z' | 'z' => out.push(start),
                'E' | 'e' => break,
                _ => {}
            }
            continue;
        }
        let need = match command {
            'C' | 'c' => 6,
            'M' | 'm' | 'L' | 'l' => 2,
            _ => {
                at += 1;
                continue;
            }
        };
        let Some(numbers) = words.get(at..at + need) else {
            break;
        };
        at += need;
        let v: Vec<f32> = numbers
            .iter()
            .map(|n| number(Some(n)).unwrap_or(0.0).clamp(-100.0, 100.0))
            .collect();
        let from = out.last().copied().unwrap_or((0.0, 0.0));
        let base = if command.is_ascii_lowercase() {
            from
        } else {
            (0.0, 0.0)
        };
        let p = |i: usize| (base.0 + v[i], base.1 + v[i + 1]);
        if need == 2 {
            if matches!(command, 'M' | 'm') {
                start = p(0);
            }
            out.push(p(0));
            continue;
        }
        let (a, b, c) = (p(0), p(2), p(4));
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            let mix = |q: [f32; 4]| {
                u * u * u * q[0]
                    + 3.0 * u * u * t * q[1]
                    + 3.0 * u * t * t * q[2]
                    + t * t * t * q[3]
            };
            out.push((mix([from.0, a.0, b.0, c.0]), mix([from.1, a.1, b.1, c.1])));
        }
    }
    out
}

/// Which effect it is: `entr`, `exit`, `emph` or `path`, its number and the
/// number of its option.
pub type Preset = (&'static str, u32, u32);

const CLASSES: [&str; 4] = ["entr", "exit", "emph", "path"];

/// The preset a markup says it is.
pub fn preset(raw: &str) -> Option<Preset> {
    let start = raw.find("<p:cTn")?;
    let tag = &raw[start..start + raw[start..].find('>')? + 1];
    let a = xml::tag_attrs(tag, "").ok()?;
    let class = xml::get(&a, "presetClass")?;
    let class = CLASSES.into_iter().find(|c| *c == class)?;
    let n = |name| xml::get(&a, name).and_then(|v| v.parse().ok());
    Some((class, n("presetID")?, n("presetSubtype").unwrap_or(0)))
}

/// The markup of a preset, without ids and shape.
pub fn markup(preset: Preset) -> Option<&'static str> {
    static ALL: LazyLock<HashMap<Preset, &str>> = LazyLock::new(|| {
        let lines = include_str!("effects.txt").lines();
        let one = |line: &'static str| {
            let mut parts = line.splitn(4, ' ');
            let class = parts.next()?;
            let class = CLASSES.into_iter().find(|c| *c == class)?;
            let id = parts.next()?.parse().ok()?;
            let option = parts.next()?.parse().ok()?;
            Some(((class, id, option), parts.next()?))
        };
        lines.filter_map(one).collect()
    });
    ALL.get(&preset).copied()
}

/// What kind of effect a preset is. A path leaves its shape there.
pub fn kind(preset: Preset) -> AnimationKind {
    match preset.0 {
        "entr" => AnimationKind::Entrance,
        "exit" => AnimationKind::Exit,
        _ => AnimationKind::Emphasis,
    }
}

/// The markup with all its times `by` as long.
pub(crate) fn stretch(raw: &str, by: f64) -> Result<String, crate::Error> {
    let tree = Tree::parse(raw, 0..raw.len(), "")?;
    let r = Reader {
        text: raw,
        tree: &tree,
    };
    let longer = |v: Option<String>| {
        let v: f64 = v?.parse::<u32>().ok()?.into();
        Some(((v * by).round().clamp(0.0, 3.6e6) as u32).to_string())
    };
    let first = tree.nodes.iter().position(|n| n.local == "cTn");
    let mut edits = Vec::new();
    for i in 0..tree.nodes.len() {
        if tree.nodes[i].local != "cTn" || Some(i) == first {
            continue;
        }
        let tag = &tree.nodes[i];
        // What shows or hides the shape takes no time.
        if let Some(v) = longer(r.attr(i, "dur").filter(|d| d != "1")) {
            let long = [("dur".to_string(), Some(v))];
            edits.push((
                tag.start..tag.tag_end,
                xml::set_attrs(tag.tag(raw), &long, "")?,
            ));
        }
        let cond = r.child(i, "stCondLst").and_then(|c| r.child(c, "cond"));
        if let Some(c) = cond
            && let Some(v) = longer(r.attr(c, "delay"))
        {
            let (tag, wait) = (&tree.nodes[c], [("delay".to_string(), Some(v))]);
            edits.push((
                tag.start..tag.tag_end,
                xml::set_attrs(tag.tag(raw), &wait, "")?,
            ));
        }
    }
    Ok(xml::splice(raw, edits))
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
