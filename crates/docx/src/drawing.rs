//! DrawingML as Word uses it: where a picture, chart or shape is, how large
//! it is and how it looks. The same functions read a drawing from a file and
//! find out, when it is written, what of its markup has to change.

use ed_model::doc::*;
use ed_model::slides::{
    CustomForm, Glow, Gradient, GradientShape, GradientStop, LineEnds, OPAQUE, Reflection, Shadow,
    Warp,
};
use ed_shapes::{Dash, EndKind, EndSize, LineEnd};

use crate::Error;
use crate::xml::{self, Tree};

pub(crate) const WP_NS: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub(crate) const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub(crate) const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
pub(crate) const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub(crate) const WPS_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
pub(crate) const WPG_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";

/// The largest size and distance that DrawingML allows.
pub(crate) const MAX: Emu = 20_116_800;
/// `ST_PositionOffset` is a 32-bit number.
const FAR: Emu = i32::MAX as Emu;

/// Size and place, which pictures, charts and shapes share.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    /// The left top corner of what is in a group.
    pub at: [Emu; 2],
    pub width: Emu,
    pub height: Emu,
    pub rotation: i32,
    pub flip: [bool; 2],
    pub placement: Option<Placement>,
    pub name: String,
    pub description: String,
    pub decorative: bool,
    pub hidden: bool,
}

/// What `spPr` says of a picture or shape besides its size.
pub(crate) struct Look<'a> {
    form: String,
    fill: Option<String>,
    line: &'a Option<ShapeLine>,
    shadow: &'a Option<Shadow>,
}

impl<'a> From<&'a Image> for Look<'a> {
    fn from(i: &'a Image) -> Self {
        Look {
            form: new_form(i.form.as_deref().unwrap_or("rect"), &[], None),
            fill: None,
            line: &i.line,
            shadow: &i.shadow,
        }
    }
}

impl<'a> From<&'a Shape> for Look<'a> {
    fn from(s: &'a Shape) -> Self {
        Look {
            form: new_form(&s.form, &s.adjusts, s.custom.as_ref()),
            fill: Some(fill(&s.fill, s.clear)),
            line: &s.line,
            shadow: &s.shadow,
        }
    }
}

impl Look<'_> {
    /// All of it for a new `spPr`.
    pub fn parts(&self, frame: &Frame) -> [String; 5] {
        let line = match (self.line, &self.fill) {
            // Pictures have no border of a style that would show.
            (None, None) => String::new(),
            _ => line(self.line),
        };
        let shadow = self.shadow.as_ref().map(shadow);
        [
            new_xfrm(frame),
            self.form.clone(),
            self.fill.clone().unwrap_or_default(),
            line,
            shadow.map_or(String::new(), |s| format!("<a:effectLst>{s}</a:effectLst>")),
        ]
    }
}

impl From<&Image> for Frame {
    fn from(i: &Image) -> Self {
        Frame {
            at: [0; 2],
            width: i.width,
            height: i.height,
            rotation: i.rotation,
            flip: i.flip,
            placement: i.placement,
            name: i.name.clone(),
            description: i.description.clone(),
            decorative: i.decorative,
            hidden: i.hidden,
        }
    }
}

impl From<&Shape> for Frame {
    fn from(s: &Shape) -> Self {
        Frame {
            at: [0; 2],
            width: s.width,
            height: s.height,
            rotation: s.rotation,
            flip: s.flip,
            placement: s.placement,
            name: s.name.clone(),
            description: s.description.clone(),
            decorative: s.decorative,
            hidden: s.hidden,
        }
    }
}

/// A parsed piece of markup with short ways to look into it.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub xml: &'a str,
    pub tree: &'a Tree,
}

