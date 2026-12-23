//! Lines that are not on the grid: across cells, along slanted text, and
//! under text twice or as wide as the cell. The same shapes serve the screen
//! and paper.

use ed_model::sheet::{BorderLine, Borders, Diagonal, HAlign, Style, Turn, UnderlineKind};
use ed_render::{Color, Item, PathCmd, Point as At};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, ShapedLine, point, px};

use crate::paint::{CellFont, Draw, border_pattern, dashes};

type P = (f32, f32);
/// Four corners.
pub(crate) type Piece = [P; 4];

/// How far the top of a cell with slanted text is moved to the right.
pub(crate) fn lean(style: &Style, h: f32) -> Option<f32> {
    match style.turn {
        Turn::Degrees(d) if d != 0 && d.abs() < 90 => Some(h / f32::from(d).to_radians().tan()),
        _ => None,
    }
}

/// A cell with its top moved, from the top left clockwise.
pub(crate) fn leaning(x: f32, y: f32, w: f32, h: f32, lean: f32) -> Piece {
    [(x + lean, y), (x + w + lean, y), (x + w, y + h), (x, y + h)]
}

/// The pieces of a line between two points; `one` is how thick a thin one is.
fn pieces(a: P, b: P, line: BorderLine, one: f32) -> Vec<Piece> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= 0.0 || one <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let (pattern, thick) = border_pattern(line);
    let thick = thick * one;
    let strips: &[P] = match line {
        BorderLine::Double => &[(-1.5 * one, -0.5 * one), (0.5 * one, 1.5 * one)],
        _ => &[(-thick / 2.0, thick / 2.0)],
    };
    let mut out = Vec::new();
    for (from, dash) in dashes(pattern, len / one) {
        let (from, to) = (from * one, (from + dash) * one);
        for (o1, o2) in strips {
            let at =
                |along: f32, off: f32| (a.0 + ux * along - uy * off, a.1 + uy * along + ux * off);
            out.push([at(from, *o1), at(to, *o1), at(to, *o2), at(from, *o2)]);
        }
    }
    out
}

/// The two lines from corner to corner of a cell. Drawn one after the other:
/// in one path there would be a hole where they cross.
pub(crate) fn across(d: Diagonal, (x, y, w, h): (f32, f32, f32, f32), one: f32) -> [Vec<Piece>; 2] {
    let line = d.border.line;
    let up = d.up.then(|| pieces((x, y + h), (x + w, y), line, one));
    let down = d.down.then(|| pieces((x, y), (x + w, y + h), line, one));
    [up.unwrap_or_default(), down.unwrap_or_default()]
}

/// The lines around a cell with slanted text, with their colors.
pub(crate) fn slanted(
    b: &Borders,
    (x, y, w, h): (f32, f32, f32, f32),
    lean: f32,
    one: f32,
) -> Vec<(u32, Vec<Piece>)> {
    let [tl, tr, br, bl] = leaning(x, y, w, h, lean);
    let sides = [
        (b.left, bl, tl),
        (b.right, br, tr),
        (b.top, tl, tr),
        (b.bottom, bl, br),
    ];
    let of = |(border, from, to): (Option<ed_model::sheet::Border>, P, P)| {
        let border = border?;
        let color = border.color.unwrap_or_default();
        Some((color, pieces(from, to, border.line, one)))
    };
    sides.into_iter().filter_map(of).collect()
}

/// Puts pieces of one color on the screen; `origin` is the corner their
/// places count from.
pub(crate) fn put(
    d: &mut Vec<Draw>,
    pieces: &[Piece],
    origin: Point<Pixels>,
    color: Hsla,
    clip: Bounds<Pixels>,
) {
    if pieces.is_empty() {
        return;
    }
    let mut path = PathBuilder::fill();
    let at = |p: P| origin + point(px(p.0), px(p.1));
    for [a, b, c, e] in pieces {
        path.move_to(at(*a));
        path.line_to(at(*b));
        path.line_to(at(*c));
        path.line_to(at(*e));
        path.close();
    }
    if let Ok(path) = path.build() {
        d.push(Draw::Path(path, color, clip));
    }
}

