//! Draws shapes, texts, tables and charts as the markup of a slide, and
//! remembers what it painted, to choose letters that can be read on it.
//!
//! Lengths are pixels, 96 to an inch.

use std::fmt::Write;

use ed_render::{PathCmd, Point, Rect};

use super::chart::{self, ChartData};
use super::colors::{Rgb, Set, Spec, c, contrast, over, rgb};
use super::recipe::Look;

const EMU: f64 = 9525.0;

pub(super) fn emu(v: f64) -> i64 {
    (v * EMU).round() as i64
}

pub(super) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            // A file cannot hold these.
            ch if ch < ' ' || matches!(ch, '\u{fffe}' | '\u{ffff}') => {}
            ch => out.push(ch),
        }
    }
    out
}

// ---- Fills and lines ----

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fill {
    One(Spec),
    /// From the middle to the corners of the box.
    Round(Vec<(u32, Spec)>),
    /// Along a line: 0 degrees runs to the right, 90 down.
    Along(f64, Vec<(u32, Spec)>),
    /// The page of a presentation that was not made here.
    Fixed(Rgb),
}

impl From<Spec> for Fill {
    fn from(s: Spec) -> Fill {
        Fill::One(s)
    }
}

impl Fill {
    pub fn xml(&self) -> String {
        let stops = |all: &[(u32, Spec)]| -> String {
            let one =
                |(at, s): &(u32, Spec)| format!(r#"<a:gs pos="{}">{}</a:gs>"#, at * 1000, s.xml());
            all.iter().map(one).collect()
        };
        match self {
            Fill::One(s) => format!("<a:solidFill>{}</a:solidFill>", s.xml()),
            Fill::Fixed(_) => "<a:noFill/>".into(),
            Fill::Round(s) => format!(
                r#"<a:gradFill rotWithShape="1"><a:gsLst>{}</a:gsLst><a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path></a:gradFill>"#,
                stops(s)
            ),
            Fill::Along(turn, s) => format!(
                r#"<a:gradFill rotWithShape="1"><a:gsLst>{}</a:gsLst><a:lin ang="{}" scaled="0"/></a:gradFill>"#,
                stops(s),
                (turn.rem_euclid(360.0) * 60_000.0).round()
            ),
        }
    }

    /// What it shows at a point of its box on `below`: of a gradient the
    /// nearest stop.
    fn at(&self, set: &Set, (x, y, w, h): Box4, p: (f64, f64), below: Rgb) -> Rgb {
        let nearest = |all: &[(u32, Spec)], t: f64| {
            let far = |s: &(u32, Spec)| (f64::from(s.0) / 100.0 - t).abs();
            let best = all.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
            best.map(|s| s.1)
        };
        let (dx, dy) = (p.0 - x - w / 2.0, p.1 - y - h / 2.0);
        let s = match self {
            Fill::Fixed(c) => return *c,
            Fill::One(s) => Some(*s),
            Fill::Round(all) => nearest(all, dx.hypot(dy) / (w.hypot(h) / 2.0).max(1.0)),
            Fill::Along(turn, all) => {
                let (sin, cos) = turn.to_radians().sin_cos();
                let half = ((w * cos).abs() + (h * sin).abs()).max(1.0) / 2.0;
                nearest(all, (dx * cos + dy * sin) / (2.0 * half) + 0.5)
            }
        };
        s.map_or(below, |s| {
            over(s.rgb(set), f64::from(s.alpha) / 100.0, below)
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    pub color: Spec,
    pub width: f64,
    pub dash: Option<&'static str>,
}

impl Line {
    pub fn new(color: Spec, width: f64) -> Line {
        Line {
            color,
            width,
            dash: None,
        }
    }

    fn xml(&self) -> String {
        let dash = self
            .dash
            .map_or(String::new(), |d| format!(r#"<a:prstDash val="{d}"/>"#));
        format!(
            r#"<a:ln w="{}" cap="rnd"><a:solidFill>{}</a:solidFill>{dash}<a:round/></a:ln>"#,
            emu(self.width.clamp(0.0, 200.0)),
            self.color.xml()
        )
    }
}

pub(super) fn line_xml(line: Option<Line>) -> String {
    line.map_or("<a:ln><a:noFill/></a:ln>".into(), |l| l.xml())
}

fn shadow_xml() -> String {
    format!(
        r#"<a:effectLst><a:outerShdw blurRad="{}" dist="{}" dir="5400000" algn="ctr" rotWithShape="0"><a:srgbClr val="000000"><a:alpha val="24000"/></a:srgbClr></a:outerShdw></a:effectLst>"#,
        emu(16.0),
        emu(4.0)
    )
}

// ---- Text ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    pub fn of(name: &str) -> Align {
        match name {
            "center" | "ctr" | "middle" => Align::Center,
            "right" | "r" => Align::Right,
            _ => Align::Left,
        }
    }

    pub fn xml(self) -> &'static str {
        match self {
            Align::Left => "l",
            Align::Center => "ctr",
            Align::Right => "r",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Anchor {
    Top,
    Middle,
    Bottom,
}

impl Anchor {
    pub fn of(name: &str) -> Anchor {
        match name {
            "middle" | "center" | "ctr" => Anchor::Middle,
            "bottom" | "b" => Anchor::Bottom,
            _ => Anchor::Top,
        }
    }

    pub fn xml(self) -> &'static str {
        match self {
            Anchor::Top => "t",
            Anchor::Middle => "ctr",
            Anchor::Bottom => "b",
        }
    }
}

/// How a run of letters looks; what is `None` is inherited.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Run {
    pub size: Option<f64>,
    pub color: Option<Spec>,
    pub bold: Option<bool>,
    /// In the font of titles.
    pub head: bool,
}

impl Run {
    fn xml(&self, name: &str, lang: &str) -> String {
        let mut out = format!(r#"<{name} lang="{lang}""#);
        if let Some(size) = self.size {
            let _ = write!(out, r#" sz="{}""#, (size * 100.0).round());
        }
        if let Some(b) = self.bold {
            let _ = write!(out, r#" b="{}""#, u8::from(b));
        }
        if name == "a:rPr" {
            out += r#" dirty="0""#;
        }
        let mut inside = String::new();
        if let Some(color) = self.color {
            inside += &Fill::One(color).xml();
        }
        if self.head {
            inside +=
                r#"<a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/>"#;
        }
        match inside.is_empty() {
            true => out + "/>",
            false => format!("{out}>{inside}</{name}>"),
        }
    }
}

/// One line of text as runs: **bold**, __in the accent color__, and a
/// vertical tab for a new line in the same paragraph.
pub(super) fn runs_xml(text: &str, look: Run, accent: Spec, lang: &str) -> String {
    if text.is_empty() {
        return look.xml("a:endParaRPr", lang);
    }
    let mut out = String::new();
    let mut plain = |part: &str, look: Run| {
        for (i, line) in part.split('\u{b}').enumerate() {
            if i > 0 {
                out += &format!("<a:br>{}</a:br>", look.xml("a:rPr", lang));
            }
            if !line.is_empty() {
                let props = look.xml("a:rPr", lang);
                out += &format!("<a:r>{props}<a:t>{}</a:t></a:r>", escape(line));
            }
        }
    };
    let mut rest = text;
    while !rest.is_empty() {
        let found = ["**", "__"]
            .into_iter()
            .filter_map(|m| {
                let from = rest.find(m)?;
                let long = rest[from + 2..].find(m).filter(|l| *l > 0)?;
                Some((from, long, m))
            })
            .min();
        let Some((from, long, mark)) = found else {
            plain(rest, look);
            break;
        };
        plain(&rest[..from], look);
        let marked = match mark {
            "**" => Run {
                bold: Some(true),
                ..look
            },
            _ => Run {
                color: Some(accent),
                ..look
            },
        };
        plain(&rest[from + 2..from + 2 + long], marked);
        rest = &rest[from + 2 + long + 2..];
    }
    out
}

/// Text in a box of its own or in a shape.
#[derive(Clone, Copy, Debug)]
pub(super) struct Words<'a> {
    pub text: &'a str,
    pub size: f64,
    pub color: Spec,
    pub align: Align,
    pub anchor: Anchor,
    pub head: bool,
    pub bold: Option<bool>,
    /// Left, top, right, bottom.
    pub pad: [f64; 4],
    pub wrap: bool,
    /// Points below every paragraph.
    pub after: f64,
    pub name: &'a str,
}

impl<'a> Words<'a> {
    pub fn new(text: &'a str, size: f64, color: Spec) -> Words<'a> {
        Words {
            text,
            size,
            color,
            align: Align::Left,
            anchor: Anchor::Top,
            head: false,
            bold: None,
            pad: [0.0; 4],
            wrap: true,
            after: 0.0,
            name: "Text",
        }
    }

    pub fn aligned(self, align: Align) -> Words<'a> {
        Words { align, ..self }
    }

    fn xml(&self, accent: Spec, lang: &str) -> String {
        let [l, t, r, b] = self.pad.map(emu);
        let wrap = if self.wrap { "square" } else { "none" };
        let anchor = self.anchor.xml();
        let mut out = format!(
            r#"<p:txBody><a:bodyPr wrap="{wrap}" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}" rtlCol="0" anchor="{anchor}"><a:noAutofit/></a:bodyPr><a:lstStyle/>"#
        );
        let look = Run {
            size: Some(self.size),
            color: Some(self.color),
            bold: self.bold,
            head: self.head,
        };
        for line in self.text.split('\n') {
            let after = match self.after > 0.0 {
                true => format!(
                    r#"<a:spcAft><a:spcPts val="{}"/></a:spcAft>"#,
                    (self.after * 100.0).round()
                ),
                false => String::new(),
            };
            let runs = runs_xml(line.trim_start_matches('\t'), look, accent, lang);
            let align = self.align.xml();
            let _ = write!(
                out,
                r#"<a:p><a:pPr algn="{align}">{after}</a:pPr>{runs}</a:p>"#
            );
        }
        out + "</p:txBody>"
    }
}

// ---- Outlines ----

pub(super) type Box4 = (f64, f64, f64, f64);

/// An outline in pixels of its box.
#[derive(Clone, Debug, Default)]
pub(super) struct Pen(pub Vec<PathCmd>);

fn point(x: f64, y: f64) -> Point {
    Point::new(x as f32, y as f32)
}

impl Pen {
    pub fn m(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push(PathCmd::MoveTo(point(x, y)));
        self
    }

    pub fn l(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push(PathCmd::LineTo(point(x, y)));
        self
    }

    pub fn q(&mut self, a: (f64, f64), b: (f64, f64)) -> &mut Self {
        self.0
            .push(PathCmd::QuadTo(point(a.0, a.1), point(b.0, b.1)));
        self
    }

    pub fn c(&mut self, a: (f64, f64), b: (f64, f64), to: (f64, f64)) -> &mut Self {
        let [a, b, to] = [a, b, to].map(|p| point(p.0, p.1));
        self.0.push(PathCmd::CubicTo(a, b, to));
        self
    }

    pub fn z(&mut self) -> &mut Self {
        self.0.push(PathCmd::Close);
        self
    }

    pub fn polygon(&mut self, points: &[(f64, f64)]) -> &mut Self {
        for (i, p) in points.iter().enumerate() {
            match i {
                0 => self.m(p.0, p.1),
                _ => self.l(p.0, p.1),
            };
        }
        self.z()
    }

    /// A circle; `back` runs the other way and cuts a hole.
    pub fn ring(&mut self, x: f64, y: f64, r: f64, back: bool) -> &mut Self {
        let k = 0.5523 * r;
        let mut a = [
            (x + r, y),
            (x + r, y + k),
            (x + k, y + r),
            (x, y + r),
            (x - k, y + r),
            (x - r, y + k),
            (x - r, y),
            (x - r, y - k),
            (x - k, y - r),
            (x, y - r),
            (x + k, y - r),
            (x + r, y - k),
            (x + r, y),
        ];
        if back {
            a.reverse();
        }
        self.m(a[0].0, a[0].1);
        for p in a[1..].as_chunks::<3>().0 {
            self.c(p[0], p[1], p[2]);
        }
        self.z()
    }

    /// Its loops as points.
    fn flat(&self) -> Vec<Vec<(f64, f64)>> {
        let at = |p: Point| (f64::from(p.x), f64::from(p.y));
        let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
        for cmd in &self.0 {
            if let PathCmd::MoveTo(p) = cmd {
                out.push(vec![at(*p)]);
                continue;
            }
            let Some(points) = out.last_mut() else {
                continue;
            };
            let from = points.last().copied().unwrap_or_default();
            let mix = |a: (f64, f64), b: (f64, f64), t: f64| {
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            };
            match *cmd {
                PathCmd::LineTo(p) => points.push(at(p)),
                PathCmd::QuadTo(a, b) => points.extend((1..=6).map(|i| {
                    let t = f64::from(i) / 6.0;
                    mix(mix(from, at(a), t), mix(at(a), at(b), t), t)
                })),
                PathCmd::CubicTo(a, b, to) => points.extend((1..=6).map(|i| {
                    let t = f64::from(i) / 6.0;
                    let (p, q, r) = (
                        mix(from, at(a), t),
                        mix(at(a), at(b), t),
                        mix(at(b), at(to), t),
                    );
                    mix(mix(p, q, t), mix(q, r, t), t)
                })),
                PathCmd::MoveTo(_) | PathCmd::Close => {}
            }
        }
        out
    }

    fn xml(&self, w: f64, h: f64, filled: bool) -> String {
        let n = |v: f32| (f64::from(v) * 100.0).round() as i64;
        let pt = |p: &Point| format!(r#"<a:pt x="{}" y="{}"/>"#, n(p.x), n(p.y));
        let mut d = String::new();
        for cmd in &self.0 {
            d += &match cmd {
                PathCmd::MoveTo(p) => format!("<a:moveTo>{}</a:moveTo>", pt(p)),
                PathCmd::LineTo(p) => format!("<a:lnTo>{}</a:lnTo>", pt(p)),
                PathCmd::QuadTo(a, b) => {
                    format!("<a:quadBezTo>{}{}</a:quadBezTo>", pt(a), pt(b))
                }
                PathCmd::CubicTo(a, b, to) => {
                    format!("<a:cubicBezTo>{}{}{}</a:cubicBezTo>", pt(a), pt(b), pt(to))
                }
                PathCmd::Close => "<a:close/>".into(),
            };
        }
        let none = if filled { "" } else { r#" fill="none""# };
        format!(
            r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst><a:path w="{}" h="{}"{none}>{d}</a:path></a:pathLst></a:custGeom>"#,
            (w * 100.0).round(),
            (h * 100.0).round()
        )
    }
}

pub(super) fn polar(x: f64, y: f64, r: f64, degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x + r * cos, y + r * sin)
}

/// By the rule that a loop inside another one, drawn the other way, cuts a
/// hole.
fn inside(loops: &[Vec<(f64, f64)>], x: f64, y: f64) -> bool {
    let mut turns = 0;
    for points in loops {
        let next = points.iter().cycle().skip(1);
        for (a, b) in points.iter().zip(next) {
            if (a.1 <= y) != (b.1 <= y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                turns += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    turns != 0
}

/// Something painted on the page.
#[derive(Clone, Debug)]
struct Seen {
    loops: Vec<Vec<(f64, f64)>>,
    fill: Fill,
    at: Box4,
}

// ---- The page ----

/// What everything on the slides of a presentation is drawn with.
#[derive(Clone, Debug)]
pub(super) struct Style {
    pub sets: Vec<Set>,
    pub look: Look,
    pub head: String,
    pub body: String,
    pub lang: &'static str,
    pub size: (f64, f64),
}

impl Style {
    pub fn accent(&self, i: usize) -> Spec {
        match self.look.many {
            true => c([
                "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
            ][i % 6]),
            false => self.main(),
        }
    }

    pub fn main(&self) -> Spec {
        c(&self.look.accent)
    }

    /// The color of bullets: the main one, or that of the text where it
    /// would hardly be seen on the page.
    pub fn bullets(&self) -> Spec {
        let seen = |s: &Set| contrast(self.main().rgb(s), c("bg1").rgb(s)) >= 3.0;
        match self.sets.iter().all(seen) {
            true => self.main(),
            false => c("tx1"),
        }
    }

    /// Letters for a fill of this color: dark or light ones.
    pub fn on(&self, fill: Spec) -> Spec {
        let worst = |name: &str| {
            let all = self.sets.iter();
            all.map(|s| contrast(c(name).rgb(s), fill.rgb(s)))
                .fold(f64::MAX, f64::min)
        };
        c(if worst("tx1") > worst("bg1") {
            "tx1"
        } else {
            "bg1"
        })
    }

    pub fn is_nepali(&self) -> bool {
        self.lang.starts_with("ne")
    }
}

/// How a shape looks besides its form.
#[derive(Clone, Debug, Default)]
pub(super) struct Paint<'a> {
    pub fill: Option<Fill>,
    pub line: Option<Line>,
    /// Degrees.
    pub turn: f64,
    pub flip: &'a str,
    pub shadow: bool,
    pub words: Option<Words<'a>>,
    pub name: &'a str,
    pub about: &'a str,
}

impl<'a> Paint<'a> {
    pub fn fill(fill: impl Into<Fill>, name: &'a str) -> Paint<'a> {
        Paint {
            fill: Some(fill.into()),
            name,
            ..Paint::default()
        }
    }

    pub fn line(color: Spec, width: f64, name: &'a str) -> Paint<'a> {
        Paint {
            line: Some(Line::new(color, width)),
            name,
            ..Paint::default()
        }
    }
}

pub(super) struct Draw<'s> {
    pub style: &'s Style,
    pub items: Vec<String>,
    pub charts: Vec<ChartData>,
    /// What was made smaller or left out.
    /// Texts that could not be read on what lies behind them and got a pale
    /// box.
    pub behind: Vec<Box4>,
    pub notes: Vec<String>,
    next: u32,
    page: Fill,
    seen: Vec<Seen>,
    /// Boxes of the outer shapes of a group, while one is drawn.
    group: Option<Vec<Box4>>,
}

/// Stands in the markup for the relationship of a chart.
pub(super) const CHART: &str = "@@chart@@";

impl<'s> Draw<'s> {
    pub fn new(style: &'s Style, page: Fill) -> Draw<'s> {
        Draw {
            style,
            items: Vec::new(),
            charts: Vec::new(),
            notes: Vec::new(),
            behind: Vec::new(),
            next: 2,
            page,
            seen: Vec::new(),
            group: None,
        }
    }

    /// An empty slide on this layout.
    pub fn on(layout: &Draw<'s>) -> Draw<'s> {
        Draw {
            seen: layout.seen.clone(),
            ..Draw::new(layout.style, layout.page.clone())
        }
    }

    /// The color of quiet boxes: the second background, or the first on a
    /// page that has the second itself.
    pub fn soft(&self) -> Spec {
        let back2 = c("back2");
        match &self.page {
            Fill::One(page) if *page == back2 => c("back"),
            _ => back2,
        }
    }

    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    fn sp(&mut self, at: Box4, geometry: &str, loops: Vec<Vec<(f64, f64)>>, p: Paint) {
        let (x, y, w, h) = at;
        if let Some(g) = &mut self.group {
            g.push(at);
        }
        if let Some(fill) = &p.fill {
            let (sin, cos) = p.turn.to_radians().sin_cos();
            let place = |(mut a, mut b): (f64, f64)| {
                if p.flip.contains('h') {
                    a = w - a;
                }
                if p.flip.contains('v') {
                    b = h - b;
                }
                let (a, b) = (a - w / 2.0, b - h / 2.0);
                (
                    x + w / 2.0 + a * cos - b * sin,
                    y + h / 2.0 + a * sin + b * cos,
                )
            };
            let loops = loops
                .into_iter()
                .map(|l| l.into_iter().map(place).collect())
                .collect();
            self.seen.push(Seen {
                loops,
                fill: fill.clone(),
                at,
            });
        }
        let mut turn = String::new();
        if p.turn != 0.0 {
            let _ = write!(
                turn,
                r#" rot="{}""#,
                (p.turn.rem_euclid(360.0) * 60_000.0).round()
            );
        }
        if p.flip.contains('h') {
            turn += r#" flipH="1""#;
        }
        if p.flip.contains('v') {
            turn += r#" flipV="1""#;
        }
        let n = self.id();
        let about = match p.about {
            "" => String::new(),
            t => format!(r#" descr="{}""#, escape(t)),
        };
        let is_box = p.fill.is_none() && p.line.is_none() && p.words.is_some();
        let boxed = if is_box { r#" txBox="1""# } else { "" };
        let lang = self.style.lang;
        let words = p
            .words
            .map_or(String::new(), |t| t.xml(self.style.main(), lang));
        let fill = p.fill.map_or("<a:noFill/>".into(), |f| f.xml());
        let shadow = if p.shadow {
            shadow_xml()
        } else {
            String::new()
        };
        self.items.push(format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="{} {n}"{about}/><p:cNvSpPr{boxed}/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm{turn}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>{geometry}{fill}{}{shadow}</p:spPr>{words}</p:sp>"#,
            escape(p.name),
            emu(x),
            emu(y),
            emu(w.max(0.0)),
            emu(h.max(0.0)),
            line_xml(p.line),
        ));
    }

    /// A preset shape, with the numbers that change its form.
    pub fn shape(&mut self, form: &str, at: Box4, adjust: &[f64], p: Paint) {
        let (_, _, w, h) = at;
        let numbers: String = adjust
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let n = match adjust.len() {
                    1 => String::new(),
                    _ => (i + 1).to_string(),
                };
                format!(r#"<a:gd name="adj{n}" fmla="val {}"/>"#, v.round())
            })
            .collect();
        let geometry = format!(
            r#"<a:prstGeom prst="{}"><a:avLst>{numbers}</a:avLst></a:prstGeom>"#,
            escape(form)
        );
        // Roughly what it covers.
        let loops = match form {
            "ellipse" => (0..24)
                .map(|i| {
                    let (a, b) = polar(0.0, 0.0, 1.0, f64::from(i) * 15.0);
                    (w / 2.0 * (1.0 + a), h / 2.0 * (1.0 + b))
                })
                .collect(),
            "triangle" => vec![(w / 2.0, 0.0), (w, h), (0.0, h)],
            _ => vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)],
        };
        self.sp(at, &geometry, vec![loops], p);
    }

    /// A box; `corner` is the radius of its corners.
    pub fn rect(&mut self, at: Box4, corner: f64, p: Paint) {
        let least = at.2.min(at.3).max(1.0);
        match corner >= 1.0 {
            true => {
                let share = (corner / least * 100_000.0).min(50_000.0);
                self.shape("roundRect", at, &[share], p);
            }
            false => self.shape("rect", at, &[], p),
        }
    }

    pub fn dot(&mut self, x: f64, y: f64, r: f64, p: Paint) {
        self.shape("ellipse", (x - r, y - r, 2.0 * r, 2.0 * r), &[], p);
    }

    pub fn line(&mut self, from: (f64, f64), to: (f64, f64), line: Line) {
        let (w, h) = (to.0 - from.0, to.1 - from.1);
        let at = (from.0.min(to.0), from.1.min(to.1), w.abs(), h.abs());
        if let Some(g) = &mut self.group {
            g.push(at);
        }
        let mut flip = String::new();
        if w < 0.0 {
            flip += r#" flipH="1""#;
        }
        if h < 0.0 {
            flip += r#" flipV="1""#;
        }
        let n = self.id();
        self.items.push(format!(
            r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{n}" name="Line {n}"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm{flip}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom>{}</p:spPr></p:cxnSp>"#,
            emu(at.0),
            emu(at.1),
            emu(at.2),
            emu(at.3),
            line_xml(Some(line))
        ));
    }

    pub fn path(&mut self, at: Box4, pen: &Pen, p: Paint) {
        let geometry = pen.xml(at.2, at.3, p.fill.is_some());
        self.sp(at, &geometry, pen.flat(), p);
    }

    /// An icon of the set, or the one that fits the word best. False when
    /// there is none.
    pub fn icon(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        size: f64,
        color: Spec,
        weight: f64,
    ) -> bool {
        let name = name.trim();
        let found = ed_shapes::icon(name).or_else(|| {
            let found = (!name.is_empty()).then(|| ed_shapes::find_icons(name));
            found.and_then(|all| all.first().copied())
        });
        let Some(icon) = found else {
            return false;
        };
        let paths = icon.paths(Rect::new(0.0, 0.0, size as f32, size as f32));
        let at = (x - size / 2.0, y - size / 2.0, size, size);
        let label = icon.label();
        let title = format!("Icon {}", icon.name);
        if !paths.lines.is_empty() {
            let line = Paint::line(color, weight * size / 24.0, &title);
            let about = Paint {
                about: &label,
                ..line
            };
            self.path(at, &Pen(paths.lines), about);
        }
        if !paths.fills.is_empty() {
            self.path(at, &Pen(paths.fills), Paint::fill(color, &title));
        }
        true
    }

    pub fn text(&mut self, at: Box4, words: Words) {
        // An entry without a heading leaves no empty box.
        if words.text.trim().is_empty() {
            return;
        }
        let p = Paint {
            name: words.name,
            words: Some(words),
            ..Paint::default()
        };
        self.shape("rect", at, &[], p);
    }

    /// What `draw` adds becomes one object, turned about its middle.
    pub fn group(&mut self, name: &str, turn: f64, draw: impl FnOnce(&mut Self)) {
        let n = self.id();
        let before = std::mem::take(&mut self.items);
        let outer = self.group.replace(Vec::new());
        draw(self);
        let boxes = std::mem::replace(&mut self.group, outer).unwrap_or_default();
        let inside = std::mem::replace(&mut self.items, before).concat();
        if boxes.is_empty() {
            return;
        }
        let least = |f: fn(&Box4) -> f64| boxes.iter().map(f).fold(f64::MAX, f64::min);
        let most = |f: fn(&Box4) -> f64| boxes.iter().map(f).fold(f64::MIN, f64::max);
        let (x, y) = (least(|b| b.0), least(|b| b.1));
        let (w, h) = (most(|b| b.0 + b.2) - x, most(|b| b.1 + b.3) - y);
        if let Some(g) = &mut self.group {
            g.push((x, y, w, h));
        }
        let turn = match turn {
            0.0 => String::new(),
            t => format!(r#" rot="{}""#, (t.rem_euclid(360.0) * 60_000.0).round()),
        };
        let [x, y, w, h] = [x, y, w, h].map(emu);
        self.items.push(format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{n}" name="{}"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm{turn}><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/><a:chOff x="{x}" y="{y}"/><a:chExt cx="{w}" cy="{h}"/></a:xfrm></p:grpSpPr>{inside}</p:grpSp>"#,
            escape(name)
        ));
    }

    /// `rights` says which columns stand at the right.
    #[allow(clippy::too_many_arguments)]
    pub fn table(
        &mut self,
        (x, y): (f64, f64),
        widths: &[f64],
        rows: &[Vec<String>],
        height: f64,
        size: f64,
        design: &str,
        rights: &[bool],
        total: bool,
        thin: bool,
    ) {
        let n = self.id();
        let lang = self.style.lang;
        let grid: String = widths
            .iter()
            .map(|w| format!(r#"<a:gridCol w="{}"/>"#, emu(*w)))
            .collect();
        let look = Run {
            size: Some(size),
            ..Run::default()
        };
        let mut body = String::new();
        for (r, row) in rows.iter().enumerate() {
            // Thin lines between the rows instead of bands.
            let rule = match thin && r > 0 && r + 1 < rows.len() {
                true => format!(
                    r#"<a:lnB w="9525">{}</a:lnB>"#,
                    Fill::One(c("text@22")).xml()
                ),
                false => String::new(),
            };
            let _ = write!(body, r#"<a:tr h="{}">"#, emu(height));
            for (i, cell) in row.iter().enumerate() {
                let right = rights.get(i) == Some(&true);
                let align = if right { "r" } else { "l" };
                body += "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>";
                for line in cell.split('\n') {
                    let runs = runs_xml(line, look, self.style.main(), lang);
                    let _ = write!(body, r#"<a:p><a:pPr algn="{align}"/>{runs}</a:p>"#);
                }
                // Numbers at the right would touch what follows them.
                let near = i > 0 && !right && rights.get(i - 1) == Some(&true);
                let left = emu(if near { 30.0 } else { 10.0 });
                let _ = write!(
                    body,
                    r#"</a:txBody><a:tcPr marL="{left}" marR="{}" marT="{}" marB="{}" anchor="ctr">{rule}</a:tcPr></a:tc>"#,
                    emu(10.0),
                    emu(5.0),
                    emu(5.0)
                );
            }
            body += "</a:tr>";
        }
        let bands = if thin { "" } else { r#" bandRow="1""# };
        let last = if total { r#" lastRow="1""# } else { "" };
        let wide: f64 = widths.iter().sum();
        self.items.push(format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{n}" name="Table {n}"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1"{last}{bands}><a:tableStyleId>{design}</a:tableStyleId></a:tblPr><a:tblGrid>{grid}</a:tblGrid>{body}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
            emu(x),
            emu(y),
            emu(wide),
            emu(height * rows.len() as f64)
        ));
    }

    pub fn chart(&mut self, at: Box4, chart: &chart::Plan) {
        let n = self.id();
        self.charts.push(chart.data());
        self.items.push(format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{n}" name="Chart {n}" descr="{}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="{CHART}"/></a:graphicData></a:graphic></p:graphicFrame>"#,
            escape(&chart.about()),
            emu(at.0),
            emu(at.1),
            emu(at.2),
            emu(at.3)
        ));
    }

    // ---- Letters that can be read ----

    /// For each set of colors, the colors painted below this place.
    fn below(&self, (x, y, w, h): Box4) -> Vec<Vec<Rgb>> {
        let mut found: Vec<Vec<Rgb>> = vec![Vec::new(); self.style.sets.len()];
        let page = (0.0, 0.0, self.style.size.0, self.style.size.1);
        let near = |s: &&Seen| {
            let far = s.at.2.max(s.at.3);
            s.at.0 - far <= x + w && s.at.0 + s.at.2 + far >= x
        };
        let seen: Vec<&Seen> = self.seen.iter().filter(near).collect();
        for i in 0..10 {
            for k in 0..5 {
                let p = (
                    x + w * (f64::from(i) + 0.5) / 10.0,
                    y + h * (f64::from(k) + 0.5) / 5.0,
                );
                let over: Vec<&&Seen> =
                    seen.iter().filter(|s| inside(&s.loops, p.0, p.1)).collect();
                for (set, found) in self.style.sets.iter().zip(&mut found) {
                    let mut c = self.page.at(set, page, p, rgb(0xFFFFFF));
                    for s in &over {
                        c = s.fill.at(set, s.at, p, c);
                    }
                    // Many points have the same color.
                    let c = c.map(|v| (v * 64.0).round() / 64.0);
                    if !found.contains(&c) {
                        found.push(c);
                    }
                }
            }
        }
        found
    }

    /// `wanted`, or another color of the theme that can be read here in all
    /// sets of colors; and how well it can be read, 1 is as asked.
    fn best_ink(&self, wanted: Spec, at: Box4, size: f64, bold: bool) -> (Spec, f64) {
        let large = size >= 24.0 || size >= 18.5 && bold;
        let need = if large { 3.0 } else { 4.5 };
        let below = self.below(at);
        let worst = |spec: Spec| {
            let mut worst = f64::MAX;
            for (set, below) in self.style.sets.iter().zip(&below) {
                for b in below {
                    let shown = over(spec.rgb(set), f64::from(spec.alpha) / 100.0, *b);
                    worst = worst.min(contrast(shown, *b));
                }
            }
            worst / need
        };
        let mut best = (wanted, worst(wanted));
        for name in ["tx1", "bg1", "tx2", "bg2"] {
            if best.1 >= 1.0 {
                break;
            }
            let got = worst(c(name));
            if got > best.1 {
                best = (c(name), got);
            }
        }
        best
    }

    pub fn ink(&self, wanted: Spec, at: Box4, size: f64, bold: bool) -> Spec {
        self.best_ink(wanted, at, size, bold).0
    }

    /// The same for a place whose text is not known: where nothing can be
    /// read, a panel goes below it.
    pub fn sure_ink(&mut self, wanted: Spec, at: Box4, size: f64, bold: bool) -> Spec {
        let (ink, got) = self.best_ink(wanted, at, size, bold);
        if got >= 0.67 {
            return ink;
        }
        let (panel, area, ink) = self.band(at);
        self.rect(area, 0.0, panel);
        self.behind.push(at);
        ink
    }

    /// What quiets the page behind a text: over the whole width in the color
    /// of the page, fading out above and below, so that it cuts through no
    /// ornament. With its place and the letters for it.
    fn band(&self, (_, y, _, h): Box4) -> (Paint<'static>, Box4, Spec) {
        let page = match &self.page {
            Fill::One(color) => color.see_through(100),
            _ => c("back"),
        };
        let fade = 56.0;
        let high = h + 2.0 * fade;
        let end = (fade / high * 100.0).round() as u32;
        let see = |percent: u32| page.see_through(percent);
        let stops = vec![
            (0, see(0)),
            (end, see(88)),
            (100 - end, see(88)),
            (100, see(0)),
        ];
        let paint = Paint::fill(Fill::Along(90.0, stops), "Behind the text");
        let area = (0.0, y - fade, self.style.size.0, high);
        (paint, area, self.style.on(page))
    }

    /// The accents as letters, or the color of text when one of them could
    /// not be read: all alike.
    pub fn same_ink(&self, n: usize, at: Box4, size: f64, bold: bool) -> Vec<Spec> {
        let all: Vec<Spec> = (0..n).map(|i| self.style.accent(i)).collect();
        let fine = |a: &Spec| self.ink(*a, at, size, bold) == *a;
        match all.iter().take(6).all(fine) {
            true => all,
            false => vec![c("tx1"); n],
        }
    }

    pub fn tree(&self) -> String {
        format!(
            r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{}</p:spTree>"#,
            self.items.concat()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::colors::clean;

    fn style() -> Style {
        Style {
            sets: clean(&[]).into_iter().map(|s| s.1).collect(),
            look: Look::default(),
            head: "Segoe UI".into(),
            body: "Segoe UI".into(),
            lang: "en-US",
            size: (1280.0, 720.0),
        }
    }

    #[test]
    fn letters_go_with_what_is_below_them() {
        let style = style();
        let mut d = Draw::new(&style, Fill::One(c("back")));
        let at = (100.0, 100.0, 200.0, 40.0);
        assert_eq!(d.ink(c("text"), at, 16.0, false), c("text"));
        d.rect(
            (0.0, 0.0, 400.0, 400.0),
            0.0,
            Paint::fill(c("text"), "Dark"),
        );
        assert_eq!(d.ink(c("text"), at, 16.0, false), c("back"));
        // Next to it nothing has changed.
        let right = (600.0, 100.0, 200.0, 40.0);
        assert_eq!(d.ink(c("text"), right, 16.0, false), c("text"));
        // Half on dark, half on light: only a panel helps.
        let both = (300.0, 100.0, 200.0, 40.0);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.sure_ink(c("text"), both, 16.0, false), c("tx1"));
        assert_eq!(d.items.len(), 2);
        assert_eq!(d.ink(c("text"), both, 16.0, false), c("text"));
    }

    #[test]
    fn a_ring_has_a_hole() {
        let style = style();
        let mut d = Draw::new(&style, Fill::One(c("back")));
        let mut pen = Pen::default();
        pen.ring(100.0, 100.0, 100.0, false)
            .ring(100.0, 100.0, 60.0, true);
        d.path(
            (0.0, 0.0, 200.0, 200.0),
            &pen,
            Paint::fill(c("text"), "Ring"),
        );
        let small = |x: f64| (x, 95.0, 10.0, 10.0);
        assert_eq!(d.ink(c("text"), small(95.0), 16.0, false), c("text"));
        assert_eq!(d.ink(c("text"), small(12.0), 16.0, false), c("back"));
    }

    #[test]
    fn the_band_behind_a_text_has_no_edge() {
        let style = style();
        let d = Draw::new(&style, Fill::One(c("accent2")));
        let (paint, area, ink) = d.band((200.0, 300.0, 500.0, 80.0));
        assert_eq!((area.0, area.2), (0.0, style.size.0));
        assert!(area.1 < 290.0 && area.1 + area.3 > 390.0);
        let Some(Fill::Along(_, stops)) = &paint.fill else {
            panic!()
        };
        // Clear at both ends and nearly full behind the text itself.
        assert_eq!((stops[0].1.alpha, stops[3].1.alpha), (0, 0));
        let at = |percent: u32| area.1 + area.3 * f64::from(percent) / 100.0;
        assert!(at(stops[1].0) <= 301.0 && at(stops[2].0) >= 379.0);
        assert!(stops[1].1.alpha > 80);
        assert_eq!(ink, style.on(c("accent2")));
    }

    #[test]
    fn marks_in_text_become_runs() {
        let xml = runs_xml(
            "a **b** <c>\u{b}__d__ **e",
            Run::default(),
            c("accent2"),
            "en-US",
        );
        assert_eq!(xml.matches("<a:r>").count(), 5, "{xml}");
        assert!(xml.contains(r#"b="1""#));
        assert!(xml.contains("&lt;c&gt;"));
        assert!(xml.contains("<a:br>"));
        assert!(xml.contains("<a:t> **e</a:t>"));
        assert!(runs_xml("", Run::default(), c("text"), "ne-NP").starts_with("<a:endParaRPr"));
    }
}