impl View<'_> {
    pub fn kid(&self, i: usize, local: &str) -> Option<usize> {
        let kids = &self.tree.nodes[i].children;
        kids.iter()
            .copied()
            .find(|c| self.tree.nodes[*c].local == local)
    }

    fn path(&self, i: usize, locals: &[&str]) -> Option<usize> {
        locals.iter().try_fold(i, |at, l| self.kid(at, l))
    }

    pub fn attr(&self, i: usize, local: &str) -> Option<String> {
        xml::attr(self.xml, &self.tree.nodes[i], local)
    }

    fn number(&self, i: usize, local: &str) -> Option<i64> {
        self.attr(i, local)?.trim().parse().ok()
    }

    fn flag(&self, i: usize, local: &str) -> bool {
        matches!(self.attr(i, local).as_deref(), Some("1" | "true" | "on"))
    }

    fn text(&self, i: usize) -> String {
        let inner = self.tree.nodes[i].inner();
        xml::text_in(self.xml, inner, "drawing").unwrap_or_default()
    }

    /// The `w:drawing` that `i` is, or that it offers to programs that know
    /// Word's shapes.
    pub fn drawing(&self, i: usize) -> Option<usize> {
        if self.tree.nodes[i].local == "drawing" {
            return Some(i);
        }
        let choice = self.kid(i, "Choice")?;
        self.kid(choice, "drawing")
    }

    /// The reference to the bytes of a picture.
    pub fn blip(&self, picture: usize) -> Option<usize> {
        self.path(picture, &["blipFill", "blip"])
    }

    /// The `wp:inline` or `wp:anchor` of a `w:drawing`.
    pub fn holder(&self, drawing: usize) -> Option<usize> {
        self.kid(drawing, "inline")
            .or_else(|| self.kid(drawing, "anchor"))
    }

    /// What is drawn, by the last part of its namespace: `picture`, `chart`
    /// or `wordprocessingShape`, and its element.
    pub fn content(&self, holder: usize) -> Option<(String, usize)> {
        let data = self.path(holder, &["graphic", "graphicData"])?;
        let uri = self.attr(data, "uri")?;
        let name = uri.rsplit('/').next()?.to_string();
        let element = match name.as_str() {
            "picture" => "pic",
            "chart" => "chart",
            "wordprocessingShape" => "wsp",
            "wordprocessingGroup" => "wgp",
            _ => return None,
        };
        Some((name, self.kid(data, element)?))
    }

    /// The `a:xfrm` of a picture, shape or group.
    pub fn xfrm(&self, content: usize) -> Option<usize> {
        self.path(content, &["spPr", "xfrm"])
            .or_else(|| self.path(content, &["grpSpPr", "xfrm"]))
            .or_else(|| self.kid(content, "xfrm"))
    }

    pub fn frame(&self, holder: usize, content: usize) -> Frame {
        let extent = self.kid(holder, "extent");
        let size = |a: &str| {
            let v = extent.and_then(|e| self.number(e, a));
            v.unwrap_or(0).clamp(0, MAX)
        };
        let xfrm = self.xfrm(content);
        let about = self.kid(holder, "docPr");
        let said = |a: &str| about.and_then(|d| self.attr(d, a)).unwrap_or_default();
        Frame {
            at: [0; 2],
            width: size("cx"),
            height: size("cy"),
            rotation: self.turn(xfrm),
            flip: ["flipH", "flipV"].map(|a| xfrm.is_some_and(|x| self.flag(x, a))),
            placement: self.placement(holder),
            name: said("name"),
            description: said("descr"),
            decorative: about.is_some_and(|d| self.decorative(d).is_some_and(|e| e.1)),
            hidden: about.is_some_and(|d| self.flag(d, "hidden")),
        }
    }

    fn turn(&self, xfrm: Option<usize>) -> i32 {
        let turn = xfrm.and_then(|x| self.number(x, "rot"));
        turn.map_or(0, |r| (r % TURN) as i32)
    }

    /// Two numbers of a child of an `a:xfrm`.
    pub fn pair(&self, xfrm: Option<usize>, local: &str, names: [&str; 2]) -> Option<[Emu; 2]> {
        let e = xfrm.and_then(|x| self.kid(x, local))?;
        let get = |a| self.number(e, a).unwrap_or(0).clamp(-MAX, MAX);
        Some(names.map(get))
    }

    /// What says the name of something in a group.
    pub fn part_about(&self, part: usize) -> Option<usize> {
        self.kid(part, "cNvPr")
            .or_else(|| self.path(part, &["nvPicPr", "cNvPr"]))
    }

    /// Where something in a group is, and what it is called.
    pub fn part_frame(&self, part: usize) -> Frame {
        let xfrm = self.xfrm(part);
        let about = self.part_about(part);
        let said = |a: &str| about.and_then(|d| self.attr(d, a)).unwrap_or_default();
        let [width, height] = self.pair(xfrm, "ext", ["cx", "cy"]).unwrap_or_default();
        Frame {
            at: self.pair(xfrm, "off", ["x", "y"]).unwrap_or_default(),
            width: width.max(0),
            height: height.max(0),
            rotation: self.turn(xfrm),
            flip: ["flipH", "flipV"].map(|a| xfrm.is_some_and(|x| self.flag(x, a))),
            placement: None,
            name: said("name"),
            description: said("descr"),
            decorative: about.is_some_and(|d| self.decorative(d).is_some_and(|e| e.1)),
            hidden: about.is_some_and(|d| self.flag(d, "hidden")),
        }
    }

    /// The `a:ext` of a `wp:docPr` that says whether it is decorative, and
    /// what it says.
    fn decorative(&self, about: usize) -> Option<(usize, bool)> {
        let list = self.kid(about, "extLst")?;
        self.tree.nodes[list].children.iter().find_map(|e| {
            let d = self.kid(*e, "decorative")?;
            Some((*e, self.flag(d, "val")))
        })
    }

    /// The top-level child with the horizontal or vertical place, and the
    /// element with a distance or alignment that every reader knows.
    fn position(&self, anchor: usize, local: &str) -> Option<(usize, usize)> {
        if let Some(p) = self.kid(anchor, local) {
            return Some((p, p));
        }
        let kids = &self.tree.nodes[anchor].children;
        kids.iter().find_map(|c| {
            let choices = &self.tree.nodes[*c].children;
            let last = choices.iter().rev().find_map(|b| self.kid(*b, local))?;
            Some((*c, last))
        })
    }

    fn placement(&self, anchor: usize) -> Option<Placement> {
        if self.tree.nodes[anchor].local != "anchor" {
            return None;
        }
        let mut p = Placement {
            distance: ["distL", "distT", "distR", "distB"]
                .map(|a| self.number(anchor, a).unwrap_or(0).clamp(0, FAR)),
            order: self
                .number(anchor, "relativeHeight")
                .map_or(0, |n| n.clamp(0, u32::MAX.into()) as u32),
            ..Placement::default()
        };
        let place = |local: &str| {
            let (_, at) = self.position(anchor, local)?;
            let from = self.attr(at, "relativeFrom").unwrap_or_default();
            let place = match self.kid(at, "align") {
                Some(a) => match self.text(a).trim() {
                    "center" => Place::Center,
                    "right" | "bottom" => Place::End,
                    "inside" => Place::Inside,
                    "outside" => Place::Outside,
                    _ => Place::Start,
                },
                None => {
                    let offset = self.kid(at, "posOffset").map(|o| self.text(o));
                    let offset = offset.and_then(|o| o.trim().parse().ok());
                    Place::At(offset.unwrap_or(0).clamp(-FAR, FAR))
                }
            };
            Some((from, place))
        };
        if let Some((from, at)) = place("positionH") {
            let from = FROM_X.iter().find(|f| f.1 == from);
            p.from_x = from.map_or(FromX::Column, |f| f.0);
            p.x = at;
        }
        if let Some((from, at)) = place("positionV") {
            let from = FROM_Y.iter().find(|f| f.1 == from);
            p.from_y = from.map_or(FromY::Paragraph, |f| f.0);
            p.y = at;
        }
        if self.flag(anchor, "simplePos")
            && let Some(s) = self.kid(anchor, "simplePos")
        {
            let at = |a: &str| Place::At(self.number(s, a).unwrap_or(0).clamp(-FAR, FAR));
            (p.from_x, p.x) = (FromX::Page, at("x"));
            (p.from_y, p.y) = (FromY::Page, at("y"));
        }
        let kids = self.tree.children(anchor);
        let wrap = kids.into_iter().find(|c| c.local.starts_with("wrap"));
        p.wrap = match wrap.map(|c| c.local.as_str()) {
            Some("wrapSquare") => Wrap::Square,
            Some("wrapTight") => Wrap::Tight,
            Some("wrapThrough") => Wrap::Through,
            Some("wrapTopAndBottom") => Wrap::TopAndBottom,
            _ if self.flag(anchor, "behindDoc") => Wrap::Behind,
            _ => Wrap::Front,
        };
        let side = wrap.and_then(|c| xml::attr(self.xml, c, "wrapText"));
        p.side = match side.as_deref() {
            Some("left") => WrapSide::Left,
            Some("right") => WrapSide::Right,
            Some("largest") => WrapSide::Largest,
            _ => WrapSide::Both,
        };
        Some(p)
    }

    pub fn crop(&self, picture: usize) -> Crop {
        let Some(r) = self.path(picture, &["blipFill", "srcRect"]) else {
            return Crop::default();
        };
        let side = |a: &str| self.percent(r, a);
        Crop {
            left: side("l"),
            top: side("t"),
            right: side("r"),
            bottom: side("b"),
        }
    }

    /// A share, in 1/1000 percent.
    fn percent(&self, i: usize, local: &str) -> i32 {
        let Some(v) = self.attr(i, local) else {
            return 0;
        };
        let v = match v.strip_suffix('%') {
            Some(p) => p.parse::<f64>().map_or(0, |p| (p * 1000.0) as i64),
            None => v.parse().unwrap_or(0),
        };
        v.clamp(i32::MIN.into(), i32::MAX.into()) as i32
    }

    /// What a picture looks like: its border, form, colours and shadow.
    pub fn dress(&self, picture: usize, i: &mut Image) {
        if let Some(pr) = self.kid(picture, "spPr") {
            i.line = self.kid(pr, "ln").and_then(|ln| {
                let color = match self.fill(ln)? {
                    ShapeFill::None => return None,
                    f => line_color(f),
                };
                Some(self.line(ln, color, None))
            });
            let form = self.kid(pr, "prstGeom").and_then(|g| self.attr(g, "prst"));
            i.form = form.filter(|f| f != "rect");
            i.shadow = self.shadow(pr);
        }
        if let Some(b) = self.blip(picture) {
            let lum = self.kid(b, "lum");
            let share = |a: &str| {
                let v = lum.map_or(0, |l| self.percent(l, a));
                v.clamp(-100_000, 100_000)
            };
            i.tone = Tone {
                bright: share("bright"),
                contrast: share("contrast"),
                gray: self.kid(b, "grayscl").is_some(),
            };
        }
    }

    /// The line that an `a:ln` draws in this colour. `themed` is the line of
    /// the theme that says how thick it is when the element does not.
    pub fn line(&self, ln: usize, color: Color, themed: Option<u8>) -> ShapeLine {
        let end = |local: &str| {
            let Some(e) = self.kid(ln, local) else {
                return LineEnd::default();
            };
            let get = |a: &str| self.attr(e, a).unwrap_or_default();
            LineEnd {
                kind: EndKind::from_name(&get("type")),
                width: EndSize::from_name(&get("w")),
                length: EndSize::from_name(&get("len")),
            }
        };
        let dash = self.kid(ln, "prstDash").and_then(|d| self.attr(d, "val"));
        let width = self.number(ln, "w").map(|w| w.clamp(0, 20_116_800));
        ShapeLine {
            color,
            width: width.unwrap_or(themed.map_or(9525, usual_width)),
            themed: themed.filter(|_| width.is_none()),
            dash: dash.map_or(Dash::default(), |d| Dash::from_name(&d)),
            ends: LineEnds {
                start: end("headEnd"),
                end: end("tailEnd"),
            },
        }
    }

    fn shadow(&self, pr: usize) -> Option<Shadow> {
        self.shadow_in(self.path(pr, &["effectLst", "outerShdw"])?)
    }

    /// The shadow that this element is.
    pub fn shadow_in(&self, s: usize) -> Option<Shadow> {
        let size = |a: &str| self.number(s, a).unwrap_or(0).clamp(0, 20_116_800);
        Some(Shadow {
            color: self.color(s).unwrap_or(Color::Rgb(0)),
            alpha: self.alpha(s),
            blur: size("blurRad"),
            distance: size("dist"),
            direction: self.number(s, "dir").map_or(0, |d| (d % TURN) as i32),
        })
    }

    pub fn glow_in(&self, i: usize) -> Option<Glow> {
        Some(Glow {
            color: self.color(i)?,
            alpha: self.alpha(i),
            radius: self.number(i, "rad").unwrap_or(0).clamp(0, 20_116_800),
        })
    }

    pub fn reflection_in(&self, i: usize) -> Reflection {
        let size = |a: &str| self.number(i, a).unwrap_or(0).clamp(0, 20_116_800);
        let share = |a: &str, usual: i64| {
            let v = self.number(i, a).unwrap_or(usual);
            v.clamp(0, i64::from(OPAQUE)) as u32
        };
        Reflection {
            blur: size("blurRad"),
            distance: size("dist"),
            alpha: share("stA", 100_000),
            end_alpha: share("endA", 0),
            size: share("endPos", 100_000),
        }
    }

    /// How opaque the colour in an element is.
    pub fn alpha(&self, i: usize) -> u32 {
        let c = self.tree.nodes[i].children.first();
        let a = c.and_then(|c| self.kid(*c, "alpha"));
        a.map_or(OPAQUE, |a| {
            self.percent(a, "val").clamp(0, OPAQUE as i32) as u32
        })
    }

    fn gradient(&self, i: usize) -> Option<Gradient> {
        let list = self.kid(i, "gsLst")?;
        let stops = self.tree.nodes[list].children.iter().map(|g| {
            Some(GradientStop {
                position: self.percent(*g, "pos").clamp(0, 100_000) as u32,
                color: self.color(*g)?,
                alpha: self.alpha(*g),
            })
        });
        let stops = stops.collect::<Option<Vec<_>>>()?;
        let shape = match self.kid(i, "path").map(|p| self.attr(p, "path")) {
            None => GradientShape::Linear {
                angle: self.kid(i, "lin").map_or(0, |l| {
                    self.number(l, "ang").map_or(0, |a| (a % TURN) as i32)
                }),
            },
            Some(p) => match p.as_deref() {
                Some("circle") => GradientShape::Circle,
                Some("shape") => GradientShape::Outline,
                _ => GradientShape::Rectangle,
            },
        };
        (stops.len() >= 2).then_some(Gradient { stops, shape })
    }

    /// The shape in a `wps:wsp`, without its text.
    pub fn shape(&self, holder: usize, wsp: usize) -> Shape {
        self.shape_in(self.frame(holder, wsp), wsp)
    }

    pub fn shape_in(&self, frame: Frame, wsp: usize) -> Shape {
        let pr = self.kid(wsp, "spPr");
        let style = self.kid(wsp, "style");
        let preset = pr.and_then(|p| self.kid(p, "prstGeom"));
        let own = pr.is_some_and(|p| self.kid(p, "custGeom").is_some());
        let form = match preset.and_then(|p| self.attr(p, "prst")) {
            Some(name) => name,
            None if own => CUSTOM_FORM.into(),
            None => "rect".into(),
        };
        // What the style says where the shape does not: a number, 0 for
        // nothing, and a colour.
        let styled = |local: &str| {
            let r = style.and_then(|s| self.kid(s, local))?;
            let n = self.number(r, "idx").filter(|n| *n > 0)?;
            Some((n, self.color(r)?))
        };
        let fill = pr.and_then(|p| self.fill(p));
        let fill = fill.unwrap_or_else(|| {
            styled("fillRef").map_or(ShapeFill::None, |(_, c)| ShapeFill::Solid(c))
        });
        let ln = pr.and_then(|p| self.kid(p, "ln"));
        let themed = styled("lnRef");
        let color = match ln.and_then(|l| self.fill(l)) {
            Some(ShapeFill::None) => None,
            Some(f) => Some(line_color(f)),
            None => themed.as_ref().map(|(_, c)| c.clone()),
        };
        let themed = themed.map(|(n, _)| n.clamp(1, 3) as u8);
        let line = color.map(|color| match ln {
            Some(ln) => self.line(ln, color, themed),
            None => ShapeLine {
                color,
                width: themed.map_or(9525, usual_width),
                themed,
                ..ShapeLine::default()
            },
        });
        let solid = pr.and_then(|p| self.kid(p, "solidFill"));
        let font = style.and_then(|s| self.kid(s, "fontRef"));
        let body = self.kid(wsp, "bodyPr");
        let inset = |a: &str, usual: Emu| {
            let v = body.and_then(|b| self.number(b, a));
            v.unwrap_or(usual).clamp(-FAR, FAR)
        };
        Shape {
            form,
            adjusts: preset.map(|p| self.adjusts(p)).unwrap_or_default(),
            width: frame.width,
            height: frame.height,
            rotation: frame.rotation,
            flip: frame.flip,
            placement: frame.placement,
            clear: match &fill {
                ShapeFill::Solid(_) => solid.map_or(0, |s| OPAQUE - self.alpha(s)),
                _ => 0,
            },
            fill,
            line,
            text: None,
            text_color: font.and_then(|f| self.color(f)),
            grow: body.is_some_and(|b| self.kid(b, "spAutoFit").is_some()),
            insets: [
                inset("lIns", 91_440),
                inset("tIns", 45_720),
                inset("rIns", 91_440),
                inset("bIns", 45_720),
            ],
            text_place: match body.and_then(|b| self.attr(b, "anchor")).as_deref() {
                Some("ctr") => Place::Center,
                Some("b") => Place::End,
                _ => Place::Start,
            },
            warp: body.and_then(|b| self.warp(b)),
            shadow: pr.and_then(|p| self.shadow(p)),
            // A list of its own effects, empty or not, hides the theme's.
            effect: pr
                .is_none_or(|p| self.kid(p, "effectLst").is_none())
                .then(|| self.path(style?, &["effectRef"]))
                .flatten()
                .and_then(|r| self.number(r, "idx"))
                .filter(|n| *n > 0)
                .map(|n| n.min(3) as u8),
            name: frame.name,
            description: frame.description,
            decorative: frame.decorative,
            hidden: frame.hidden,
            origin: None,
            custom: own
                .then(|| pr.and_then(|p| self.kid(p, "custGeom")))
                .flatten()
                .map(|g| crate::outline::read(*self, g)),
            group: None,
        }
    }

    /// The adjust values in a `a:prstGeom` or `a:prstTxWarp`.
    fn adjusts(&self, i: usize) -> Vec<(String, i64)> {
        let list = self.kid(i, "avLst");
        let list = list.map_or(&[][..], |g| &self.tree.nodes[g].children);
        let adjust = |g: &usize| {
            let formula = self.attr(*g, "fmla")?;
            let v = formula.strip_prefix("val ")?.trim().parse().ok()?;
            Some((self.attr(*g, "name")?, v))
        };
        list.iter().filter_map(adjust).take(64).collect()
    }

    fn warp(&self, body: usize) -> Option<Warp> {
        let w = self.kid(body, "prstTxWarp")?;
        let name = self.attr(w, "prst")?;
        (name != NO_WARP).then(|| Warp {
            name,
            adjusts: self.adjusts(w),
        })
    }

    /// The fill that is a child of an element.
    pub fn fill(&self, i: usize) -> Option<ShapeFill> {
        self.tree.nodes[i].children.iter().find_map(|c| {
            Some(match self.tree.nodes[*c].local.as_str() {
                "noFill" => ShapeFill::None,
                "solidFill" => match self.color(*c) {
                    Some(color) => ShapeFill::Solid(color),
                    None => ShapeFill::Other,
                },
                "gradFill" => match self.gradient(*c) {
                    Some(g) => ShapeFill::Gradient(g),
                    None => ShapeFill::Other,
                },
                "blipFill" | "pattFill" | "grpFill" => ShapeFill::Other,
                _ => return None,
            })
        })
    }

    /// The colour in an element.
    pub fn color(&self, i: usize) -> Option<Color> {
        let c = *self.tree.nodes[i].children.first()?;
        let rgb = |v: Option<String>| {
            let v = v.filter(|v| v.len() == 6)?;
            Some(Color::Rgb(u32::from_str_radix(&v, 16).ok()?))
        };
        let change = |local: &str| {
            let at = self.kid(c, local)?;
            // 100000 is the whole.
            let v = self.number(at, "val")?.clamp(0, 100_000);
            Some(((v * 255 + 50_000) / 100_000) as u8)
        };
        match self.tree.nodes[c].local.as_str() {
            "srgbClr" => rgb(self.attr(c, "val")),
            "sysClr" => rgb(self.attr(c, "lastClr")).or(Some(Color::Auto)),
            "prstClr" => Some(match self.attr(c, "val")?.as_str() {
                "black" => Color::Rgb(0),
                "white" => Color::Rgb(0xFF_FFFF),
                "red" => Color::Rgb(0xFF_0000),
                "green" => Color::Rgb(0x00_8000),
                "blue" => Color::Rgb(0x00_00FF),
                "yellow" => Color::Rgb(0xFF_FF00),
                _ => return None,
            }),
            "schemeClr" => {
                let name = self.attr(c, "val")?;
                let color = SCHEME.iter().find(|s| s.1 == name)?.0;
                // Word lightens with a share of the colour and the rest
                // white, and darkens with a share alone.
                let (tint, shade) = match (change("lumMod"), change("lumOff")) {
                    (Some(m), Some(_)) => (Some(m), None),
                    (Some(m), None) => (None, Some(m)),
                    _ => (change("tint"), change("shade")),
                };
                Some(Color::Theme { color, tint, shade })
            }
            _ => None,
        }
    }
}

