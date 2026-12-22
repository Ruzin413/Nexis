//! What gives a shape its outline besides the name of its preset.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ed_shapes::{Adjust, Custom, CustomCmd, LineEnd, Value};

/// The adjust values of a preset (its yellow handles), or an outline of the
/// shape's own.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Form {
    /// Those that are not stated are the preset's own.
    pub adjusts: Vec<Adjust>,
    /// With [`super::Geometry::Custom`]: what is drawn.
    pub custom: Option<CustomForm>,
}

/// An outline drawn in the file.
#[derive(Clone)]
pub struct CustomForm {
    /// Its markup, `a:custGeom`.
    pub raw: Arc<str>,
    /// The same, ready to be calculated for any frame.
    pub geometry: Arc<ed_shapes::Geometry>,
}

impl CustomForm {
    /// One made here. Its handles and the places for connectors are not
    /// written; the text goes into its whole frame.
    pub fn new(custom: &Custom) -> Self {
        CustomForm {
            raw: markup(custom).into(),
            geometry: Arc::new(custom.geometry()),
        }
    }
}

fn markup(custom: &Custom) -> String {
    let guides = |list: &[(String, String)]| -> String {
        let one = |(name, formula): &(String, String)| {
            format!(r#"<a:gd name="{}" fmla="{}"/>"#, safe(name), safe(formula))
        };
        list.iter().map(one).collect()
    };
    let points = |v: &[Value]| -> String {
        let one = |p: &[Value]| format!(r#"<a:pt x="{}" y="{}"/>"#, text(&p[0]), text(&p[1]));
        v.as_chunks::<2>().0.iter().map(|p| one(p)).collect()
    };
    let mut out = format!(
        r#"<a:custGeom><a:avLst>{}</a:avLst><a:gdLst>{}</a:gdLst><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst>"#,
        guides(&custom.adjusts),
        guides(&custom.guides)
    );
    for p in &custom.paths {
        out.push_str(&format!(
            r#"<a:path w="{}" h="{}" fill="{}" stroke="{}">"#,
            p.w.round(),
            p.h.round(),
            p.fill.name(),
            u8::from(p.stroke)
        ));
        for c in &p.cmds {
            out.push_str(&match c {
                CustomCmd::Close => "<a:close/>".to_string(),
                CustomCmd::MoveTo(v) => format!("<a:moveTo>{}</a:moveTo>", points(v)),
                CustomCmd::LineTo(v) => format!("<a:lnTo>{}</a:lnTo>", points(v)),
                CustomCmd::QuadTo(v) => format!("<a:quadBezTo>{}</a:quadBezTo>", points(v)),
                CustomCmd::CubicTo(v) => format!("<a:cubicBezTo>{}</a:cubicBezTo>", points(v)),
                CustomCmd::ArcTo([w, h, start, sweep]) => format!(
                    r#"<a:arcTo wR="{}" hR="{}" stAng="{}" swAng="{}"/>"#,
                    text(w),
                    text(h),
                    text(start),
                    text(sweep)
                ),
            });
        }
        out.push_str("</a:path>");
    }
    out.push_str("</a:pathLst></a:custGeom>");
    out
}

/// Files state whole numbers.
fn text(v: &Value) -> String {
    match v {
        Value::Number(n) => (n.round() as i64).to_string(),
        Value::Name(s) => safe(s),
    }
}

/// Names and formulas have only plain characters.
fn safe(s: &str) -> String {
    let plain = |c: &char| c.is_alphanumeric() || " */+-?:._".contains(*c);
    s.chars().filter(plain).collect()
}

impl PartialEq for CustomForm {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl Eq for CustomForm {}

impl Hash for CustomForm {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl std::fmt::Debug for CustomForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CustomForm({} bytes)", self.raw.len())
    }
}

/// What stands at the ends of an open line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LineEnds {
    pub start: LineEnd,
    pub end: LineEnd,
}

impl Hash for LineEnds {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for e in [self.start, self.end] {
            (e.kind, e.width, e.length).hash(state);
        }
    }
}

/// How many characters the names of adjust values may have in all; a file
/// that says more is not believed.
const MAX_ADJUSTS: usize = 4096;

impl Form {
    pub(crate) fn check(&self) -> bool {
        self.adjusts.iter().map(|a| a.0.len() + 8).sum::<usize>() <= MAX_ADJUSTS
    }
}
