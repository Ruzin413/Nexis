//! DrawingML as Word uses it: where a picture, chart or shape is, how large
//! it is and how it looks. The same functions read a drawing from a file and
//! find out, when it is written, what of its markup has to change.

use ed_model::doc::*;

use crate::Error;
use crate::xml::{self, Tree};

pub(crate) const WP_NS: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub(crate) const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(crate) const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub(crate) const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
pub(crate) const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub(crate) const WPS_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// The largest size and distance that DrawingML allows.
const MAX: Emu = 27_273_042_316_900;
/// `ST_PositionOffset` is a 32-bit number.
const FAR: Emu = i32::MAX as Emu;

/// Size and place, which pictures, charts and shapes share.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    pub width: Emu,
    pub height: Emu,
    pub rotation: i32,
    pub flip: [bool; 2],
    pub placement: Option<Placement>,
    pub description: String,
}

impl From<&Image> for Frame {
    fn from(i: &Image) -> Self {
        Frame {
            width: i.width,
            height: i.height,
            rotation: i.rotation,
            flip: i.flip,
            placement: i.placement,
            description: i.description.clone(),
        }
    }
}

impl From<&Shape> for Frame {
    fn from(s: &Shape) -> Self {
        Frame {
            width: s.width,
            height: s.height,
            rotation: s.rotation,
            flip: s.flip,
            placement: s.placement,
            description: s.description.clone(),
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
            _ => return None,
        };
        Some((name, self.kid(data, element)?))
    }

    /// The `a:xfrm` of a picture or shape.
    fn xfrm(&self, content: usize) -> Option<usize> {
        self.path(content, &["spPr", "xfrm"])
    }

    pub fn frame(&self, holder: usize, content: usize) -> Frame {
        let extent = self.kid(holder, "extent");
        let size = |a: &str| {
            let v = extent.and_then(|e| self.number(e, a));
            v.unwrap_or(0).clamp(0, MAX)
        };
        let xfrm = self.xfrm(content);
        let description = self.kid(holder, "docPr");
        let description = description.and_then(|d| self.attr(d, "descr"));
        Frame {
            width: size("cx"),
            height: size("cy"),
            rotation: xfrm
                .and_then(|x| self.number(x, "rot"))
                .map_or(0, |r| (r % 21_600_000) as i32),
            flip: ["flipH", "flipV"].map(|a| xfrm.is_some_and(|x| self.flag(x, a))),
            placement: self.placement(holder),
            description: description.unwrap_or_default(),
        }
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
        let side = |a: &str| -> i32 {
            let Some(v) = self.attr(r, a) else {
                return 0;
            };
            let v = match v.strip_suffix('%') {
                Some(p) => p.parse::<f64>().map_or(0, |p| (p * 1000.0) as i64),
                None => v.parse().unwrap_or(0),
            };
            v.clamp(i32::MIN.into(), i32::MAX.into()) as i32
        };
        Crop {
            left: side("l"),
            top: side("t"),
            right: side("r"),
            bottom: side("b"),
        }
    }

    /// The shape in a `wps:wsp`, without its text.
    pub fn shape(&self, holder: usize, wsp: usize) -> Shape {
        let frame = self.frame(holder, wsp);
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
            Some(ShapeFill::Solid(c)) => Some(c),
            Some(ShapeFill::Other) => Some(Color::Auto),
            None => themed.as_ref().map(|(_, c)| c.clone()),
        };
        let line = color.map(|color| ShapeLine {
            color,
            width: ln.and_then(|l| self.number(l, "w")).map_or_else(
                || {
                    themed
                        .as_ref()
                        .map_or(9525, |(n, _)| THEME_LINES[(*n).min(3) as usize])
                },
                |w| w.clamp(0, 20_116_800),
            ),
        });
        let font = style.and_then(|s| self.kid(s, "fontRef"));
        let body = self.kid(wsp, "bodyPr");
        let inset = |a: &str, usual: Emu| {
            let v = body.and_then(|b| self.number(b, a));
            v.unwrap_or(usual).clamp(-FAR, FAR)
        };
        Shape {
            form,
            width: frame.width,
            height: frame.height,
            rotation: frame.rotation,
            flip: frame.flip,
            placement: frame.placement,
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
            description: frame.description,
            origin: None,
        }
    }

    /// The fill that is a child of an element.
    fn fill(&self, i: usize) -> Option<ShapeFill> {
        self.tree.nodes[i].children.iter().find_map(|c| {
            Some(match self.tree.nodes[*c].local.as_str() {
                "noFill" => ShapeFill::None,
                "solidFill" => match self.color(*c) {
                    Some(color) => ShapeFill::Solid(color),
                    None => ShapeFill::Other,
                },
                "gradFill" | "blipFill" | "pattFill" | "grpFill" => ShapeFill::Other,
                _ => return None,
            })
        })
    }

    /// The colour in an element.
    fn color(&self, i: usize) -> Option<Color> {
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

/// The widths of the three lines of Office's themes.
const THEME_LINES: [Emu; 4] = [0, 6350, 12_700, 19_050];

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
fn color(c: &Color, auto: u32) -> String {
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
    }
}