/// The colour of a line that is filled with this.
pub(crate) fn line_color(f: ShapeFill) -> Color {
    match f {
        ShapeFill::Solid(c) => c,
        ShapeFill::Gradient(mut g) => g.stops.swap_remove(0).color,
        ShapeFill::None | ShapeFill::Other => Color::Auto,
    }
}

/// 360 degrees.
const TURN: i64 = 21_600_000;

/// How thick a line of Office's theme is.
fn usual_width(line: u8) -> Emu {
    [6350, 12_700, 19_050][usize::from(line.clamp(1, 3)) - 1]
}

const FROM_X: [(FromX, &str); 8] = [
    (FromX::Page, "page"),
    (FromX::Margin, "margin"),
    (FromX::Column, "column"),
    (FromX::Character, "character"),
    (FromX::LeftMargin, "leftMargin"),
    (FromX::RightMargin, "rightMargin"),
    (FromX::InsideMargin, "insideMargin"),
    (FromX::OutsideMargin, "outsideMargin"),
];

const FROM_Y: [(FromY, &str); 8] = [
    (FromY::Page, "page"),
    (FromY::Margin, "margin"),
    (FromY::Paragraph, "paragraph"),
    (FromY::Line, "line"),
    (FromY::TopMargin, "topMargin"),
    (FromY::BottomMargin, "bottomMargin"),
    (FromY::InsideMargin, "insideMargin"),
    (FromY::OutsideMargin, "outsideMargin"),
];

