//! Shapes drawn in a file (`a:custGeom`), as a reader finds them.

use crate::geometry::{
    BUILT_IN, Cmd, Fill, Geometry, Handle, OPS, Op, PathSteps, Range, Ref, Step,
};
use std::collections::HashMap;

/// A coordinate or an angle: a number, or the name of a guide.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Name(String),
}

impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Number(v)
    }
}

/// From the text of an attribute.
impl From<&str> for Value {
    fn from(s: &str) -> Value {
        match s.trim().parse::<f64>() {
            Ok(v) if v.is_finite() => Value::Number(v),
            _ => Value::Name(s.trim().to_string()),
        }
    }
}

/// A shape as `a:custGeom` states it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Custom {
    /// Names and formulas of `a:avLst`.
    pub adjusts: Vec<(String, String)>,
    /// Names and formulas of `a:gdLst`.
    pub guides: Vec<(String, String)>,
    pub handles: Vec<CustomHandle>,
    /// Angle, x and y of `a:cxnLst`.
    pub sites: Vec<[Value; 3]>,
    /// Left, top, right and bottom of `a:rect`.
    pub text: Option<[Value; 4]>,
    pub paths: Vec<CustomPath>,
}

/// `a:ahXY` or, if `polar`, `a:ahPolar`.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomHandle {
    pub polar: bool,
    /// What x (or the radius) changes.
    pub first: Option<HandleRange>,
    /// What y (or the angle) changes.
    pub second: Option<HandleRange>,
    pub at: [Value; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct HandleRange {
    pub adjust: String,
    pub min: Value,
    pub max: Value,
}

/// `a:path`. In a file `fill` is `norm` and `stroke` is `1` unless stated.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomPath {
    /// The size its coordinates are stated for; zero if it is that of the
    /// shape in EMU.
    pub w: f64,
    pub h: f64,
    pub fill: Fill,
    pub stroke: bool,
    pub cmds: Vec<CustomCmd>,
}

impl Default for CustomPath {
    fn default() -> CustomPath {
        CustomPath {
            w: 0.0,
            h: 0.0,
            fill: Fill::Normal,
            stroke: true,
            cmds: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CustomCmd {
    Close,
    MoveTo([Value; 2]),
    LineTo([Value; 2]),
    /// `wR`, `hR`, `stAng` and `swAng`.
    ArcTo([Value; 4]),
    QuadTo([Value; 4]),
    CubicTo([Value; 6]),
}

impl Fill {
    /// From the attribute `fill` of `a:path`.
    pub fn from_name(name: &str) -> Fill {
        match name {
            "none" => Fill::None,
            "lighten" => Fill::Lighten,
            "lightenLess" => Fill::LightenLess,
            "darken" => Fill::Darken,
            "darkenLess" => Fill::DarkenLess,
            _ => Fill::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Fill::None => "none",
            Fill::Normal => "norm",
            Fill::Lighten => "lighten",
            Fill::LightenLess => "lightenLess",
            Fill::Darken => "darken",
            Fill::DarkenLess => "darkenLess",
        }
    }
}

#[derive(Default)]
struct Names<'a>(HashMap<&'a str, u32>);

impl<'a> Names<'a> {
    /// A name that nobody defined counts as zero.
    fn text(&self, s: &str) -> Ref {
        // Names such as "3cd4" start like a number, so they go first.
        if let Some(slot) = self.0.get(s) {
            return Ref::Slot(*slot);
        }
        match s.parse::<f64>() {
            Ok(v) if v.is_finite() => Ref::Number(v),
            _ => Ref::Number(0.0),
        }
    }

    fn value(&self, v: &Value) -> Ref {
        match v {
            Value::Number(v) => Ref::Number(if v.is_finite() { *v } else { 0.0 }),
            Value::Name(s) => self.text(s),
        }
    }

    fn step(&self, formula: &str) -> Step {
        let mut words = formula.split_ascii_whitespace();
        let name = words.next().unwrap_or_default();
        let op = OPS.iter().find(|(n, ..)| *n == name);
        let mut args = [Ref::Number(0.0); 3];
        for (arg, word) in args.iter_mut().zip(words) {
            *arg = self.text(word);
        }
        Step {
            op: op.map_or(Op::Val, |(_, op, _)| *op),
            args,
        }
    }
}

impl Custom {
    /// The shape, ready to be calculated. Do this once per shape and keep it.
    pub fn geometry(&self) -> Geometry {
        let mut names = Names::default();
        let mut next = 0;
        let mut slot = || {
            next += 1;
            next - 1
        };
        for (name, _) in &BUILT_IN {
            names.0.insert(name, slot());
        }
        let mut adjusts = Vec::with_capacity(self.adjusts.len());
        for (name, formula) in &self.adjusts {
            adjusts.push((name.as_str().into(), names.step(formula)));
            names.0.insert(name, slot());
        }
        let mut guides = Vec::with_capacity(self.guides.len());
        for (name, formula) in &self.guides {
            guides.push(names.step(formula));
            names.0.insert(name, slot());
        }
        let range = |r: &Option<HandleRange>| {
            let r = r.as_ref()?;
            let i = self.adjusts.iter().position(|(n, _)| *n == r.adjust)?;
            Some(Range {
                adjust: i as u32,
                min: names.value(&r.min),
                max: names.value(&r.max),
            })
        };
        let v = |v: &Value| names.value(v);
        Geometry {
            adjusts,
            guides,
            handles: self
                .handles
                .iter()
                .map(|h| Handle {
                    polar: h.polar,
                    first: range(&h.first),
                    second: range(&h.second),
                    at: h.at.each_ref().map(v),
                })
                .collect(),
            sites: self.sites.iter().map(|s| s.each_ref().map(v)).collect(),
            text: self.text.as_ref().map(|t| t.each_ref().map(v)),
            paths: self
                .paths
                .iter()
                .map(|p| PathSteps {
                    w: p.w,
                    h: p.h,
                    fill: p.fill,
                    stroke: p.stroke,
                    cmds: p
                        .cmds
                        .iter()
                        .map(|c| match c {
                            CustomCmd::Close => Cmd::Close,
                            CustomCmd::MoveTo(a) => Cmd::Move(a.each_ref().map(v)),
                            CustomCmd::LineTo(a) => Cmd::Line(a.each_ref().map(v)),
                            CustomCmd::ArcTo(a) => Cmd::Arc(a.each_ref().map(v)),
                            CustomCmd::QuadTo(a) => Cmd::Quad(a.each_ref().map(v)),
                            CustomCmd::CubicTo(a) => Cmd::Cubic(a.each_ref().map(v)),
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}