/// The same for paper.
pub(crate) fn item(pieces: &[Piece], color: Color) -> Item {
    let at = |p: &P| At::new(p.0, p.1);
    let mut cmds = Vec::with_capacity(pieces.len() * 5);
    for [a, b, c, e] in pieces {
        cmds.push(PathCmd::MoveTo(at(a)));
        cmds.extend([b, c, e].map(|p| PathCmd::LineTo(at(p))));
        cmds.push(PathCmd::Close);
    }
    Item::Path {
        cmds,
        color,
        stroke: None,
    }
}

/// Where the lines under a text go, from its base line down and in font
/// sizes. [`UnderlineKind::Single`] is as high as the usual one.
pub(crate) fn under(kind: UnderlineKind) -> (f32, bool) {
    let low = match kind.is_accounting() {
        true => 0.22,
        false => 0.1,
    };
    (low, kind.is_double())
}

/// Whether the line under the text is as wide as the cell.
pub(crate) fn whole_width(kind: UnderlineKind, is_number: bool, align: HAlign) -> bool {
    kind.is_accounting() && !is_number && align != HAlign::Center
}

/// Puts a line of a cell's text on the screen, with its lines below, raised
/// or lowered as its font says. `wide` is where lines as wide as the cell go.
#[allow(clippy::too_many_arguments)]
pub(crate) fn put_text(
    d: &mut Vec<Draw>,
    cf: &CellFont,
    line: ShapedLine,
    color: Hsla,
    at: Point<Pixels>,
    line_h: f32,
    wide: Option<P>,
    one: f32,
    clip: Bounds<Pixels>,
) {
    let (ascent, descent) = (f32::from(line.ascent), f32::from(line.descent));
    let full = cf.full();
    let small = full / cf.drawn().max(0.1);
    // The base line of the same text in its full size stays the measure.
    let shift = (ascent - descent) / 2.0 * (small - 1.0) + cf.script().drop() * full;
    let at = at + point(px(0.0), px(shift));
    if let Some(kind) = cf.special_underline() {
        let base = f32::from(at.y) - cf.script().drop() * full + (line_h + ascent - descent) / 2.0;
        let (low, double) = under(kind);
        let (left, right) = match wide {
            Some((from, to)) => (px(from), px(to)),
            None => (at.x, at.x + line.width),
        };
        let first = base + (low * full).max(one);
        let count = if double { 2 } else { 1 };
        for i in 0..count {
            let y = px((first + 2.0 * one * i as f32).round());
            let b = Bounds::from_corners(point(left, y), point(right, y + px(one)));
            crate::paint::rect_quad(d, b, color, clip);
        }
    }
    d.push(Draw::Line(Box::new(line), at, clip, line_h));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::Border;

    fn near(a: P, b: P) {
        let off = (a.0 - b.0).hypot(a.1 - b.1);
        assert!(off < 0.01, "{a:?} {b:?}");
    }

    #[test]
    fn the_top_of_a_slanted_cell_moves_as_in_excel() {
        let turned = |d| Style {
            turn: Turn::degrees(d),
            ..Style::default()
        };
        assert!((lean(&turned(45), 60.0).unwrap() - 60.0).abs() < 0.01);
        assert!((lean(&turned(30), 60.0).unwrap() - 103.923).abs() < 0.01);
        assert!((lean(&turned(-45), 60.0).unwrap() + 60.0).abs() < 0.01);
        for level in [0, 90, -90] {
            assert_eq!(lean(&turned(level), 60.0), None);
        }
    }

    #[test]
    fn lines_run_from_corner_to_corner() {
        let line = |line, up, down| Diagonal {
            border: Border { line, color: None },
            up,
            down,
        };
        let cell = (10.0, 20.0, 30.0, 40.0);
        let across = |d, cell| across(d, cell, 1.0).concat();
        let thin = across(line(BorderLine::Thin, true, false), cell);
        assert_eq!(thin.len(), 1);
        let middle = |a: P, b: P| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        near(middle(thin[0][0], thin[0][3]), (10.0, 60.0));
        near(middle(thin[0][1], thin[0][2]), (40.0, 20.0));
        assert_eq!(across(line(BorderLine::Double, true, true), cell).len(), 4);
        // 50 long: dashes of 4 with gaps of 2.
        let dashed = line(BorderLine::Dashed, false, true);
        assert_eq!(across(dashed, cell).len(), 9);
        let thin = line(BorderLine::Thin, true, false);
        assert!(across(thin, (0.0, 0.0, 0.0, 0.0)).is_empty());
    }
}