const SCHEME: [(ThemeColor, &str); 16] = [
    (ThemeColor::Dark1, "dk1"),
    (ThemeColor::Light1, "lt1"),
    (ThemeColor::Dark2, "dk2"),
    (ThemeColor::Light2, "lt2"),
    (ThemeColor::Accent1, "accent1"),
    (ThemeColor::Accent2, "accent2"),
    (ThemeColor::Accent3, "accent3"),
    (ThemeColor::Accent4, "accent4"),
    (ThemeColor::Accent5, "accent5"),
    (ThemeColor::Accent6, "accent6"),
    (ThemeColor::Hyperlink, "hlink"),
    (ThemeColor::FollowedHyperlink, "folHlink"),
    (ThemeColor::Text1, "tx1"),
    (ThemeColor::Background1, "bg1"),
    (ThemeColor::Text2, "tx2"),
    (ThemeColor::Background2, "bg2"),
];

// ---------------------------------------------------------------------------
// Writing

/// The element of a colour, with `a:` as the prefix. `auto` is what the
/// automatic colour is here.
pub(crate) fn color(c: &Color, auto: u32) -> String {
    let share = |v: u8| (i64::from(v) * 100_000 + 127) / 255;
    match c {
        Color::Auto => format!("<a:srgbClr val=\"{auto:06X}\"/>"),
        Color::Rgb(v) => format!("<a:srgbClr val=\"{:06X}\"/>", v & 0xFF_FFFF),
        Color::Theme { color, tint, shade } => {
            let name = SCHEME.iter().find(|s| s.0 == *color);
            let name = name.map_or("tx1", |s| s.1);
            let change = match (tint, shade) {
                (Some(t), _) => {
                    let t = share(*t);
                    let rest = 100_000 - t;
                    format!("<a:lumMod val=\"{t}\"/><a:lumOff val=\"{rest}\"/>")
                }
                (None, Some(s)) => format!("<a:lumMod val=\"{}\"/>", share(*s)),
                (None, None) => return format!("<a:schemeClr val=\"{name}\"/>"),
            };
            format!("<a:schemeClr val=\"{name}\">{change}</a:schemeClr>")
        }
        Color::Mixed { color, white, left } => {
            let name = SCHEME.iter().find(|s| s.0 == *color);
            let name = name.map_or("tx1", |s| s.1);
            let change = if *white { "tint" } else { "shade" };
            format!("<a:schemeClr val=\"{name}\"><a:{change} val=\"{left}\"/></a:schemeClr>")
        }
    }
}

/// The same with an opacity.
fn color_alpha(c: &Color, auto: u32, alpha: u32) -> String {
    let e = color(c, auto);
    if alpha >= OPAQUE {
        return e;
    }
    let alpha = format!("<a:alpha val=\"{alpha}\"/>");
    match e.strip_suffix("/>") {
        Some(tag) => format!("{tag}>{alpha}</{}>", xml::tag_name(&e)),
        None => {
            let end = e.rfind("</").unwrap_or(e.len());
            format!("{}{alpha}{}", &e[..end], &e[end..])
        }
    }
}

fn fill(f: &ShapeFill, clear: u32) -> String {
    match f {
        // There is no markup for another fill, so nothing to go back to.
        ShapeFill::None | ShapeFill::Other => "<a:noFill/>".into(),
        ShapeFill::Solid(c) => format!(
            "<a:solidFill>{}</a:solidFill>",
            color_alpha(c, 0xFF_FFFF, OPAQUE.saturating_sub(clear))
        ),
        ShapeFill::Gradient(g) => gradient(g),
    }
}

pub(crate) fn gradient(g: &Gradient) -> String {
    let stop = |s: &GradientStop| {
        let color = color_alpha(&s.color, 0xFF_FFFF, s.alpha);
        format!("<a:gs pos=\"{}\">{color}</a:gs>", s.position.min(100_000))
    };
    let stops: String = g.stops.iter().map(stop).collect();
    let path = |p: &str| {
        format!(
            "<a:path path=\"{p}\"><a:fillToRect l=\"50000\" t=\"50000\" r=\"50000\" b=\"50000\"/></a:path>"
        )
    };
    let way = match g.shape {
        GradientShape::Linear { angle } => {
            let angle = i64::from(angle).rem_euclid(TURN);
            format!("<a:lin ang=\"{angle}\" scaled=\"0\"/>")
        }
        GradientShape::Circle => path("circle"),
        GradientShape::Rectangle => path("rect"),
        GradientShape::Outline => path("shape"),
    };
    format!("<a:gradFill rotWithShape=\"1\"><a:gsLst>{stops}</a:gsLst>{way}</a:gradFill>")
}

pub(crate) fn shadow(s: &Shadow) -> String {
    let size = |v: Emu| v.clamp(0, 20_116_800);
    format!(
        "<a:outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\" algn=\"ctr\" rotWithShape=\"0\">{}</a:outerShdw>",
        size(s.blur),
        size(s.distance),
        i64::from(s.direction).rem_euclid(TURN),
        color_alpha(&s.color, 0, s.alpha)
    )
}

pub(crate) fn glow(g: &Glow) -> String {
    format!(
        "<a:glow rad=\"{}\">{}</a:glow>",
        g.radius.clamp(0, 20_116_800),
        color_alpha(&g.color, 0, g.alpha)
    )
}

/// Straight down, as Word's own choices have it.
pub(crate) fn reflection(r: &Reflection) -> String {
    let size = |v: Emu| v.clamp(0, 20_116_800);
    format!(
        "<a:reflection blurRad=\"{}\" stA=\"{}\" stPos=\"0\" endA=\"{}\" endPos=\"{}\" dist=\"{}\" dir=\"5400000\" fadeDir=\"5400000\" sx=\"100000\" sy=\"-100000\" kx=\"0\" ky=\"0\" algn=\"bl\"/>",
        size(r.blur),
        r.alpha.min(OPAQUE),
        r.end_alpha.min(OPAQUE),
        r.size.min(OPAQUE),
        size(r.distance),
    )
}

pub(crate) fn dash(d: Dash) -> String {
    match d == Dash::default() {
        true => String::new(),
        false => format!("<a:prstDash val=\"{}\"/>", d.name()),
    }
}

fn line_end(local: &str, e: LineEnd) -> String {
    match e.kind {
        EndKind::None => String::new(),
        kind => format!(
            "<a:{local} type=\"{}\" w=\"{}\" len=\"{}\"/>",
            kind.name(),
            e.width.name(),
            e.length.name()
        ),
    }
}

