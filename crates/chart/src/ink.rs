//! Drawing helpers: text, shapes and clipped lines.

use ed_render::{Color, Item, PathCmd, Point, Rect};
use ed_text::{FamilyId, RunStyle, ShapedText, Shaper, StyledRun};

use crate::color::{ChartColor, Theme, ThemeSlot};
use crate::model::{Dash, Fill, Shape, TextStyle};

/// Logical pixels in a point.
pub(crate) const PT: f32 = 96.0 / 72.0;
/// Longer labels are cut.
const MAX_LABEL: usize = 400;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Font {
    pub family: FamilyId,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Color,
}

pub(crate) struct Ink<'a, S: Shaper + ?Sized> {
    pub shaper: &'a S,
    pub theme: &'a Theme,
    /// The text style of the whole chart.
    pub base: &'a TextStyle,
    pub items: Vec<Item>,
}

pub(crate) fn pt(x: f64, y: f64) -> Point {
    let c = |v: f64| v.clamp(-1e6, 1e6) as f32;
    Point::new(c(x), c(y))
}

impl<S: Shaper + ?Sized> Ink<'_, S> {
    pub fn font(&self, own: &TextStyle, size: f32, bold: bool) -> Font {
        let base = self.base;
        let color = own.color.as_ref().or(base.color.as_ref());
        let color = color.map_or(self.theme.dark1, |c| c.resolve(self.theme));
        let name = own.font.as_ref().or(base.font.as_ref());
        Font {
            family: name.map_or(FamilyId::DEFAULT, |n| self.shaper.match_font(n).family),
            size: own.size.or(base.size).unwrap_or(size) * PT,
            bold: own.bold.or(base.bold).unwrap_or(bold),
            italic: own.italic.or(base.italic).unwrap_or(false),
            color,
        }
    }

    /// The colour of a fill, or `auto` when it is not stated.
    pub fn fill(&self, fill: &Fill, auto: Option<Color>) -> Option<Color> {
        match fill {
            Fill::Auto => auto,
            Fill::None => None,
            Fill::Solid(c) => Some(c.resolve(self.theme)),
        }
    }

    pub fn theme_color(&self, slot: ThemeSlot) -> Color {
        ChartColor::theme(slot).resolve(self.theme)
    }

    /// At most [`MAX_LABEL`] characters, on one line.
    fn clean(&self, text: &str) -> String {
        let mut out: String = text
            .chars()
            .take(MAX_LABEL + 1)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if out.chars().nth(MAX_LABEL).is_some() {
            // Cut at a letter, not inside one.
            let bounds = self.shaper.graphemes(&out);
            out.truncate(bounds.iter().rev().nth(1).copied().unwrap_or(0));
        }
        out
    }

    pub fn shape(&self, text: &str, font: &Font) -> ShapedText {
        let text = self.clean(text);
        let style = RunStyle {
            family: font.family,
            bold: font.bold,
            italic: font.italic,
            ..RunStyle::new(font.size)
        };
        let run = StyledRun {
            len: text.len(),
            style,
        };
        self.shaper.shape_runs(&text, &[run])
    }

    pub fn line_height(&self, font: &Font) -> f32 {
        let s = self.shape("0", font);
        (s.ascent + s.descent).max(1.0)
    }

    /// `text` cut with an ellipsis to fit `width`.
    pub fn fit(&self, text: &str, font: &Font, width: f32) -> ShapedText {
        let text = self.clean(text);
        let whole = self.shape(&text, font);
        if whole.width <= width {
            return whole;
        }
        let room = width - self.shape("…", font).width;
        let end = whole
            .clusters
            .iter()
            .take_while(|c| c.x + c.advance <= room)
            .map(|c| c.text.end)
            .last()
            .unwrap_or(0);
        let head = text.get(..end).unwrap_or("").trim_end();
        self.shape(&format!("{head}…"), font)
    }

    /// The same, cut after a whole word if one fits.
    pub fn fit_words(&self, text: &str, font: &Font, width: f32) -> ShapedText {
        let text = self.clean(text);
        let whole = self.shape(&text, font);
        if whole.width <= width {
            return whole;
        }
        let ends = text.match_indices(' ').map(|(i, _)| &text[..i]);
        let words = ends
            .take(MAX_LABEL)
            .map(|head| self.shape(&format!("{head}…"), font))
            .take_while(|t| t.width <= width)
            .last();
        words.unwrap_or_else(|| self.fit(&text, font, width))
    }

    /// Lines of `text` no wider than `width`, and whether all of it fits in
    /// `most` lines without cutting a word.
    pub fn wrap(
        &self,
        text: &str,
        font: &Font,
        width: f32,
        most: usize,
    ) -> (Vec<ShapedText>, bool) {
        let mut lines = Vec::new();
        let text: String = text.chars().take(MAX_LABEL).collect();
        for part in text.split('\n') {
            let mut start = 0;
            let mut end = 0;
            for b in self.shaper.line_breaks(part) {
                if self.shape(part[start..b].trim_end(), font).width > width && end > start {
                    lines.push(self.fit(part[start..end].trim_end(), font, width));
                    start = end;
                }
                end = b;
            }
            let rest = part[start..].trim_end();
            lines.push(self.fit(rest, font, width));
        }
        let fits = lines.len() <= most
            && part_widths(self, &text, font)
                .into_iter()
                .all(|w| w <= width);
        lines.truncate(most);
        (lines, fits)
    }

    pub fn text(&mut self, x: f32, baseline: f32, text: ShapedText, font: &Font) {
        if let Some(item) = glyphs(x, baseline, text, font) {
            self.items.push(item);
        }
    }

    /// Text centred on a point.
    pub fn centered(&mut self, center: Point, text: ShapedText, font: &Font) {
        let y = center.y + (text.ascent - text.descent) / 2.0;
        self.text(center.x - text.width / 2.0, y, text, font);
    }

    /// Text turned clockwise by `degrees` about `pivot`, which is `along`
    /// (0 start, 1 end) its length and halfway up its height.
    pub fn turned(
        &mut self,
        pivot: Point,
        along: f32,
        degrees: f32,
        text: ShapedText,
        font: &Font,
    ) {
        let y = pivot.y + (text.ascent - text.descent) / 2.0;
        if let Some(item) = glyphs(pivot.x - text.width * along, y, text, font) {
            self.items.push(Item::Rotated {
                center: pivot,
                degrees,
                flip_h: false,
                flip_v: false,
                items: vec![item],
            });
        }
    }

    pub fn rect(&mut self, rect: Rect, color: Option<Color>) {
        if let Some(color) = color
            && rect.w > 0.0
            && rect.h > 0.0
        {
            self.items.push(Item::Rect { rect, color });
        }
    }

    pub fn line(&mut self, from: Point, to: Point, width: f32, color: Option<Color>) {
        if let Some(color) = color {
            self.items.push(Item::Line {
                from,
                to,
                width,
                color,
            });
        }
    }

    pub fn path(&mut self, cmds: Vec<PathCmd>, color: Option<Color>, stroke: Option<f32>) {
        if let Some(color) = color
            && cmds.len() > 1
        {
            self.items.push(Item::Path {
                cmds,
                color,
                stroke,
            });
        }
    }

    /// A line of straight pieces, broken up as `dash` says.
    pub fn dashed(&mut self, cmds: Vec<PathCmd>, color: Option<Color>, width: f32, dash: Dash) {
        let cmds = match dash {
            Dash::Solid => cmds,
            _ => broken(&cmds, dash, width),
        };
        self.path(cmds, color, Some(width));
    }

    /// A box with the fill and border of `shape`.
    pub fn boxed(&mut self, r: Rect, shape: &Shape, fill: Option<Color>, line: Option<Color>) {
        let fill = self.fill(&shape.fill, fill);
        self.rect(r, fill);
        let line = self.fill(&shape.line, line);
        let width = shape.line_width.unwrap_or(0.75) * PT;
        self.path(outline(r), line, Some(width));
    }
}