fn fill(f: &ShapeFill) -> String {
    match f {
        // There is no markup for another fill, so nothing to go back to.
        ShapeFill::None | ShapeFill::Other => "<a:noFill/>".into(),
        ShapeFill::Solid(c) => format!("<a:solidFill>{}</a:solidFill>", color(c, 0xFF_FFFF)),
    }
}

fn line(l: &Option<ShapeLine>) -> String {
    match l {
        None => "<a:ln><a:noFill/></a:ln>".into(),
        Some(l) => {
            let (w, color) = (l.width.clamp(0, 20_116_800), color(&l.color, 0));
            format!("<a:ln w=\"{w}\"><a:solidFill>{color}</a:solidFill></a:ln>")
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
    let descr = match f.description.as_str() {
        "" => String::new(),
        d => format!(" descr=\"{}\"", xml::escape_attr(d)),
    };
    let (cx, cy) = (f.width.clamp(0, MAX), f.height.clamp(0, MAX));
    let locks = match uri == PIC_NS {
        true => format!(
            "<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{A_NS}\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>"
        ),
        false => "<wp:cNvGraphicFramePr/>".into(),
    };
    let drawing = format!(
        "<{tag}><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" xmlns:wp=\"{WP_NS}\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"{name} {n}\"{descr}/>{locks}\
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
    s + &format!("><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>")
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

/// The form of a shape. Word calls a file with a name it does not know
/// corrupted.
fn new_form(s: &Shape) -> String {
    let known = FORMS.split_ascii_whitespace().any(|f| f == s.form);
    let form = if known { s.form.as_str() } else { "rect" };
    format!("<a:prstGeom prst=\"{form}\"><a:avLst/></a:prstGeom>")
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

/// The content of a new `wps:wsp`. `text` is its `w:txbxContent`.
pub(crate) fn new_shape(s: &Shape, text: Option<&str>) -> String {
    let kind = match text {
        Some(_) => "<wps:cNvSpPr txBox=\"1\"/>",
        None => "<wps:cNvSpPr/>",
    };
    let style = s.text_color.as_ref().map(new_style).unwrap_or_default();
    let text = text.map(|t| format!("<wps:txbx>{t}</wps:txbx>"));
    let grow = if s.grow {
        "<a:spAutoFit/>"
    } else {
        "<a:noAutofit/>"
    };
    let [l, t, r, b] = s.insets.map(|v| v.clamp(-FAR, FAR));
    format!(
        "<wps:wsp>{kind}<wps:spPr>{}{}{}{}</wps:spPr>\
{style}{}<wps:bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" lIns=\"{l}\" tIns=\"{t}\" rIns=\"{r}\" \
bIns=\"{b}\" anchor=\"{}\" anchorCtr=\"0\">{grow}</wps:bodyPr></wps:wsp>",
        new_xfrm(&s.into()),
        new_form(s),
        fill(&s.fill),
        line(&s.line),
        text.unwrap_or_default(),
        anchor_name(s.text_place),
    )
}

/// A `wps:style` that says nothing but the colour of the text.
fn new_style(c: &Color) -> String {
    let none = |n: &str| format!("<a:{n} idx=\"0\"><a:schemeClr val=\"accent1\"/></a:{n}>");
    format!(
        "<wps:style>{}{}{}{}</wps:style>",
        none("lnRef"),
        none("fillRef"),
        none("effectRef"),
        text_style(c)
    )
}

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
        if was.description != now.description
            && let Some(d) = view.kid(holder, "docPr")
        {
            let text = (!now.description.is_empty()).then(|| now.description.clone());
            self.attrs(d, &[("descr", text)])?;
        }
        Ok(())
    }

    pub fn crop(&mut self, picture: usize, now: &Crop) {
        if let Some(f) = self.view.kid(picture, "blipFill") {
            self.child(f, &["srcRect"], &["blip"], src_rect(now));
        }
    }

    pub fn shape(&mut self, wsp: usize, was: &Shape, now: &Shape) -> Result<(), Error> {
        let view = self.view;
        const FORM: &[&str] = &["prstGeom", "custGeom"];
        const FILLS: &[&str] = &[
            "noFill",
            "solidFill",
            "gradFill",
            "blipFill",
            "pattFill",
            "grpFill",
        ];
        let pr = view.kid(wsp, "spPr");
        if let Some(pr) = pr
            && view.tree.nodes[pr].empty
        {
            let node = &view.tree.nodes[pr];
            let name = xml::tag_name(node.tag(view.xml));
            let new = [
                new_xfrm(&now.into()),
                new_form(now),
                fill(&now.fill),
                line(&now.line),
            ];
            let new: String = new.iter().map(|n| declare(n)).collect();
            self.replace(node.range(), format!("<{name}>{new}</{name}>"));
        } else if let Some(pr) = pr {
            // Edits at one place go in this order, which is the file's.
            if was.form != now.form && now.form != CUSTOM_FORM {
                self.child(pr, FORM, &["xfrm"], new_form(now));
            }
            if was.fill != now.fill {
                let after = [FORM, &["xfrm"]].concat();
                self.child(pr, FILLS, &after, fill(&now.fill));
            }
            if was.line != now.line {
                let ln = view.kid(pr, "ln");
                match (&now.line, ln) {
                    // Dashes and arrows stay.
                    (Some(l), Some(ln)) => {
                        let color = format!("<a:solidFill>{}</a:solidFill>", color(&l.color, 0));
                        self.line_width(ln, l.width, color)?;
                    }
                    _ => {
                        let after = [FILLS, FORM, &["xfrm"]].concat();
                        self.child(pr, &["ln"], &after, line(&now.line));
                    }
                }
            }
        }
        if was.text_color != now.text_color {
            let new = now.text_color.as_ref();
            match view.kid(wsp, "style") {
                Some(s) => {
                    let font = new.map(text_style);
                    let font = font.unwrap_or("<a:fontRef idx=\"minor\"/>".into());
                    self.child(s, &["fontRef"], &["effectRef"], font);
                }
                None => {
                    let at = view.kid(wsp, "spPr").map(|p| view.tree.nodes[p].end);
                    if let (Some(at), Some(c)) = (at, new) {
                        let style = new_style(c).replacen(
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
            if was.grow == now.grow {
                return self.attrs(b, &attrs);
            }
            let fit = match now.grow {
                true => "<a:spAutoFit/>",
                false => "<a:noAutofit/>",
            };
            // The tag and its children change: one edit for the element.
            let node = &view.tree.nodes[b];
            let mut inner = Patch::new(view);
            let fits = ["noAutofit", "normAutofit", "spAutoFit"];
            inner.child(b, &fits, &["prstTxWarp"], fit.into());
            let whole = view.xml.len() - node.end;
            let new = inner.done();
            let new = &new[node.start..new.len() - whole];
            let end = xml::root(new, "drawing")?.tag_end;
            let attrs: Vec<_> = attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            let tag = xml::set_attrs(&new[..end], &attrs, "drawing")?;
            self.replace(node.range(), format!("{tag}{}", &new[end..]));
        }
        Ok(())
    }

    fn line_width(&mut self, ln: usize, width: Emu, color: String) -> Result<(), Error> {
        let node = &self.view.tree.nodes[ln];
        let w = [(
            "w".to_string(),
            Some(width.clamp(0, 20_116_800).to_string()),
        )];
        let tag = xml::set_attrs(node.tag(self.view.xml), &w, "drawing")?;
        let fills = ["noFill", "solidFill", "gradFill", "pattFill"];
        let kids = self.view.tree.children(ln);
        let rest = kids.filter(|k| !fills.contains(&k.local.as_str()));
        let rest: String = rest.map(|k| k.text(self.view.xml)).collect();
        let name = xml::tag_name(&tag).to_string();
        let new = format!("{}{}{rest}</{name}>", xml::open_tag(&tag), declare(&color));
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