fn line(l: &Option<ShapeLine>) -> String {
    match l {
        None => "<a:ln><a:noFill/></a:ln>".into(),
        Some(l) => {
            let color = color(&l.color, 0);
            let w = match l.themed {
                Some(_) => String::new(),
                None => format!(" w=\"{}\"", l.width.clamp(0, 20_116_800)),
            };
            format!(
                "<a:ln{w}><a:solidFill>{color}</a:solidFill>{}{}{}</a:ln>",
                dash(l.dash),
                line_end("headEnd", l.ends.start),
                line_end("tailEnd", l.ends.end)
            )
        }
    }
}

fn text_style(c: &Color) -> String {
    let color = color(c, 0);
    format!("<a:fontRef idx=\"minor\">{color}</a:fontRef>")
}

fn anchor_name(p: Place) -> &'static str {
    match p {
        Place::Center => "ctr",
        Place::End => "b",
        _ => "t",
    }
}

fn wrap(p: &Placement) -> String {
    let side = match p.side {
        WrapSide::Both => "bothSides",
        WrapSide::Left => "left",
        WrapSide::Right => "right",
        WrapSide::Largest => "largest",
    };
    let outlined = |name: &str| {
        let line = [(0, 21_600), (21_600, 21_600), (21_600, 0), (0, 0)]
            .map(|(x, y)| format!("<wp:lineTo x=\"{x}\" y=\"{y}\"/>"))
            .concat();
        format!(
            "<wp:{name} wrapText=\"{side}\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"0\"/>\
{line}</wp:wrapPolygon></wp:{name}>"
        )
    };
    match p.wrap {
        Wrap::Square => format!("<wp:wrapSquare wrapText=\"{side}\"/>"),
        Wrap::Tight => outlined("wrapTight"),
        Wrap::Through => outlined("wrapThrough"),
        Wrap::TopAndBottom => "<wp:wrapTopAndBottom/>".into(),
        Wrap::Front | Wrap::Behind => "<wp:wrapNone/>".into(),
    }
}

fn position(name: &str, from: &str, at: Place) -> String {
    let across = name == "positionH";
    let place = match at {
        Place::At(v) => format!("<wp:posOffset>{}</wp:posOffset>", v.clamp(-FAR, FAR)),
        _ => {
            let word = match at {
                Place::Center => "center",
                Place::End if across => "right",
                Place::End => "bottom",
                Place::Inside => "inside",
                Place::Outside => "outside",
                _ if across => "left",
                _ => "top",
            };
            format!("<wp:align>{word}</wp:align>")
        }
    };
    format!("<wp:{name} relativeFrom=\"{from}\">{place}</wp:{name}>")
}

/// The attributes of a `wp:anchor` that the model knows.
fn anchor_attrs(p: &Placement) -> Vec<(String, Option<String>)> {
    let [l, t, r, b] = p.distance.map(|d| d.clamp(0, FAR).to_string());
    let behind = u8::from(p.wrap == Wrap::Behind).to_string();
    let attrs = [
        ("distT", t),
        ("distB", b),
        ("distL", l),
        ("distR", r),
        ("simplePos", "0".into()),
        ("relativeHeight", p.order.to_string()),
        ("behindDoc", behind),
    ];
    attrs.map(|(k, v)| (k.to_string(), Some(v))).into()
}

/// The markup of a new object: a `w:drawing` around `graphic`, the content
/// of its `a:graphicData` of the kind `uri`.
pub(crate) fn new_drawing(
    tag: &str,
    f: &Frame,
    n: u64,
    name: &str,
    uri: &str,
    graphic: &str,
) -> Result<String, Error> {
    let name = match f.name.as_str() {
        "" => format!("{name} {n}"),
        own => xml::escape_attr(own),
    };
    let mut about = format!("<wp:docPr id=\"{n}\" name=\"{name}\"");
    if !f.description.is_empty() {
        about.push_str(&format!(" descr=\"{}\"", xml::escape_attr(&f.description)));
    }
    if f.hidden {
        about.push_str(" hidden=\"1\"");
    }
    match f.decorative {
        true => about.push_str(&format!(
            "><a:extLst xmlns:a=\"{A_NS}\">{DECORATIVE}</a:extLst></wp:docPr>"
        )),
        false => about.push_str("/>"),
    }
    let (cx, cy) = (f.width.clamp(0, MAX), f.height.clamp(0, MAX));
    let locks = match uri == PIC_NS {
        true => format!(
            "<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{A_NS}\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>"
        ),
        false => "<wp:cNvGraphicFramePr/>".into(),
    };
    let drawing = format!(
        "<{tag}><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" xmlns:wp=\"{WP_NS}\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/>{about}{locks}\
<a:graphic xmlns:a=\"{A_NS}\"><a:graphicData uri=\"{uri}\">{graphic}</a:graphicData></a:graphic>\
</wp:inline></{tag}>"
    );
    match f.placement {
        None => Ok(drawing),
        placed => place(&drawing, None, placed),
    }
}

/// `a:xfrm` for a new picture or shape.
pub(crate) fn new_xfrm(f: &Frame) -> String {
    let mut s = String::from("<a:xfrm");
    if f.rotation != 0 {
        s.push_str(&format!(" rot=\"{}\"", f.rotation));
    }
    for (on, name) in f.flip.iter().zip(["flipH", "flipV"]) {
        if *on {
            s.push_str(&format!(" {name}=\"1\""));
        }
    }
    let (cx, cy) = (f.width.clamp(0, MAX), f.height.clamp(0, MAX));
    let [x, y] = f.at.map(|v| v.clamp(-MAX, MAX));
    s + &format!("><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>")
}

pub(crate) fn src_rect(c: &Crop) -> String {
    let sides = [("l", c.left), ("t", c.top), ("r", c.right), ("b", c.bottom)];
    let sides = sides.iter().filter(|(_, v)| *v != 0);
    let sides: String = sides.map(|(k, v)| format!(" {k}=\"{v}\"")).collect();
    match sides.as_str() {
        "" => String::new(),
        s => format!("<a:srcRect{s}/>"),
    }
}

/// Marks an object that needs no alternative text.
pub(crate) const DECORATIVE: &str = "<a:ext uri=\"{C183D7F6-B498-43B3-948B-1728B52AA6E4}\">\
<adec:decorative xmlns:adec=\"http://schemas.microsoft.com/office/drawing/2017/decorative\" val=\"1\"/></a:ext>";

/// The form of a shape. Word calls a file with a name it does not know
/// corrupted.
fn new_form(form: &str, adjusts: &[(String, i64)], custom: Option<&CustomForm>) -> String {
    if let Some(c) = custom.filter(|_| form == CUSTOM_FORM) {
        return c.raw.to_string();
    }
    let known = FORMS.split_ascii_whitespace().any(|f| f == form);
    let form = if known { form } else { "rect" };
    let guides = new_adjusts(adjusts);
    format!("<a:prstGeom prst=\"{form}\">{guides}</a:prstGeom>")
}

fn new_adjusts(adjusts: &[(String, i64)]) -> String {
    let guides = adjusts.iter().map(|(name, v)| {
        let name = xml::escape_attr(name);
        format!("<a:gd name=\"{name}\" fmla=\"val {v}\"/>")
    });
    let guides: String = guides.collect();
    match guides.as_str() {
        "" => "<a:avLst/>".into(),
        g => format!("<a:avLst>{g}</a:avLst>"),
    }
}

/// `ST_TextShapeType` for text that is not bent.
const NO_WARP: &str = "textNoShape";

/// As in [`new_form`], only a name that the format has gets into the file.
fn new_warp(w: Option<&Warp>) -> String {
    let known = w.filter(|w| ed_shapes::warp(&w.name).is_some());
    let form = known.map_or(NO_WARP, |w| &w.name);
    let guides = new_adjusts(known.map_or(&[], |w| &w.adjusts));
    format!("<a:prstTxWarp prst=\"{form}\">{guides}</a:prstTxWarp>")
}

/// What changes the colours of a picture, in its `a:blip`.
pub(crate) fn tone(t: &Tone) -> String {
    let mut s = String::new();
    if t.gray {
        s.push_str("<a:grayscl/>");
    }
    let share = |v: i32| v.clamp(-100_000, 100_000);
    if (t.bright, t.contrast) != (0, 0) {
        let (b, c) = (share(t.bright), share(t.contrast));
        s.push_str(&format!("<a:lum bright=\"{b}\" contrast=\"{c}\"/>"));
    }
    s
}