/// More dashes than this and a line stays whole.
const MAX_DASHES: f32 = 20_000.0;

fn broken(cmds: &[PathCmd], dash: Dash, width: f32) -> Vec<PathCmd> {
    // Drawn and left out in turn, in widths of the line.
    let pattern: &[f32] = match dash {
        Dash::Solid => return cmds.to_vec(),
        Dash::RoundDot => &[1.0, 1.0],
        Dash::SquareDot => &[3.0, 1.0],
        Dash::Dash => &[4.0, 3.0],
        Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
        Dash::LongDash => &[8.0, 3.0],
        Dash::LongDashDot => &[8.0, 3.0, 1.0, 3.0],
        Dash::LongDashDotDot => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
    };
    let unit = width.max(0.75);
    let far = |a: Point, b: Point| (b.x - a.x).hypot(b.y - a.y);
    let mut from = Point::default();
    let mut length = 0.0;
    for c in cmds {
        match c {
            PathCmd::MoveTo(p) => from = *p,
            PathCmd::LineTo(p) => {
                length += far(from, *p);
                from = *p;
            }
            _ => return cmds.to_vec(),
        }
    }
    if length / (pattern.iter().sum::<f32>() * unit) > MAX_DASHES {
        return cmds.to_vec();
    }
    let mut out = Vec::new();
    let (mut step, mut left) = (0, pattern[0] * unit);
    for c in cmds {
        let to = match c {
            PathCmd::MoveTo(p) => {
                (step, left) = (0, pattern[0] * unit);
                out.push(PathCmd::MoveTo(*p));
                from = *p;
                continue;
            }
            PathCmd::LineTo(p) => *p,
            _ => continue,
        };
        let whole = far(from, to);
        let mut done = 0.0;
        while whole - done > left {
            done += left;
            let t = done / whole;
            let p = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            out.push(match step % 2 {
                0 => PathCmd::LineTo(p),
                _ => PathCmd::MoveTo(p),
            });
            step = (step + 1) % pattern.len();
            left = pattern[step] * unit;
        }
        left -= whole - done;
        if step % 2 == 0 {
            out.push(PathCmd::LineTo(to));
        }
        from = to;
    }
    out
}