/// `ST_ShapeType`.
const FORMS: &str = "line lineInv triangle rtTriangle rect diamond parallelogram trapezoid \
    nonIsoscelesTrapezoid pentagon hexagon heptagon octagon decagon dodecagon star4 star5 star6 \
    star7 star8 star10 star12 star16 star24 star32 roundRect round1Rect round2SameRect \
    round2DiagRect snipRoundRect snip1Rect snip2SameRect snip2DiagRect plaque ellipse teardrop \
    homePlate chevron pieWedge pie blockArc donut noSmoking rightArrow leftArrow upArrow \
    downArrow stripedRightArrow notchedRightArrow bentUpArrow leftRightArrow upDownArrow \
    leftUpArrow leftRightUpArrow quadArrow leftArrowCallout rightArrowCallout upArrowCallout \
    downArrowCallout leftRightArrowCallout upDownArrowCallout quadArrowCallout bentArrow \
    uturnArrow circularArrow leftCircularArrow leftRightCircularArrow curvedRightArrow \
    curvedLeftArrow curvedUpArrow curvedDownArrow swooshArrow cube can lightningBolt heart sun \
    moon smileyFace irregularSeal1 irregularSeal2 foldedCorner bevel frame halfFrame corner \
    diagStripe chord arc leftBracket rightBracket leftBrace rightBrace bracketPair bracePair \
    straightConnector1 bentConnector2 bentConnector3 bentConnector4 bentConnector5 \
    curvedConnector2 curvedConnector3 curvedConnector4 curvedConnector5 callout1 callout2 \
    callout3 accentCallout1 accentCallout2 accentCallout3 borderCallout1 borderCallout2 \
    borderCallout3 accentBorderCallout1 accentBorderCallout2 accentBorderCallout3 \
    wedgeRectCallout wedgeRoundRectCallout wedgeEllipseCallout cloudCallout cloud ribbon \
    ribbon2 ellipseRibbon ellipseRibbon2 leftRightRibbon verticalScroll horizontalScroll wave \
    doubleWave plus flowChartProcess flowChartDecision flowChartInputOutput \
    flowChartPredefinedProcess flowChartInternalStorage flowChartDocument \
    flowChartMultidocument flowChartTerminator flowChartPreparation flowChartManualInput \
    flowChartManualOperation flowChartConnector flowChartPunchedCard flowChartPunchedTape \
    flowChartSummingJunction flowChartOr flowChartCollate flowChartSort flowChartExtract \
    flowChartMerge flowChartOfflineStorage flowChartOnlineStorage flowChartMagneticTape \
    flowChartMagneticDisk flowChartMagneticDrum flowChartDisplay flowChartDelay \
    flowChartAlternateProcess flowChartOffpageConnector actionButtonBlank actionButtonHome \
    actionButtonHelp actionButtonInformation actionButtonForwardNext \
    actionButtonBackPrevious actionButtonEnd actionButtonBeginning actionButtonReturn \
    actionButtonDocument actionButtonSound actionButtonMovie gear6 gear9 funnel mathPlus \
    mathMinus mathMultiply mathDivide mathEqual mathNotEqual cornerTabs squareTabs \
    plaqueTabs chartX chartStar chartPlus";

/// The content of a new `wps:wsp`. `text` is its `w:txbxContent`; `about`
/// says what it is called, in a group.
pub(crate) fn new_shape(s: &Shape, frame: &Frame, about: &str, text: Option<&str>) -> String {
    let kind = match text {
        Some(_) => "<wps:cNvSpPr txBox=\"1\"/>",
        None => "<wps:cNvSpPr/>",
    };
    let style = match (&s.text_color, theme_refs(s)) {
        (None, (0, 0)) => String::new(),
        _ => new_style(s),
    };
    let text = text.map(|t| format!("<wps:txbx>{t}</wps:txbx>"));
    let grow = if s.grow {
        "<a:spAutoFit/>"
    } else {
        "<a:noAutofit/>"
    };
    let warp = s.warp.as_ref().map(|w| new_warp(Some(w)));
    let warp = warp.unwrap_or_default();
    let [l, t, r, b] = s.insets.map(|v| v.clamp(-FAR, FAR));
    format!(
        "<wps:wsp>{about}{kind}<wps:spPr>{}</wps:spPr>\
{style}{}<wps:bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" lIns=\"{l}\" tIns=\"{t}\" rIns=\"{r}\" \
bIns=\"{b}\" anchor=\"{}\" anchorCtr=\"0\">{warp}{grow}</wps:bodyPr></wps:wsp>",
        Look::from(s).parts(frame).concat(),
        text.unwrap_or_default(),
        anchor_name(s.text_place),
    )
}

/// The line and the effect of the theme that a shape has, 0 for none.
fn theme_refs(s: &Shape) -> (u8, u8) {
    let line = s.line.as_ref().and_then(|l| l.themed);
    (line.unwrap_or(0).min(3), s.effect.unwrap_or(0).min(3))
}

fn theme_ref(name: &str, i: u8) -> String {
    format!("<a:{name} idx=\"{i}\"><a:schemeClr val=\"accent1\"/></a:{name}>")
}

/// A `wps:style` with the colour of the text and what follows the theme.
fn new_style(s: &Shape) -> String {
    let (line, effect) = theme_refs(s);
    let font = s.text_color.as_ref().map(text_style);
    format!(
        "<wps:style>{}{}{}{}</wps:style>",
        theme_ref("lnRef", line),
        theme_ref("fillRef", 0),
        theme_ref("effectRef", effect),
        font.unwrap_or(PLAIN_FONT.into())
    )
}

const PLAIN_FONT: &str = "<a:fontRef idx=\"minor\"/>";

/// Edits of one piece of markup.
pub(crate) struct Patch<'a> {
    view: View<'a>,
    edits: Vec<(std::ops::Range<usize>, String)>,
}

impl<'a> Patch<'a> {
    pub fn new(view: View<'a>) -> Self {
        Patch {
            view,
            edits: Vec::new(),
        }
    }

    pub fn view(&self) -> View<'a> {
        self.view
    }

    pub fn done(self) -> String {
        xml::splice(self.view.xml, self.edits)
    }

    pub fn replace(&mut self, range: std::ops::Range<usize>, new: String) {
        self.edits.push((range, new));
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn attrs(&mut self, i: usize, new: &[(&str, Option<String>)]) -> Result<(), Error> {
        let n = &self.view.tree.nodes[i];
        let tag = n.tag(self.view.xml);
        // Names in the file may have a prefix, as `r:embed` has.
        let there = xml::tag_attrs(tag, "drawing")?;
        let new: Vec<_> = new
            .iter()
            .map(|(k, v)| {
                let name = there.iter().find(|(t, _)| xml::local_of(t) == *k);
                (name.map_or(k.to_string(), |(t, _)| t.clone()), v.clone())
            })
            .collect();
        let new = xml::set_attrs(tag, &new, "drawing")?;
        if new != tag {
            self.edits.push((n.start..n.tag_end, new));
        }
        Ok(())
    }

    /// Puts `new`, written with the prefix `a`, in place of the first child
    /// with one of these names. Without such a child it goes after the last
    /// one of `after`, or first.
    fn child(&mut self, i: usize, names: &[&str], after: &[&str], new: String) {
        let view = self.view;
        let node = &view.tree.nodes[i];
        let is = |c: &&usize, names: &[&str]| names.contains(&view.tree.nodes[**c].local.as_str());
        if let Some(c) = node.children.iter().find(|c| is(c, names)) {
            let range = view.tree.nodes[*c].range();
            self.edits.push((range, declare(&new)));
        } else if node.empty {
            let tag = node.tag(view.xml);
            let name = xml::tag_name(tag);
            let whole = format!("{}{}</{name}>", xml::open_tag(tag), declare(&new));
            self.edits.push((node.range(), whole));
        } else {
            let last = node.children.iter().rev().find(|c| is(c, after));
            let at = last.map_or(node.tag_end, |c| view.tree.nodes[*c].end);
            self.edits.push((at..at, declare(&new)));
        }
    }

    /// Size, rotation and description; the place needs [`place`].
    pub fn frame(
        &mut self,
        holder: usize,
        content: usize,
        was: &Frame,
        now: &Frame,
    ) -> Result<(), Error> {
        let view = self.view;
        let xfrm = view.xfrm(content);
        if (was.width, was.height) != (now.width, now.height) {
            let size = [now.width, now.height].map(|v| Some(v.clamp(0, MAX).to_string()));
            let [cx, cy] = size;
            let size = [("cx", cx), ("cy", cy)];
            if let Some(e) = view.kid(holder, "extent") {
                self.attrs(e, &size)?;
            }
            if let Some(e) = xfrm.and_then(|x| view.kid(x, "ext")) {
                self.attrs(e, &size)?;
            }
            // A size as a share of the page would win over this one.
            for name in ["sizeRelH", "sizeRelV"] {
                if let Some(c) = view.kid(holder, name) {
                    self.replace(view.tree.nodes[c].range(), String::new());
                }
            }
        }
        if was.at != now.at
            && let Some(e) = xfrm.and_then(|x| view.kid(x, "off"))
        {
            let [x, y] = now.at.map(|v| Some(v.clamp(-MAX, MAX).to_string()));
            self.attrs(e, &[("x", x), ("y", y)])?;
        }
        if (was.rotation, was.flip) != (now.rotation, now.flip)
            && let Some(x) = xfrm
        {
            let flag = |on: bool| on.then(|| "1".to_string());
            let turn = (now.rotation != 0).then(|| now.rotation.to_string());
            self.attrs(
                x,
                &[
                    ("rot", turn),
                    ("flipH", flag(now.flip[0])),
                    ("flipV", flag(now.flip[1])),
                ],
            )?;
        }
        let about = |f: &Frame| {
            (
                f.name.clone(),
                f.description.clone(),
                f.hidden,
                f.decorative,
            )
        };
        if about(was) != about(now)
            && let Some(d) = view
                .kid(holder, "docPr")
                .or_else(|| view.part_about(content))
        {
            self.about(d, was, now)?;
        }
        Ok(())
    }

    /// The `wp:docPr` with other words.
    fn about(&mut self, d: usize, was: &Frame, now: &Frame) -> Result<(), Error> {
        let view = self.view;
        let node = &view.tree.nodes[d];
        let mut attrs = Vec::new();
        if was.name != now.name {
            attrs.push(("name".to_string(), Some(now.name.clone())));
        }
        if was.description != now.description {
            let text = (!now.description.is_empty()).then(|| now.description.clone());
            attrs.push(("descr".to_string(), text));
        }
        if was.hidden != now.hidden {
            let hidden = now.hidden.then(|| "1".to_string());
            attrs.push(("hidden".to_string(), hidden));
        }
        let tag = xml::set_attrs(node.tag(view.xml), &attrs, "drawing")?;
        if was.decorative == now.decorative {
            self.replace(node.start..node.tag_end, tag);
            return Ok(());
        }
        let mark = view.decorative(d).map(|m| m.0);
        let list = view.kid(d, "extLst");
        let mut rest = String::new();
        for k in &node.children {
            if Some(*k) != list {
                rest.push_str(view.tree.nodes[*k].text(view.xml));
            }
        }
        let others = list.map_or(&[][..], |l| &view.tree.nodes[l].children);
        let mut others: String = others
            .iter()
            .filter(|e| Some(**e) != mark)
            .map(|e| view.tree.nodes[*e].text(view.xml))
            .collect();
        if now.decorative {
            others.push_str(&declare(DECORATIVE));
        }
        if !others.is_empty() {
            let open = list.map(|l| xml::open_tag(view.tree.nodes[l].tag(view.xml)));
            let open = open.unwrap_or_else(|| declare("<a:extLst>"));
            rest.push_str(&format!("{open}{others}</{}>", xml::tag_name(&open)));
        }
        let new = match rest.as_str() {
            "" if node.empty => tag,
            r => format!("{}{r}</{}>", xml::open_tag(&tag), xml::tag_name(&tag)),
        };
        self.replace(node.range(), new);
        Ok(())
    }

    /// The colours of a picture.
    pub fn tone(&mut self, blip: usize, now: &Tone) {
        let view = self.view;
        let node = &view.tree.nodes[blip];
        let tag = node.tag(view.xml);
        let kids = || node.children.iter().map(|k| &view.tree.nodes[*k]);
        let mut inner = String::new();
        for k in kids().filter(|k| !["lum", "grayscl", "extLst"].contains(&&*k.local)) {
            inner.push_str(k.text(view.xml));
        }
        let new = Tree::parse(&tone(now), 0..tone(now).len(), "drawing");
        if let Ok(new) = new {
            for i in &new.top {
                inner.push_str(&declare(new.nodes[*i].text(&tone(now))));
            }
        }
        for k in kids().filter(|k| k.local == "extLst") {
            inner.push_str(k.text(view.xml));
        }
        let new = format!("{}{inner}</{}>", xml::open_tag(tag), xml::tag_name(tag));
        self.replace(node.range(), new);
    }

    /// The outline, fill, line and shadow in the `spPr` of a picture or
    /// shape. `form` says whether it has another outline.
    pub fn look(
        &mut self,
        content: usize,
        frame: &Frame,
        was: Look,
        now: Look,
        form: bool,
    ) -> Result<(), Error> {
        const FORM: &[&str] = &["prstGeom", "custGeom"];
        const FILLS: &[&str] = &[
            "noFill",
            "solidFill",
            "gradFill",
            "blipFill",
            "pattFill",
            "grpFill",
        ];
        let view = self.view;
        let Some(pr) = view.kid(content, "spPr") else {
            return Ok(());
        };
        let node = &view.tree.nodes[pr];
        if node.empty {
            let name = xml::tag_name(node.tag(view.xml));
            let new = now.parts(frame).map(|n| declare(&n)).concat();
            let tag = xml::open_tag(node.tag(view.xml));
            self.replace(node.range(), format!("{tag}{new}</{name}>"));
            return Ok(());
        }
        // Edits at one place go in this order, which is the file's.
        if form {
            self.child(pr, FORM, &["xfrm"], now.form);
        }
        let after = [FORM, &["xfrm"]].concat();
        if was.fill != now.fill
            && let Some(fill) = now.fill
        {
            self.child(pr, FILLS, &after, fill);
        }
        let after = [FILLS, &after].concat();
        if was.line != now.line {
            match (was.line, now.line, view.kid(pr, "ln")) {
                (Some(old), Some(new), Some(ln)) => self.line(ln, old, new)?,
                _ => self.child(pr, &["ln"], &after, line(now.line)),
            }
        }
        if was.shadow != now.shadow {
            let new = now.shadow.as_ref().map(shadow).unwrap_or_default();
            match view.kid(pr, "effectLst") {
                Some(list) => {
                    let before = ["blur", "fillOverlay", "glow", "innerShdw"];
                    self.child(list, &["outerShdw"], &before, new);
                }
                None => {
                    let after = [&["ln"], &after[..]].concat();
                    let list = format!("<a:effectLst>{new}</a:effectLst>");
                    self.child(pr, &["effectLst"], &after, list);
                }
            }
        }
        Ok(())
    }

    pub fn crop(&mut self, picture: usize, now: &Crop) {
        if let Some(f) = self.view.kid(picture, "blipFill") {
            self.child(f, &["srcRect"], &["blip"], src_rect(now));
        }
    }

    pub fn shape(&mut self, wsp: usize, was: &Shape, now: &Shape) -> Result<(), Error> {
        self.shape_in(wsp, &now.into(), was, now)
    }

    pub fn shape_in(
        &mut self,
        wsp: usize,
        frame: &Frame,
        was: &Shape,
        now: &Shape,
    ) -> Result<(), Error> {
        let view = self.view;
        let form = |s: &Shape| (s.form.clone(), s.adjusts.clone(), s.custom.clone());
        let form = form(was) != form(now) && (now.form != CUSTOM_FORM || now.custom.is_some());
        self.look(wsp, frame, was.into(), now.into(), form)?;
        let (old, new) = (theme_refs(was), theme_refs(now));
        if was.text_color != now.text_color || old != new {
            match view.kid(wsp, "style") {
                Some(s) => {
                    if old.0 != new.0 {
                        self.child(s, &["lnRef"], &[], theme_ref("lnRef", new.0));
                    }
                    if old.1 != new.1 {
                        let after = ["lnRef", "fillRef"];
                        self.child(s, &["effectRef"], &after, theme_ref("effectRef", new.1));
                    }
                    if was.text_color != now.text_color {
                        let font = now.text_color.as_ref().map(text_style);
                        let font = font.unwrap_or(PLAIN_FONT.into());
                        self.child(s, &["fontRef"], &["effectRef"], font);
                    }
                }
                None => {
                    let at = view.kid(wsp, "spPr").map(|p| view.tree.nodes[p].end);
                    if let Some(at) = at {
                        let style = new_style(now).replacen(
                            "<wps:style>",
                            &format!("<wps:style xmlns:wps=\"{WPS_NS}\" xmlns:a=\"{A_NS}\">"),
                            1,
                        );
                        self.replace(at..at, style);
                    }
                }
            }
        }
        if let Some(b) = view.kid(wsp, "bodyPr") {
            let mut attrs = Vec::new();
            for (i, name) in ["lIns", "tIns", "rIns", "bIns"].into_iter().enumerate() {
                if was.insets[i] != now.insets[i] {
                    attrs.push((name, Some(now.insets[i].clamp(-FAR, FAR).to_string())));
                }
            }
            if was.text_place != now.text_place {
                attrs.push(("anchor", Some(anchor_name(now.text_place).to_string())));
            }
            if was.grow == now.grow && was.warp == now.warp {
                return self.attrs(b, &attrs);
            }
            let fit = match now.grow {
                true => "<a:spAutoFit/>",
                false => "<a:noAutofit/>",
            };
            // The tag and its children change: one edit for the element.
            let node = &view.tree.nodes[b];
            const WARP: &[&str] = &["prstTxWarp"];
            const FITS: &[&str] = &["noAutofit", "normAutofit", "spAutoFit"];
            let kids = |wanted: &dyn Fn(&str) -> bool| -> String {
                let kids = view.tree.children(b).filter(|k| wanted(&k.local));
                kids.map(|k| k.text(view.xml)).collect()
            };
            let warp = match was.warp == now.warp {
                true => kids(&|k| WARP.contains(&k)),
                false => declare(&new_warp(now.warp.as_ref())),
            };
            let fit = match was.grow == now.grow {
                true => kids(&|k| FITS.contains(&k)),
                false => declare(fit),
            };
            let rest = kids(&|k| !WARP.contains(&k) && !FITS.contains(&k));
            let tag = xml::open_tag(node.tag(view.xml));
            let attrs: Vec<_> = attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            let tag = xml::set_attrs(&tag, &attrs, "drawing")?;
            let name = xml::tag_name(&tag);
            self.replace(node.range(), format!("{tag}{warp}{fit}{rest}</{name}>"));
        }
        Ok(())
    }

    /// Another line in an `a:ln`: what did not change stays as it is.
    fn line(&mut self, ln: usize, was: &ShapeLine, now: &ShapeLine) -> Result<(), Error> {
        let view = self.view;
        let node = &view.tree.nodes[ln];
        let width = now.width.clamp(0, 20_116_800).to_string();
        let w = match (was.width, was.themed) == (now.width, now.themed) {
            true => Vec::new(),
            false => vec![("w".to_string(), now.themed.is_none().then_some(width))],
        };
        let tag = xml::set_attrs(node.tag(view.xml), &w, "drawing")?;
        let kept = |names: &[&str]| -> String {
            let kids = view.tree.children(ln);
            let kids = kids.filter(|k| names.contains(&k.local.as_str()));
            kids.map(|k| k.text(view.xml)).collect()
        };
        let part = |same: bool, names: &[&str], new: String| match same {
            true => kept(names),
            false => declare(&new),
        };
        let fill = format!("<a:solidFill>{}</a:solidFill>", color(&now.color, 0));
        let (old, new) = (&was.ends, &now.ends);
        let inner = [
            part(
                was.color == now.color,
                &["noFill", "solidFill", "gradFill", "pattFill"],
                fill,
            ),
            part(
                was.dash == now.dash,
                &["prstDash", "custDash"],
                dash(now.dash),
            ),
            kept(&["round", "bevel", "miter"]),
            part(
                old.start == new.start,
                &["headEnd"],
                line_end("headEnd", new.start),
            ),
            part(
                old.end == new.end,
                &["tailEnd"],
                line_end("tailEnd", new.end),
            ),
            kept(&["extLst"]),
        ];
        let name = xml::tag_name(&tag);
        let new = format!("{}{}</{name}>", xml::open_tag(&tag), inner.concat());
        self.replace(node.range(), new);
        Ok(())
    }
}