/// The width of each piece of text that cannot be broken.
fn part_widths<S: Shaper + ?Sized>(ink: &Ink<S>, text: &str, font: &Font) -> Vec<f32> {
    let mut out = Vec::new();
    for part in text.split('\n') {
        let mut at = 0;
        for b in ink.shaper.line_breaks(part) {
            out.push(ink.shape(part[at..b].trim_end(), font).width);
            at = b;
        }
    }
    out
}

fn glyphs(x: f32, y: f32, text: ShapedText, font: &Font) -> Option<Item> {
    (!text.glyphs.is_empty()).then(|| Item::Glyphs {
        origin: Point::new(x, y),
        size: font.size,
        color: font.color,
        glyphs: text.glyphs,
    })
}

pub(crate) fn outline(r: Rect) -> Vec<PathCmd> {
    polygon(&[
        Point::new(r.x, r.y),
        Point::new(r.x + r.w, r.y),
        Point::new(r.x + r.w, r.y + r.h),
        Point::new(r.x, r.y + r.h),
    ])
}

pub(crate) fn polygon(points: &[Point]) -> Vec<PathCmd> {
    let mut out: Vec<PathCmd> = Vec::with_capacity(points.len() + 1);
    for (i, p) in points.iter().enumerate() {
        out.push(match i {
            0 => PathCmd::MoveTo(*p),
            _ => PathCmd::LineTo(*p),
        });
    }
    out.push(PathCmd::Close);
    out
}

/// An arc about `c` from angle `a` to `b`, in radians clockwise from the
/// top. The first point is joined with a move or a line.
pub(crate) fn arc(out: &mut Vec<PathCmd>, c: Point, r: f32, a: f32, b: f32, start: bool) {
    let at = |t: f32| Point::new(c.x + r * t.sin(), c.y - r * t.cos());
    let first = at(a);
    out.push(match start {
        true => PathCmd::MoveTo(first),
        false => PathCmd::LineTo(first),
    });
    let parts = ((b - a).abs() / std::f32::consts::FRAC_PI_2 - 1e-3)
        .ceil()
        .clamp(1.0, 8.0);
    let step = (b - a) / parts;
    let k = 4.0 / 3.0 * (step / 4.0).tan() * r;
    for i in 0..parts as usize {
        let (t0, t1) = (a + step * i as f32, a + step * (i + 1) as f32);
        let (p0, p1) = (at(t0), at(t1));
        out.push(PathCmd::CubicTo(
            Point::new(p0.x + k * t0.cos(), p0.y + k * t0.sin()),
            Point::new(p1.x - k * t1.cos(), p1.y - k * t1.sin()),
            p1,
        ));
    }
}

/// The parts of a line through `points` that lie inside `r`.
pub(crate) fn clipped_line(points: &[(f64, f64)], r: Rect) -> Vec<PathCmd> {
    let mut out = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    for w in points.windows(2) {
        let Some((a, b)) = clip(w[0], w[1], r) else {
            last = None;
            continue;
        };
        if last != Some(a) {
            out.push(PathCmd::MoveTo(pt(a.0, a.1)));
        }
        out.push(PathCmd::LineTo(pt(b.0, b.1)));
        last = Some(b);
    }
    out
}

/// Liang and Barsky's clipping of one segment.
fn clip(a: (f64, f64), b: (f64, f64), r: Rect) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (x0, y0) = (r.x as f64 - 0.01, r.y as f64 - 0.01);
    let (x1, y1) = (x0 + r.w as f64 + 0.02, y0 + r.h as f64 + 0.02);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (d, q) in [
        (-dx, a.0 - x0),
        (dx, x1 - a.0),
        (-dy, a.1 - y0),
        (dy, y1 - a.1),
    ] {
        if d == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if d < 0.0 {
            t0 = t0.max(q / d);
        } else {
            t1 = t1.min(q / d);
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| match t {
        0.0 => a,
        1.0 => b,
        _ => (a.0 + dx * t, a.1 + dy * t),
    };
    Some((at(t0), at(t1)))
}

/// The part of a polygon between two limits of one coordinate.
pub(crate) fn clip_band(points: Vec<(f64, f64)>, y: bool, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    let get = |p: (f64, f64)| if y { p.1 } else { p.0 };
    let mut points = points;
    for (limit, sign) in [(lo, 1.0), (hi, -1.0)] {
        let inside = |p: (f64, f64)| (get(p) - limit) * sign >= 0.0;
        let mut out = Vec::with_capacity(points.len());
        for (i, &b) in points.iter().enumerate() {
            let a = points[(i + points.len() - 1) % points.len()];
            if inside(a) != inside(b) {
                let t = (limit - get(a)) / (get(b) - get(a));
                out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
            if inside(b) {
                out.push(b);
            }
        }
        points = out;
    }
    points
}