/// An element written with the prefix `a`, with the prefix declared: the
/// file may use another.
fn declare(new: &str) -> String {
    let end = new.find([' ', '/', '>']).unwrap_or(new.len());
    match new {
        "" => String::new(),
        _ => format!("{} xmlns:a=\"{A_NS}\"{}", &new[..end], &new[end..]),
    }
}

/// Moves the object in a `w:drawing`, or in what holds one, from one place
/// to another, or into the line or out of it.
pub(crate) fn place(
    markup: &str,
    was: Option<Placement>,
    now: Option<Placement>,
) -> Result<String, Error> {
    let tree = Tree::parse(markup, 0..markup.len(), "drawing")?;
    let view = View {
        xml: markup,
        tree: &tree,
    };
    let top = tree.top.first().copied();
    let drawing = top.and_then(|t| match tree.nodes[t].local.as_str() {
        "drawing" => Some(t),
        _ => tree.find(t, "drawing"),
    });
    let Some(holder) = drawing.and_then(|d| view.holder(d)) else {
        return Ok(markup.to_string());
    };
    let node = &tree.nodes[holder];
    let attrs = xml::tag_attrs(node.tag(markup), "drawing")?;
    let mut out = String::new();
    let kid = |local: &str| -> &str {
        let k = view.kid(holder, local);
        k.map_or("", |k| tree.nodes[k].text(markup))
    };
    match now {
        None => {
            out.push_str("<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"");
            for (k, v) in attrs.iter().filter(|(k, _)| k.starts_with("xmlns")) {
                out.push_str(&format!(" {k}=\"{}\"", xml::escape_attr(v)));
            }
            out.push('>');
            for local in [
                "extent",
                "effectExtent",
                "docPr",
                "cNvGraphicFramePr",
                "graphic",
            ] {
                out.push_str(kid(local));
            }
            out.push_str("</wp:inline>");
        }
        Some(now) => {
            let start = "<wp:anchor locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">";
            let tag = match was {
                Some(_) => xml::set_attrs(
                    &xml::open_tag(node.tag(markup)),
                    &anchor_attrs(&now),
                    "drawing",
                )?,
                None => {
                    let mut all = anchor_attrs(&now);
                    let spaces = attrs.iter().filter(|(k, _)| k.starts_with("xmlns"));
                    all.extend(spaces.map(|(k, v)| (k.clone(), Some(v.clone()))));
                    xml::set_attrs(start, &all, "drawing")?
                }
            };
            out.push_str(&tag);
            out.push_str("<wp:simplePos x=\"0\" y=\"0\"/>");
            // The elements that hold the old place, unless it was given in
            // another way.
            let old = |local: &str| -> &str {
                let p = view.position(holder, local);
                let p = p.filter(|_| was.is_some() && !view.flag(holder, "simplePos"));
                p.map_or("", |(k, _)| tree.nodes[k].text(markup))
            };
            let from_x = FROM_X.iter().find(|f| f.0 == now.from_x);
            let from_y = FROM_Y.iter().find(|f| f.0 == now.from_y);
            let same_x = was.is_some_and(|w| (w.from_x, w.x) == (now.from_x, now.x));
            let same_y = was.is_some_and(|w| (w.from_y, w.y) == (now.from_y, now.y));
            match old("positionH") {
                p if same_x && !p.is_empty() => out.push_str(p),
                _ => {
                    let from = from_x.map_or("column", |f| f.1);
                    out.push_str(&position("positionH", from, now.x));
                }
            }
            match old("positionV") {
                p if same_y && !p.is_empty() => out.push_str(p),
                _ => {
                    let from = from_y.map_or("paragraph", |f| f.1);
                    out.push_str(&position("positionV", from, now.y));
                }
            }
            out.push_str(kid("extent"));
            out.push_str(kid("effectExtent"));
            let kept = tree.children(holder).find(|c| c.local.starts_with("wrap"));
            match (was, kept) {
                (Some(w), Some(k)) if (w.wrap, w.side) == (now.wrap, now.side) => {
                    out.push_str(k.text(markup));
                }
                _ => out.push_str(&wrap(&now)),
            }
            for local in [
                "docPr",
                "cNvGraphicFramePr",
                "graphic",
                "sizeRelH",
                "sizeRelV",
            ] {
                out.push_str(kid(local));
            }
            out.push_str("</wp:anchor>");
        }
    }
    // The file may use another prefix, which its own start tag then has.
    if node.prefix != "wp" {
        let from = out.find([' ', '>']).unwrap_or(0);
        out.insert_str(from, &format!(" xmlns:wp=\"{WP_NS}\""));
        if was.is_some() && now.is_some() {
            out.truncate(out.len() - "</wp:anchor>".len());
            out.push_str(&format!("</{}>", xml::tag_name(node.tag(markup))));
        }
    }
    Ok(xml::splice(markup, vec![(node.range(), out)]))
}
