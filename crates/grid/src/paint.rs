//! Painting: the grid, the formula bar text and a sheet tab being renamed.
//! Prepaint builds a list of quads and shaped lines from the view's state;
//! paint draws it and registers mouse and input handlers.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use ed_model::sheet::{
    Border, BorderLine, CellRef, CellValue, HAlign, Script, Style as CellStyle, Turn,
    UnderlineKind, VAlign,
};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, Font, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Path, PathBuilder, Pixels, Point, ScrollEvent, ShapedLine, SharedString,
    StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle, Window, fill, font,
    linear_color_stop, linear_gradient, point, px, quad, relative, rgb, rgba, size,
};

use crate::chart_view::{Face, SharedPainter};
use crate::dots::Dots;
use crate::edit::LineEdit;
use crate::filter::FilterColumn;
use crate::format::{Align, general_number};
use crate::nav::{Dir, Rect, has_content};
use crate::objects::MediaMap;
use crate::objects_view::Placed;
use crate::pages_view::PageEdge;
use crate::ranges::lines;
use crate::rules::with_look;
use crate::split::{BAR, bar_place};
use crate::table_lines::{put_text, whole_width};
use crate::table_turn::Turned;
use crate::view::{Button, Drag, HEADER_H, ROW_H, SheetView, Target, theme};

const CELL_FONT: &str = "Calibri";
/// Drawn in place of a font that is not installed; the app bundles it.
const FALLBACK_FONT: &str = "Carlito";
/// Excel's tallest row, 409.5 points.
pub(crate) const MAX_ROW_H: f32 = 546.0;
const UI_FONT: &str = "Segoe UI";
const HEADER_SIZE: f32 = 12.0;
pub(crate) const PAD: f32 = 3.0;
/// How much of a margin numbers may use of both together.
pub(crate) const NUMBER_MARGIN: f32 = 4.0 / 3.0;

/// Where the visible rows and columns are, from the last frame. Frozen ones
/// come first, then the ones scrolled to; hidden ones are left out.
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub bounds: Bounds<Pixels>,
    pub dots: Dots,
    /// 0 when the headings do not show, like `header_w`.
    pub header_h: f32,
    pub header_w: f32,
    /// The part of `header_w` and `header_h` with the groups of lines.
    pub gutter: (f32, f32),
    /// Column, x from the left of the element, width.
    pub cols: Vec<(u32, f32, f32)>,
    /// Row, y from the top of the element, height.
    pub rows: Vec<(u32, f32, f32)>,
    /// Scrolled rows that fit completely.
    pub full_rows: u32,
    /// How many of `cols` and `rows` are frozen, or before a bar that
    /// divides the window.
    pub fixed: (usize, usize),
    /// Where the frozen columns and rows end.
    pub split: (f32, f32),
    /// The first scrolled column and row, counting hidden ones before it.
    pub from: (u32, u32),
    /// The same for the `fixed` ones when a bar divides the window.
    pub first: (u32, u32),
    /// How thick the bars after `split` are; 0 for none.
    pub bar: (f32, f32),
    /// Whether the active part is left of the bar, and above it. Lines can
    /// show in both parts.
    pub in_first: (bool, bool),
    /// The pages the cells are on, in the Page Layout view.
    pub papers: Option<std::rc::Rc<crate::pages_paper_view::Papers>>,
}

/// A part of the grid that scrolls as one: all of it, or one of the parts
/// that frozen rows and columns make.
pub(crate) struct Pane {
    l: Layout,
    pub clip: Bounds<Pixels>,
    merges: Vec<Merged>,
    /// The visible cells of merged ranges, with the range's place in `merges`.
    covered: HashMap<CellRef, usize>,
}

/// A merged range and where all of it is, off screen parts included.
#[derive(Clone, Copy)]
struct Merged {
    r: Rect,
    area: Area,
}

/// Left, top, width and height, from the top left of the element.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl std::ops::Deref for Pane {
    type Target = Layout;
    fn deref(&self) -> &Layout {
        &self.l
    }
}

impl Layout {
    fn width(&self) -> f32 {
        f32::from(self.bounds.size.width)
    }

    fn height(&self) -> f32 {
        f32::from(self.bounds.size.height)
    }

    /// Room for the columns that scroll.
    pub fn cells_width(&self) -> f32 {
        match self.in_first.0 {
            true => self.split.0 - self.header_w,
            false => self.width() - self.split.0 - self.bar.0,
        }
    }

    pub fn cells_height(&self) -> f32 {
        match self.in_first.1 {
            true => self.split.1 - self.header_h,
            false => self.height() - self.split.1 - self.bar.1,
        }
    }

    pub fn col_at(&self, x: f32) -> u32 {
        let (first, rest) = self.cols.split_at(self.fixed.0);
        line_at(if x < self.split.0 { first } else { rest }, x)
            .or(line_at(&self.cols, x))
            .unwrap_or(0)
    }

    pub fn row_at(&self, y: f32) -> u32 {
        let (first, rest) = self.rows.split_at(self.fixed.1);
        line_at(if y < self.split.1 { first } else { rest }, y)
            .or(line_at(&self.rows, y))
            .unwrap_or(0)
    }

    /// Whether the end of a column can be seen: a part may cut it off.
    fn col_ends(&self, i: usize) -> bool {
        i >= self.fixed.0 || self.cols[i].1 + self.cols[i].2 <= self.split.0
    }

    fn row_ends(&self, i: usize) -> bool {
        i >= self.fixed.1 || self.rows[i].1 + self.rows[i].2 <= self.split.1
    }

    /// The columns with an end to see.
    pub(crate) fn ends_of_cols(&self) -> impl Iterator<Item = &(u32, f32, f32)> {
        let seen = self.cols.iter().enumerate();
        seen.filter(|(i, _)| self.col_ends(*i)).map(|(_, c)| c)
    }

    pub(crate) fn ends_of_rows(&self) -> impl Iterator<Item = &(u32, f32, f32)> {
        let seen = self.rows.iter().enumerate();
        seen.filter(|(i, _)| self.row_ends(*i)).map(|(_, r)| r)
    }

    /// The bar at a point: the one between columns, the one between rows.
    pub(crate) fn bar_at(&self, x: f32, y: f32) -> (bool, bool) {
        let on = |v: f32, at: f32, wide: f32| wide > 0.0 && v >= at && v < at + wide;
        (
            on(x, self.split.0, self.bar.0),
            on(y, self.split.1, self.bar.1),
        )
    }

    /// The bars over all of the window.
    pub(crate) fn bar_bounds(&self) -> (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
        let across = self.abs(self.split.0, 0.0, self.bar.0, self.height());
        let down = self.abs(0.0, self.split.1, self.width(), self.bar.1);
        (
            (self.bar.0 > 0.0).then_some(across),
            (self.bar.1 > 0.0).then_some(down),
        )
    }

    pub fn last_full_row(&self) -> u32 {
        let fits = |r: &&(u32, f32, f32)| r.1 + r.2 <= self.height();
        let rows = &self.rows[self.fixed.1..];
        let last = rows.iter().rev().find(fits);
        last.or(rows.first()).map_or(0, |r| r.0)
    }

    pub fn last_full_col(&self) -> u32 {
        let fits = |c: &&(u32, f32, f32)| c.1 + c.2 <= self.width();
        let cols = &self.cols[self.fixed.0..];
        let last = cols.iter().rev().find(fits);
        last.or(cols.first()).map_or(0, |c| c.0)
    }

    pub(crate) fn col(&self, col: u32) -> Option<(f32, f32)> {
        find_line(&self.cols, self.fixed.0, self.in_first.0, col)
    }

    pub(crate) fn row(&self, row: u32) -> Option<(f32, f32)> {
        find_line(&self.rows, self.fixed.1, self.in_first.1, row)
    }

    /// A visible cell's bounds in window coordinates.
    pub fn cell_bounds(&self, at: CellRef) -> Option<Bounds<Pixels>> {
        let (x, w) = self.col(at.col)?;
        let (y, h) = self.row(at.row)?;
        Some(self.abs(x, y, w, h))
    }

    pub(crate) fn abs(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(
            self.bounds.origin + point(px(x), px(y)),
            size(px(w.max(0.0)), px(h.max(0.0))),
        )
    }

    /// A rectangle's bounds, running past the edges where it continues off
    /// screen, or `None` when none of it is visible. Only right for the
    /// layout of one pane.
    pub(crate) fn rect_bounds(&self, r: Rect) -> Option<Bounds<Pixels>> {
        // The visible lines in `a..=b`: where they start and end.
        let span = |lines: &[(u32, f32, f32)], from: u32, a: u32, b: u32| {
            let far = 10_000.0;
            let first = lines.partition_point(|l| l.0 < a);
            let end = lines.partition_point(|l| l.0 <= b);
            if first >= end {
                return None;
            }
            let past = lines.last().is_some_and(|l| b > l.0);
            let start = lines[first].1 - if a < from { far } else { 0.0 };
            let last = lines[end - 1];
            Some((start, last.1 + last.2 + if past { far } else { 0.0 }))
        };
        let (x0, x1) = span(&self.cols, self.from.0, r.left, r.right)?;
        let (y0, y1) = span(&self.rows, self.from.1, r.top, r.bottom)?;
        Some(self.abs(x0, y0, x1 - x0, y1 - y0))
    }

    pub(crate) fn cells_clip(&self) -> Bounds<Pixels> {
        self.abs(
            self.header_w,
            self.header_h,
            self.width() - self.header_w,
            self.height() - self.header_h,
        )
    }

    /// The parts that scroll on their own, each with its clip.
    pub(crate) fn split_up(&self) -> Vec<(Layout, Bounds<Pixels>)> {
        if let Some(papers) = &self.papers {
            return self.page_panes(papers);
        }
        let mut out = Vec::new();
        let (nc, nr) = self.fixed;
        let (sx, sy) = self.split;
        for (rows, top, bottom, row_from) in [
            (&self.rows[..nr], self.header_h, sy, self.first.1),
            (
                &self.rows[nr..],
                sy + self.bar.1,
                self.height(),
                self.from.1,
            ),
        ] {
            for (cols, left, right, col_from) in [
                (&self.cols[..nc], self.header_w, sx, self.first.0),
                (&self.cols[nc..], sx + self.bar.0, self.width(), self.from.0),
            ] {
                if rows.is_empty() || cols.is_empty() {
                    continue;
                }
                let l = Layout {
                    dots: self.dots,
                    cols: cols.to_vec(),
                    rows: rows.to_vec(),
                    fixed: (0, 0),
                    from: (col_from, row_from),
                    bounds: self.bounds,
                    header_h: self.header_h,
                    header_w: self.header_w,
                    gutter: self.gutter,
                    full_rows: self.full_rows,
                    split: (left, top),
                    ..Layout::default()
                };
                out.push((l, self.abs(left, top, right - left, bottom - top)));
            }
        }
        out
    }
}

/// The line of a part of the window at `v`, or the last one before it.
fn line_at(lines: &[(u32, f32, f32)], v: f32) -> Option<u32> {
    let i = lines.partition_point(|l| l.1 + l.2 <= v);
    lines.get(i).or(lines.last()).map(|l| l.0)
}

/// Where a line is: in the active part when it shows in both.
fn find_line(
    lines: &[(u32, f32, f32)],
    fixed: usize,
    in_first: bool,
    line: u32,
) -> Option<(f32, f32)> {
    let find = |part: &[(u32, f32, f32)]| {
        let i = part.binary_search_by_key(&line, |l| l.0).ok()?;
        Some((part[i].1, part[i].2))
    };
    let (first, rest) = lines.split_at(fixed);
    match in_first {
        true => find(first).or_else(|| find(rest)),
        false => find(rest).or_else(|| find(first)),
    }
}

pub(crate) enum Draw {
    Quad(PaintQuad, Bounds<Pixels>),
    Text(Box<ShapedLine>, Point<Pixels>, Bounds<Pixels>),
    /// A line of a cell's text with its line height.
    Line(Box<ShapedLine>, Point<Pixels>, Bounds<Pixels>, f32),
    Path(Path, Hsla, Bounds<Pixels>),
    /// A chart with its corner at the point.
    List(
        std::rc::Rc<ed_render::DisplayList>,
        SharedPainter,
        Point<Pixels>,
        Bounds<Pixels>,
    ),
    /// An object with its corner at the point, and its pictures.
    Shape(
        std::rc::Rc<ed_render::DisplayList>,
        SharedPainter,
        std::rc::Rc<MediaMap>,
        Point<Pixels>,
        Bounds<Pixels>,
    ),
    /// A sparkline with the corner of its cell at the point.
    Spark(
        std::sync::Arc<ed_render::DisplayList>,
        SharedPainter,
        Point<Pixels>,
        Bounds<Pixels>,
    ),
    Picture(
        std::sync::Arc<gpui::RenderImage>,
        Bounds<Pixels>,
        Bounds<Pixels>,
    ),
}

/// A cell's text style, ready to shape.
#[derive(Clone)]
pub(crate) struct CellFont {
    font: Font,
    /// Pixels.
    size: f32,
    underline: Option<UnderlineKind>,
    strike: bool,
    script: Script,
}

impl CellFont {
    /// The size its lines are high for: small letters take as much room as
    /// others.
    pub fn full(&self) -> f32 {
        self.size / self.script.scale()
    }

    pub fn drawn(&self) -> f32 {
        self.size
    }

    pub fn script(&self) -> Script {
        self.script
    }

    /// An underline that the text system cannot draw.
    pub fn special_underline(&self) -> Option<UnderlineKind> {
        self.underline.filter(|k| *k != UnderlineKind::Single)
    }

    /// The font and its size in pixels.
    pub fn parts(self) -> (Font, f32) {
        (self.font, self.size)
    }

    fn runs(&self, len: usize, c: Hsla) -> [TextRun; 1] {
        [TextRun {
            len,
            font: self.font.clone(),
            color: c,
            background_color: None,
            underline: (self.underline == Some(UnderlineKind::Single)).then(|| UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            strikethrough: self.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                ..Default::default()
            }),
        }]
    }

    pub fn shape(&self, window: &Window, text: &str, c: u32) -> ShapedLine {
        let text = text.replace(['\n', '\r'], " ");
        let runs = self.runs(text.len(), color(c));
        window
            .text_system()
            .shape_line(SharedString::from(text), px(self.size), &runs, None)
    }

    /// Breaks `text` at its line breaks and where it is wider than `width`.
    /// Spaces at a break take no room, so lines align by their text.
    fn wrap(&self, window: &Window, text: &str, width: f32, c: u32) -> Vec<ShapedLine> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let runs = self.runs(text.len(), color(c));
        let paragraphs = window
            .text_system()
            .shape_text(
                SharedString::from(text),
                px(self.size),
                &runs,
                Some(px(width.max(1.0))),
                None,
            )
            .unwrap_or_default();
        let mut lines = Vec::new();
        for p in &paragraphs {
            let layout = &p.unwrapped_layout;
            let breaks = p.wrap_boundaries().iter().filter_map(|b| {
                let glyph = layout.runs.get(b.run_ix)?.glyphs.get(b.glyph_ix)?;
                Some(glyph.index)
            });
            let mut start = 0;
            for end in breaks.chain([p.text.len()]) {
                let line = p.text.get(start..end).unwrap_or_default();
                lines.push(self.shape(window, line.trim_end(), c));
                start = end;
            }
        }
        lines
    }

    fn line_h(&self) -> f32 {
        line_height(self.full())
    }

    fn zoomed(mut self, zoom: f32) -> Self {
        self.size *= zoom;
        self
    }
}

/// How far a cell's indent moves its text, about three spaces a step.
pub(crate) fn indent_px(style: &CellStyle) -> f32 {
    match style.h_align {
        HAlign::Left | HAlign::Right => style.indent as f32 * 9.0,
        _ => 0.0,
    }
}

/// A size at `zoom` in whole pixels. What shows at 100% never vanishes.
pub(crate) fn zoomed(px: f32, zoom: f32) -> f32 {
    match px > 0.0 && zoom != 1.0 {
        true => (px * zoom).round().max(1.0),
        false => px,
    }
}

/// Points to pixels at 96 per inch.
fn points_px(points: f64) -> f32 {
    (points.clamp(1.0, 409.0) * 96.0 / 72.0) as f32
}

/// The room one line of text takes in a cell, for Calibri as high as its row,
/// 20 at 11 points. Lines of a wrapped text are 2 pixels closer.
fn row_height(size: f32) -> f32 {
    ((size * 1.2207).round() + 2.0).min(MAX_ROW_H)
}

fn line_height(size: f32) -> f32 {
    (size * 1.2207).round().max(1.0)
}

/// How far down a cell text `text_h` high starts.
fn v_offset(align: VAlign, cell_h: f32, text_h: f32) -> f32 {
    // Text that does not fit shows its first line.
    let room = (cell_h - text_h).max(0.0);
    match align {
        VAlign::Top => 0.0,
        VAlign::Center => (room / 2.0).floor(),
        VAlign::Bottom => room,
    }
}

/// Heights of rows seen so far, kept until something they depend on changes.
#[derive(Default)]
pub(crate) struct RowHeights {
    sheet: usize,
    resize: Option<(u32, f32)>,
    /// Of rows without content: the tallest font of a formatted column.
    empty: Option<f32>,
    rows: HashMap<u32, f32>,
}

impl RowHeights {
    /// The height of a row as far as it was seen: rows no frame showed yet
    /// count as empty ones.
    pub fn known(&self, row: u32) -> f32 {
        let seen = self.rows.get(&row).copied();
        seen.or(self.empty).unwrap_or(ROW_H)
    }
}

/// On and off lengths of a border's dashes, and its thickness.
pub(crate) fn border_pattern(line: BorderLine) -> (&'static [f32], f32) {
    use BorderLine as L;
    match line {
        L::Thin => (&[], 1.0),
        L::Hair => (&[1.0, 1.0], 1.0),
        L::Medium => (&[], 2.0),
        L::Thick | L::Double => (&[], 3.0),
        L::Dotted => (&[2.0, 2.0], 1.0),
        L::Dashed => (&[4.0, 2.0], 1.0),
        L::MediumDashed => (&[9.0, 3.0], 2.0),
        L::DashDot => (&[9.0, 3.0, 3.0, 3.0], 1.0),
        L::MediumDashDot | L::SlantDashDot => (&[9.0, 3.0, 3.0, 3.0], 2.0),
        L::DashDotDot => (&[9.0, 3.0, 3.0, 3.0, 3.0, 3.0], 1.0),
        L::MediumDashDotDot => (&[9.0, 3.0, 3.0, 3.0, 3.0, 3.0], 2.0),
    }
}

/// Pieces of a line of `len` pixels: start and length of each.
pub(crate) fn dashes(pattern: &[f32], len: f32) -> Vec<(f32, f32)> {
    if pattern.is_empty() {
        return vec![(0.0, len)];
    }
    let mut out = Vec::new();
    let mut at = 0.0;
    for (i, step) in pattern.iter().cycle().enumerate() {
        if at >= len {
            break;
        }
        if i % 2 == 0 {
            out.push((at, step.min(len - at)));
        }
        at += step;
    }
    out
}

pub(crate) fn color(c: u32) -> Hsla {
    rgb(c).into()
}

pub(crate) fn rect_quad(
    d: &mut Vec<Draw>,
    b: Bounds<Pixels>,
    c: impl Into<Hsla>,
    clip: Bounds<Pixels>,
) {
    d.push(Draw::Quad(fill(b, c.into()), clip));
}

/// A small triangle that points down in the middle of `b`.
pub(crate) fn triangle(d: &mut Vec<Draw>, b: Bounds<Pixels>, c: Hsla, clip: Bounds<Pixels>) {
    let m = b.center();
    let mut path = PathBuilder::fill();
    path.move_to(m + point(px(-4.), px(-2.)));
    path.line_to(m + point(px(4.), px(-2.)));
    path.line_to(m + point(px(0.), px(2.5)));
    path.close();
    if let Ok(path) = path.build() {
        d.push(Draw::Path(path, c, clip));
    }
}

/// A line of text in the font of the window.
pub(crate) fn plain_line(
    window: &Window,
    text: &str,
    font_size: f32,
    c: impl Into<Hsla>,
) -> ShapedLine {
    shape(window, text, font(UI_FONT), font_size, c.into())
}

fn shape(window: &Window, text: &str, f: Font, font_size: f32, c: Hsla) -> ShapedLine {
    let text = text.replace(['\n', '\r'], " ");
    let run = TextRun {
        len: text.len(),
        font: f,
        color: c,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text), px(font_size), &[run], None)
}

/// Draws a line being edited with its selection, composition underline and
/// caret, scrolled so the caret stays inside `clip`. Returns the shaped line
/// and where its start was drawn.
#[allow(clippy::too_many_arguments)]
fn edit_draws(
    d: &mut Vec<Draw>,
    window: &Window,
    line: &LineEdit,
    f: Font,
    font_size: f32,
    origin: Point<Pixels>,
    clip: Bounds<Pixels>,
    line_h: f32,
    caret: bool,
) -> (ShapedLine, Point<Pixels>) {
    let text_color = color(theme::TEXT);
    let marked = line.marked.clone().unwrap_or(0..0);
    let run = |len: usize, underline: bool| TextRun {
        len,
        font: f.clone(),
        color: text_color,
        background_color: None,
        underline: underline.then(|| UnderlineStyle {
            thickness: px(1.),
            ..Default::default()
        }),
        strikethrough: None,
    };
    let runs: Vec<TextRun> = [
        run(marked.start, false),
        run(marked.len(), true),
        run(line.text.len() - marked.end, false),
    ]
    .into_iter()
    .filter(|r| r.len > 0)
    .collect();
    let shaped = window.text_system().shape_line(
        SharedString::from(line.text.clone()),
        px(font_size),
        &runs,
        None,
    );
    let caret_x = shaped.x_for_index(line.cursor());
    let room = clip.right() - origin.x - px(4.);
    let shift = (caret_x - room).max(px(0.));
    let o = origin - point(shift, px(0.));
    if !line.sel.is_empty() {
        let (a, b) = (
            shaped.x_for_index(line.sel.start),
            shaped.x_for_index(line.sel.end),
        );
        rect_quad(
            d,
            Bounds::new(o + point(a, px(2.)), size(b - a, px(line_h - 4.))),
            rgba(0x0078d455),
            clip,
        );
    }
    d.push(Draw::Line(Box::new(shaped.clone()), o, clip, line_h));
    if caret {
        rect_quad(
            d,
            Bounds::new(o + point(caret_x, px(2.)), size(px(1.5), px(line_h - 4.))),
            color(theme::TEXT),
            clip,
        );
    }
    (shaped, o)
}

/// What limits a text that is wider than its cell.
struct Around<'a> {
    /// The first empty column before the cell, and the next one that has
    /// content.
    before: u32,
    after: u32,
    last_col: u32,
    taken: &'a dyn Fn(&CellRef) -> bool,
}

impl SheetView {
    /// The font a cell is drawn in: its own, or the bundled one when it is
    /// not installed.
    pub(crate) fn cell_font(&self, window: &Window, style: &CellStyle) -> CellFont {
        self.font_in(window.text_system(), style)
    }

    pub(crate) fn font_in(&self, system: &gpui::TextSystem, style: &CellStyle) -> CellFont {
        let (name, points) = self.book.font_of(style);
        let own = crate::fonts::look(name, system);
        let fonts = self.fonts.get_or_init(|| {
            let names = system.all_font_names();
            names.iter().map(|n| n.to_lowercase()).collect()
        });
        let known = fonts.contains(&name.to_lowercase());
        let mut f = own.unwrap_or_else(|| {
            font(if known {
                name.to_owned()
            } else {
                FALLBACK_FONT.to_owned()
            })
        });
        if style.bold {
            f = f.bold();
        }
        if style.italic {
            f = f.italic();
        }
        CellFont {
            font: f,
            size: points_px(points) * style.script.scale(),
            underline: style.underline.then_some(style.underline_kind),
            strike: style.strike,
            script: style.script,
        }
    }

    /// The text of a cell `w` wide that breaks into lines, and the width it
    /// has, at `zoom`.
    fn wrapped_text(
        &self,
        at: CellRef,
        style: &CellStyle,
        w: f32,
        zoom: f32,
    ) -> Option<(Cow<'_, str>, f32)> {
        let width = w - (2.0 * PAD + indent_px(style) + self.box_room(at)) * zoom;
        if !(style.wrap || style.h_align == HAlign::Justify) || width <= 0.0 {
            return None;
        }
        match self.book.value_at(self.sheet, at) {
            Cow::Borrowed(CellValue::Text(t)) => Some((Cow::Borrowed(t), width)),
            Cow::Owned(CellValue::Text(t)) => Some((Cow::Owned(t), width)),
            _ => None,
        }
    }

    /// The text of a cell that does not run straight, at `zoom`.
    fn turned_text(&self, text: &str, style: &CellStyle, zoom: f32) -> Option<Turned> {
        if style.turn == Turn::Level {
            return None;
        }
        let painter = self.drawings.painter.as_ref()?;
        let painter = painter.borrow();
        let (name, points) = self.book.font_of(style);
        let run = crate::pages::run_style(painter.shaper(), name, points, style);
        let size = points_px(points) * zoom;
        let run = ed_text::RunStyle { size, ..run };
        Turned::new(painter.shaper(), text, style.turn, run, line_height(size))
    }

    /// The height a turned text needs at 100%.
    fn turned_h(&self, at: CellRef, style: &CellStyle) -> Option<f32> {
        if style.turn == Turn::Level || self.book.merge_at(self.sheet, at).is_some() {
            return None;
        }
        let text = self.book.shown(self.sheet, at).text?;
        Some(self.turned_text(&text, style, 1.0)?.h + 2.0)
    }

    /// The height of a row on the screen.
    pub(crate) fn row_h(&mut self, row: u32, window: &Window) -> f32 {
        if self.on_paper() && self.paper_line(Axis::Rows, row).is_none() {
            self.find_paper_row(row);
        }
        if let Some(h) = self.paper_line(Axis::Rows, row) {
            return h;
        }
        let zoom = self.zoom();
        zoomed(self.row_px(row, window), zoom)
    }

    /// Height of a row at 100%: none when hidden, the one set by hand, or else its
    /// largest font and its longest wrapped text.
    pub(crate) fn row_px(&mut self, row: u32, window: &Window) -> f32 {
        if let Some((r, h)) = self.resize_height
            && r == row
        {
            return h;
        }
        if let Some(s) = self.book.sheet(self.sheet) {
            if s.hidden_rows.contains(row) {
                return 0.0;
            }
            if let Some(points) = s.row_heights.get(row) {
                return (points * 96.0 / 72.0).round() as f32;
            }
        }
        if self.heights.sheet != self.sheet || self.heights.resize != self.resize_width {
            self.heights = RowHeights {
                sheet: self.sheet,
                resize: self.resize_width,
                ..Default::default()
            };
        }
        if let Some(h) = self.heights.rows.get(&row) {
            return *h;
        }
        let Some(s) = self.book.sheet(self.sheet) else {
            return ROW_H;
        };
        let style_h = |id| {
            let (name, points) = self.book.font_of(self.book.style(id));
            crate::fonts::row_px(name, points).min(MAX_ROW_H)
        };
        let empty = self.heights.empty.unwrap_or_else(|| {
            let ids: HashSet<_> = s.col_styles.values().copied().collect();
            ids.into_iter()
                .map(style_h)
                .fold(style_h(Default::default()), f32::max)
        });
        let mut h = match s.row_styles.get(&row) {
            Some(id) => style_h(*id),
            None => empty,
        };
        let cells = s.cells.range(
            CellRef { row, col: 0 }..=CellRef {
                row,
                col: ed_model::sheet_ops::MAX_COLS,
            },
        );
        for (at, c) in cells {
            h = h.max(style_h(c.style));
            let style = self.book.style(c.style);
            if let Some(tall) = self.turned_h(*at, style) {
                h = h.max(tall);
                continue;
            }
            if let Some((text, width)) = self.wrapped_text(*at, style, self.col_px(at.col), 1.0)
                && self.book.merge_at(self.sheet, *at).is_none()
            {
                let f = self.cell_font(window, style);
                let lines = f.wrap(window, &text, width, theme::TEXT);
                h = h.max(lines.len() as f32 * f.line_h() + 2.0);
            }
        }
        let h = h.min(MAX_ROW_H);
        self.heights.empty = Some(empty);
        self.heights.rows.insert(row, h);
        h
    }

    /// Scrolls down as far as needed to show all of `row`.
    fn reveal_row(&mut self, row: u32, height: f32, window: &Window) {
        if row <= self.top {
            self.top = row;
            return;
        }
        let mut used = self.row_h(row, window);
        let mut first = row;
        while let Some(before) = first.checked_sub(1).and_then(|r| self.row_before(r))
            && before >= self.top
        {
            used += self.row_h(before, window);
            if used > height {
                self.top = first;
                return;
            }
            first = before;
        }
    }

    /// The last visible row up to `row`.
    pub(crate) fn row_before(&self, row: u32) -> Option<u32> {
        self.book.sheet(self.sheet)?.hidden_rows.prev_free(row)
    }

    /// The first visible row from `row` on; `MAX_ROWS` when there is none.
    pub(crate) fn next_row(&self, row: u32) -> u32 {
        let sheet = self.book.sheet(self.sheet);
        sheet.map_or(row, |s| s.hidden_rows.next_free(row))
    }

    pub(crate) fn compute_layout(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Layout {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        self.follow_split();
        let (bars, in_first) = (self.bars().unwrap_or_default(), self.in_first());
        let frozen = self.frozen();
        let headings = self.screen().is_none_or(|s| s.headings);
        let gutter = match headings {
            true => self.outline_room(),
            false => (0.0, 0.0),
        };
        let dots = Dots {
            scale: window.scale_factor(),
        };
        if self.on_paper()
            && let Some(l) = self.paper_layout(bounds, dots, gutter)
        {
            return l;
        }
        let (left_edge, top_edge) = (f32::from(bounds.left()), f32::from(bounds.top()));
        let header_h = if headings { HEADER_H + gutter.1 } else { 0.0 };
        let header_h = dots.edge(top_edge, header_h);
        // Rows and columns begin and end on whole pixels of the screen.
        let on_y = |row, y, h| {
            let (y, h) = dots.between(top_edge, y, h);
            (row, y, h)
        };
        let on_x = |col, x, w| {
            let (x, w) = dots.between(left_edge, x, w);
            (col, x, w)
        };
        let mut rows = Vec::new();
        let mut y = header_h;
        let mut row = self.next_row(0);
        while row < frozen.rows && y < h {
            let rh = self.row_h(row, window);
            rows.push(on_y(row, y, rh));
            y += rh;
            row = self.next_row(row + 1);
        }
        let bar = |on: f32, edge: f32| match on > 0.0 {
            true => dots.edge(edge, BAR),
            false => 0.0,
        };
        let thick = (bar(bars.0, 0.0), bar(bars.1, 0.0));
        if bars.1 > 0.0 {
            y = bar_place(header_h, h, bars.1);
        }
        let split_y = dots.edge(top_edge, y);
        if let Some(row) = self.reveal.take()
            && row >= frozen.rows
        {
            let room = match in_first.1 {
                true => split_y - header_h,
                false => h - split_y - thick.1,
            };
            self.in_active_part(|v| v.reveal_row(row, room, window));
        }
        let mut first_row = 0;
        if bars.1 > 0.0 {
            let mut row = self.next_row(self.parts.first.row);
            if row >= MAX_ROWS {
                row = self.row_before(MAX_ROWS - 1).unwrap_or(0);
            }
            (self.parts.first.row, first_row) = (row, row);
            let mut at = header_h;
            while row < MAX_ROWS && (at < split_y || rows.is_empty()) {
                let rh = self.row_h(row, window);
                rows.push(on_y(row, at, rh));
                at += rh;
                row = self.next_row(row + 1);
            }
            y = split_y + thick.1;
        }
        let fixed_rows = rows.len();
        self.top = self.next_row(self.top.max(frozen.rows));
        if self.top >= MAX_ROWS {
            self.top = self.row_before(MAX_ROWS - 1).unwrap_or(0);
        }
        let before = |i: u32, free: Option<u32>| free.filter(|f| *f < i).map_or(0, |f| f + 1);
        let row_from = before(
            self.top,
            self.top.checked_sub(1).and_then(|r| self.row_before(r)),
        );
        let mut row = self.top;
        while row < MAX_ROWS && (y < h || rows.len() == fixed_rows) {
            let rh = self.row_h(row, window);
            rows.push(on_y(row, y, rh));
            y += rh;
            row = self.next_row(row + 1);
        }
        let (seen, end) = match in_first.1 {
            true => (&rows[..fixed_rows], split_y),
            false => (&rows[fixed_rows..], h),
        };
        let full = seen.iter().filter(|r| r.1 + r.2 <= end).count();
        let last = rows.last().map_or(0, |r| r.0);
        let last = last.max(fixed_rows.checked_sub(1).map_or(0, |i| rows[i].0));
        let digits = (last + 1).to_string().len() as f32;
        let header_w = match headings {
            true => (digits * 7.0 + 14.0).max(32.0) + gutter.0,
            false => 0.0,
        };
        let header_w = dots.edge(left_edge, header_w);

        let none = Default::default();
        let hidden_cols = self
            .book
            .sheet(self.sheet)
            .map_or(&none, |s| &s.hidden_cols);
        let mut cols = Vec::new();
        let mut x = header_w;
        let mut col = hidden_cols.next_free(0);
        while col < frozen.cols && x < w {
            let cw = self.col_w(col);
            cols.push(on_x(col, x, cw));
            x += cw;
            col = hidden_cols.next_free(col + 1);
        }
        if bars.0 > 0.0 {
            x = bar_place(header_w, w, bars.0);
        }
        let split_x = dots.edge(left_edge, x);
        let mut first_col = 0;
        if bars.0 > 0.0 {
            let mut col = hidden_cols.next_free(self.parts.first.col);
            if col >= MAX_COLS {
                col = hidden_cols.prev_free(MAX_COLS - 1).unwrap_or(0);
            }
            first_col = col;
            let mut at = header_w;
            while col < MAX_COLS && (at < split_x || cols.is_empty()) {
                let cw = self.col_w(col);
                cols.push(on_x(col, at, cw));
                at += cw;
                col = hidden_cols.next_free(col + 1);
            }
            x = split_x + thick.0;
        }
        let fixed_cols = cols.len();
        let mut left = hidden_cols.next_free(self.left.max(frozen.cols));
        if left >= MAX_COLS {
            left = hidden_cols.prev_free(MAX_COLS - 1).unwrap_or(0);
        }
        let col_from = before(
            left,
            left.checked_sub(1).and_then(|c| hidden_cols.prev_free(c)),
        );
        let mut col = left;
        while x < w && col < MAX_COLS {
            let cw = self.col_w(col);
            cols.push(on_x(col, x, cw));
            x += cw;
            col = hidden_cols.next_free(col + 1);
        }
        self.left = left;
        if bars.0 > 0.0 {
            self.parts.first.col = first_col;
        }
        Layout {
            bounds,
            dots,
            header_h,
            header_w,
            gutter,
            cols,
            rows,
            full_rows: full.max(1) as u32,
            fixed: (fixed_cols, fixed_rows),
            split: (split_x, split_y),
            from: (col_from, row_from),
            first: (first_col, first_row),
            bar: thick,
            in_first,
            papers: None,
        }
    }

    pub(crate) fn pane(&mut self, l: Layout, clip: Bounds<Pixels>, window: &Window) -> Pane {
        let view = Rect {
            top: l.rows[0].0,
            left: l.cols[0].0,
            bottom: l.rows[l.rows.len() - 1].0,
            right: l.cols[l.cols.len() - 1].0,
        };
        let ranges: Vec<Rect> = self.book.merges_in(self.sheet, view).collect();
        let mut merges = Vec::with_capacity(ranges.len());
        let mut covered = HashMap::new();
        for (i, r) in ranges.into_iter().enumerate() {
            let rows = l.rows.iter().filter(|x| (r.top..=r.bottom).contains(&x.0));
            for row in rows {
                let cols = l.cols.iter().filter(|x| (r.left..=r.right).contains(&x.0));
                covered.extend(cols.map(|c| {
                    (
                        CellRef {
                            row: row.0,
                            col: c.0,
                        },
                        i,
                    )
                }));
            }
            let widths = |a: u32, b: u32| (a..b).map(|c| self.col_w(c)).sum::<f32>();
            let x = match r.left < view.left {
                true => l.cols[0].1 - widths(r.left, view.left),
                false => {
                    l.cols[l
                        .cols
                        .partition_point(|c| c.0 < r.left)
                        .min(l.cols.len() - 1)]
                    .1
                }
            };
            let w = match l.col(r.right) {
                Some((last, w)) => last + w - x,
                None => widths(r.left, r.right + 1),
            };
            let y = match r.top < view.top {
                // Far above, the exact place no longer matters.
                true => {
                    l.rows[0].1
                        - self.rows_px(r.top.max(view.top.saturating_sub(500)), view.top, window)
                }
                false => {
                    l.rows[l
                        .rows
                        .partition_point(|c| c.0 < r.top)
                        .min(l.rows.len() - 1)]
                    .1
                }
            };
            let h = match l.row(r.bottom) {
                Some((last, h)) => last + h - y,
                None => {
                    let bottom = r.bottom.min(view.bottom.saturating_add(500));
                    self.rows_px(r.top, bottom + 1, window)
                }
            };
            merges.push(Merged {
                r,
                area: Area { x, y, w, h },
            });
        }
        Pane {
            l,
            clip,
            merges,
            covered,
        }
    }

    fn rows_px(&mut self, from: u32, to: u32, window: &Window) -> f32 {
        (from..to).map(|r| self.row_h(r, window)).sum()
    }

    /// Where a cell, or the merged cell it belongs to, shows.
    pub(crate) fn shown_bounds(&self, l: &Layout, at: CellRef) -> Option<Bounds<Pixels>> {
        let Some(m) = self.book.merge_at(self.sheet, at) else {
            return l.cell_bounds(at);
        };
        l.split_up().into_iter().find_map(|(pane, clip)| {
            let b = pane.rect_bounds(m)?.intersect(&clip);
            (b.size.width > px(0.)).then_some(b)
        })
    }

    /// Everything the grid shows, in painting order.
    pub(crate) fn grid_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        self.find_pages();
        let l = self.compute_layout(bounds, window);
        self.find_tinted(&l);
        let mut d = Vec::new();
        rect_quad(&mut d, bounds, color(theme::SURFACE), bounds);
        match l.papers.is_some() {
            true => self.draw_papers(&l, window, &mut d),
            false => self.background(&l, &mut d),
        }
        if l.papers.is_none() && (l.cols.is_empty() || l.rows.is_empty()) {
            self.layout = Some(l);
            return d;
        }
        let mut placed = Vec::new();
        for (i, (pane, clip)) in l.split_up().into_iter().enumerate() {
            let pane = self.pane(pane, clip, window);
            self.pane_frame(&pane, window, &mut d);
            let here = self.place_drawings(i, &pane, window);
            self.draw_drawings(&here, &mut d);
            placed.extend(here);
        }
        self.drawings.placed = placed;
        let line = color(theme::FREEZE_LINE);
        let hair = l.dots.hair();
        if l.fixed.0 > 0 && l.bar.0 == 0.0 {
            rect_quad(
                &mut d,
                l.abs(l.split.0 - hair, l.header_h, hair, l.height()),
                line,
                bounds,
            );
        }
        if l.fixed.1 > 0 && l.bar.1 == 0.0 {
            rect_quad(
                &mut d,
                l.abs(l.header_w, l.split.1 - hair, l.width(), hair),
                line,
                bounds,
            );
        }
        self.buttons = self.find_buttons(&l);
        match l.bar == (0.0, 0.0) {
            true => self.draw_arrows(&l, l.cells_clip(), &mut d),
            false => {
                for (pane, clip) in l.split_up() {
                    self.draw_arrows(&pane, clip, &mut d);
                }
            }
        }
        self.draw_buttons(&l, &mut d);
        self.headers(&l, window, &mut d);
        self.draw_groups(&l, window, &mut d);
        let (across, down) = l.bar_bounds();
        for b in across.into_iter().chain(down) {
            rect_quad(&mut d, b, color(theme::BORDER), bounds);
        }
        self.cell_editor(&l, window, &mut d);
        self.draw_pen(&l, &mut d);
        self.layout = Some(l);
        d
    }

    pub(crate) fn draw_drawings(&mut self, placed: &[Placed], d: &mut Vec<Draw>) {
        for p in placed {
            let shown = self.shown(p);
            if self.is_object(p.index, &shown) {
                self.draw_object(&shown, d);
                continue;
            }
            let b = shown.area;
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            match self.face(p.index, w, h) {
                None => continue,
                Some(Face::List(list, painter)) => {
                    d.push(Draw::List(list, painter, b.origin, p.clip));
                }
                Some(Face::Picture(image)) => d.push(Draw::Picture(image, b, p.clip)),
                Some(Face::Blank) => {
                    let frame = quad(
                        b,
                        px(0.),
                        color(theme::RIBBON),
                        px(1.),
                        color(theme::BORDER),
                        BorderStyle::Solid,
                    );
                    d.push(Draw::Quad(frame, p.clip));
                }
            }
        }
        // The handles stay in sight when another drawing covers the picked one.
        self.draw_handles(placed, d);
    }

    pub(crate) fn pane_frame(&self, l: &Pane, window: &Window, d: &mut Vec<Draw>) {
        let clip = l.clip;
        let (bottom, right) = (l.height(), l.width());
        let sheet = self.sheet;
        let hair = l.dots.hair();

        if self.screen().is_none_or(|s| s.gridlines) {
            let line = color(theme::GRID_LINE);
            for &(_, x, w) in &l.cols {
                rect_quad(d, l.abs(x + w - hair, l.header_h, hair, bottom), line, clip);
            }
            for &(_, y, h) in &l.rows {
                rect_quad(d, l.abs(l.header_w, y + h - hair, right, hair), line, clip);
            }
        }

        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let at = CellRef { row, col };
                if let Some(f) = self.fill_of(at) {
                    self.cell_back(l, d, at, Area { x, y, w, h }, f);
                }
            }
        }
        for m in &l.merges {
            let fill_color = self.fill_of(m.r.top_left());
            let Area { x, y, w, h } = m.area;
            let b = l.abs(x, y, w - hair, h - hair);
            rect_quad(d, b, color(fill_color.unwrap_or(theme::SURFACE)), clip);
            self.pattern_in(l, d, m.r.top_left(), b);
        }

        // Selection tint, leaving the active cell clear.
        let sel = self.rect();
        let others = self.others();
        for b in others.iter().filter_map(|r| l.rect_bounds(*r)) {
            rect_quad(d, b, rgba(0x2173_4622), clip);
        }
        if !self.is_single()
            && let Some(b) = l.rect_bounds(sel)
        {
            rect_quad(d, b, rgba(0x2173_4622), clip);
            let active = self.book.merge_at(sheet, self.sel.active);
            let active = active.unwrap_or(Rect::cell(self.sel.active));
            if let Some(cb) = l.rect_bounds(active) {
                let inner = Bounds::new(cb.origin, cb.size - size(px(hair), px(hair)));
                let fill_color = self.fill_of(self.sel.active).unwrap_or(theme::SURFACE);
                rect_quad(d, inner, color(fill_color), clip);
                self.pattern_in(l, d, self.sel.active, inner);
            }
        }
        self.data_bars(l, d);
        self.sparklines(l, d);
        self.note_corners(l, d);

        self.found_cells(l, d);
        // Suggested changes: tinted and framed, text drawn after the others.
        for p in self.pending.iter().filter(|p| p.sheet == sheet) {
            if let Some(b) = l.cell_bounds(p.at) {
                rect_quad(d, b, color(theme::PENDING_FILL), clip);
            }
        }

        for at in &self.tinted {
            let Some(b) = l.cell_bounds(*at) else {
                continue;
            };
            // A color of its own stays to be seen.
            if self.fill_of(*at).is_none() {
                rect_quad(d, b, color(theme::PENDING_FILL), clip);
            }
        }
        for b in self.struck.iter().filter_map(|at| l.cell_bounds(*at)) {
            rect_quad(d, b, color(theme::GONE_FILL), clip);
        }

        self.borders(l, d);
        self.cell_texts(l, window, d);
        self.pending_texts(l, window, d);
        for at in &self.struck {
            let Some(b) = l.cell_bounds(*at) else {
                continue;
            };
            if self.book.cell(sheet, *at).is_some_and(has_content) {
                let middle = b.origin.y + b.size.height / 2.;
                let line = Bounds::new(
                    point(b.origin.x + px(PAD), middle),
                    size((b.size.width - px(2. * PAD)).max(px(0.)), px(1.)),
                );
                rect_quad(d, line, color(theme::GONE_LINE), clip);
            }
        }
        for at in &self.tinted {
            let Some(b) = l.cell_bounds(*at) else {
                continue;
            };
            let hair = px(1.);
            let inner = Bounds::new(b.origin, size(b.size.width - hair, b.size.height - hair));
            d.push(Draw::Quad(
                quad(
                    inner,
                    px(0.),
                    gpui::transparent_black(),
                    hair,
                    color(theme::PENDING_BORDER),
                    BorderStyle::Dashed,
                ),
                clip,
            ));
        }
        self.page_marks(l, window, d);

        // The array that the active cell is part of.
        if let Some((_, area)) = self.book.array_at(sheet, self.sel.active)
            && !area.is_cell()
            && let Some(b) = l.rect_bounds(area)
        {
            let line = quad(
                b,
                px(0.),
                gpui::transparent_black(),
                px(1.),
                color(theme::ARRAY),
                BorderStyle::Solid,
            );
            d.push(Draw::Quad(line, clip));
        }
        let mut frame = |b: Bounds<Pixels>, style: BorderStyle| {
            let line = quad(
                b,
                px(0.),
                gpui::transparent_black(),
                px(l.dots.line(2.0)),
                color(theme::EXCEL),
                style,
            );
            d.push(Draw::Quad(line, clip));
        };
        // Copy marquee.
        if let Some(c) = &self.clip
            && c.sheet == sheet
            && let Some(b) = l.rect_bounds(c.rect)
        {
            frame(b, BorderStyle::Dashed);
        }
        // Among several ranges only the active cell has a frame.
        let framed = match others.is_empty() {
            true => sel,
            false => {
                let merged = self.book.merge_at(sheet, self.sel.active);
                merged.unwrap_or(Rect::cell(self.sel.active))
            }
        };
        if let Some(b) = l.rect_bounds(framed) {
            let one = px(l.dots.line(1.0));
            frame(
                Bounds::new(b.origin - point(one, one), b.size + size(one, one)),
                BorderStyle::Solid,
            );
        }
        if let Drag::Fill(to) | Drag::Table { to, .. } = self.drag
            && let Some(b) = l.rect_bounds(to)
        {
            frame(b, BorderStyle::Dashed);
        }
        // What a dialog is about.
        for b in self.marks.iter().filter_map(|r| l.rect_bounds(*r)) {
            frame(b, BorderStyle::Dashed);
        }
    }

    /// The buttons in the grid that show, and where a click hits them.
    pub(crate) fn find_buttons(&self, l: &Layout) -> Vec<(Button, Bounds<Pixels>)> {
        let mut out = Vec::new();
        if self.edit.is_some() {
            return out;
        }
        if l.bar == (0.0, 0.0) {
            self.cell_buttons(l, &mut out);
        } else {
            // A cell may show in more than one part.
            for (pane, clip) in l.split_up() {
                let mut here = Vec::new();
                self.cell_buttons(&pane, &mut here);
                here.retain(|(_, b)| clip.contains(&b.center()));
                out.extend(here);
            }
        }
        // What lies under a chart can be neither seen nor clicked.
        out.retain(|(_, b)| self.drawing_at(b.center()).is_none());
        self.group_buttons(l, &mut out);
        out
    }

    fn cell_buttons(&self, l: &Layout, out: &mut Vec<(Button, Bounds<Pixels>)>) {
        let r = self.sel.rect();
        let one = self.others().is_empty();
        if one && !r.full_rows() && !r.full_cols() && !matches!(self.drag, Drag::Cells) {
            // The last row and column of the selection that show.
            let last = CellRef {
                row: r.bottom,
                col: r.right,
            };
            let last = self.book.visible(self.sheet, last, Dir::Up);
            let last = self.book.visible(self.sheet, last, Dir::Left);
            if let Some(b) = self.shown_bounds(l, last) {
                let corner = b.bottom_right() - point(px(5.), px(5.));
                if l.cells_clip().contains(&corner) {
                    out.push((Button::Fill, Bounds::new(corner, size(px(8.), px(8.)))));
                }
            }
        }
        if let Some(button) = self.list_button()
            && let Some(b) = self.shown_bounds(l, self.sel.active)
        {
            let at = b.bottom_right() - point(px(0.), px(18.));
            if l.cells_clip().contains(&(at + point(px(1.), px(1.)))) {
                out.push((button, Bounds::new(at, size(px(16.), px(17.)))));
            }
        }
        let sheet = self.book.sheet(self.sheet);
        for (of, f) in sheet.into_iter().flat_map(crate::filter::filters) {
            for col in l.cols.iter().map(|c| c.0) {
                if col < f.range.left || col > f.range.right {
                    continue;
                }
                let row = f.range.top;
                let side = (16.0 * self.zoom()).clamp(8.0, 20.0);
                let out_of = px(side + 2.0);
                if let Some(b) = l.cell_bounds(CellRef { row, col })
                    && b.size.width > out_of
                {
                    let at = b.bottom_right() - point(out_of, out_of);
                    out.push((
                        Button::Filter(FilterColumn {
                            of,
                            column: col - f.range.left,
                        }),
                        Bounds::new(at, size(px(side), px(side))),
                    ));
                }
            }
        }
        self.table_corners(l, out);
        self.pivot_buttons(l, out);
        self.trace_buttons(l, out);
    }

    fn draw_buttons(&self, l: &Layout, d: &mut Vec<Draw>) {
        let clip = l.cells_clip();
        for &(button, b) in &self.buttons {
            match button {
                Button::Fill => {
                    rect_quad(d, b, color(theme::SURFACE), clip);
                    let inner = Bounds::new(
                        b.origin + point(px(1.), px(1.)),
                        b.size - size(px(1.), px(1.)),
                    );
                    rect_quad(d, inner, color(theme::EXCEL), clip);
                }
                Button::List => {
                    let frame = quad(
                        b,
                        px(2.),
                        color(theme::RIBBON),
                        px(1.),
                        color(theme::HEADER_TEXT),
                        BorderStyle::Solid,
                    );
                    d.push(Draw::Quad(frame, clip));
                    triangle(d, b, color(theme::HEADER_TEXT), clip);
                }
                Button::Trace(_) => self.draw_trace_button(b, d, clip),
                Button::Pivot(at) => self.draw_pivot_button(at, b, d, clip),
                // With the margin they are in.
                Button::Group { .. } | Button::Level { .. } => {}
                Button::Table(_) => {
                    let (low, right) = (b.bottom() - px(2.), b.right() - px(2.));
                    let c = color(theme::EXCEL);
                    let across = Bounds::new(point(b.left(), low), size(b.size.width, px(2.)));
                    let down = Bounds::new(point(right, b.top()), size(px(2.), b.size.height));
                    rect_quad(d, across, c, clip);
                    rect_quad(d, down, c, clip);
                }
                Button::Filter(FilterColumn { of, column }) => {
                    let f = self.book.filter_of(self.sheet, of);
                    let on = f.is_some_and(|f| f.columns.contains_key(&column));
                    let (back, mark) = match on {
                        true => (theme::EXCEL, theme::SURFACE),
                        false => (theme::SURFACE, theme::HEADER_TEXT),
                    };
                    let frame = quad(
                        b,
                        px(2.),
                        color(back),
                        px(1.),
                        color(theme::BORDER),
                        BorderStyle::Solid,
                    );
                    d.push(Draw::Quad(frame, clip));
                    triangle(d, b, color(mark), clip);
                }
            }
        }
    }

    /// The color behind a cell: from its rules, or its own.
    fn fill_of(&self, at: CellRef) -> Option<u32> {
        let effect = self.book.effect(self.sheet, at);
        let look = effect.and_then(|e| e.look.fill_color);
        look.or(self.book.drawn_style(self.sheet, at).shown_fill())
    }

    /// The color behind a cell, or its pattern. With slanted text the cell
    /// leans as well.
    fn cell_back(&self, l: &Pane, d: &mut Vec<Draw>, at: CellRef, a: Area, fill: u32) {
        let style = self.book.drawn_style(self.sheet, at);
        let lean = crate::table_lines::lean(&style, a.h);
        if let Some(lean) = lean.filter(|_| !l.covered.contains_key(&at)) {
            let piece = crate::table_lines::leaning(a.x, a.y, a.w, a.h, lean);
            crate::table_lines::put(d, &[piece], l.bounds.origin, color(fill), l.clip);
            return;
        }
        let b = l.abs(a.x, a.y, a.w, a.h);
        if !self.pattern_in(l, d, at, b) {
            rect_quad(d, b, color(fill), l.clip);
        }
    }

    fn pattern_in(&self, l: &Pane, d: &mut Vec<Draw>, at: CellRef, b: Bounds<Pixels>) -> bool {
        let style = self.book.drawn_style(self.sheet, at);
        if style.pattern.is_none() {
            return false;
        }
        let effect = self.book.effect(self.sheet, at);
        if effect.is_some_and(|e| e.look.fill_color.is_some()) {
            return false;
        }
        let (origin, scale) = (l.bounds.origin, l.dots.scale);
        self.tiles.put(d, &style, b, origin, scale, l.clip)
    }

    fn note_corners(&self, l: &Pane, d: &mut Vec<Draw>) {
        let Some(notes) = self.book.sheet(self.sheet).map(|s| &s.comments) else {
            return;
        };
        let (Some(first), Some(last)) = (l.cols.first(), l.cols.last()) else {
            return;
        };
        if notes.is_empty() {
            return;
        }
        let mut mark = |b: Bounds<Pixels>, c: &ed_model::sheet::Comment| {
            let ink = match &c.thread {
                None => theme::NOTE,
                Some(t) if t.resolved => theme::MUTED,
                Some(_) => theme::COMMENT,
            };
            if let Some(path) = crate::notes::corner(b) {
                d.push(Draw::Path(path, color(ink), l.clip));
            }
        };
        for &(row, y, h) in &l.rows {
            let from = CellRef { row, col: first.0 };
            for at in notes.range(from..=CellRef { row, col: last.0 }) {
                let col = l.cols.iter().find(|c| c.0 == at.0.col);
                if let Some(&(_, x, w)) = col.filter(|_| !l.covered.contains_key(at.0)) {
                    mark(l.abs(x, y, w - 1.0, h - 1.0), at.1);
                }
            }
        }
        for m in &l.merges {
            if let Some(c) = notes.get(&m.r.top_left()) {
                let Area { x, y, w, h } = m.area;
                mark(l.abs(x, y, w - 1.0, h - 1.0), c);
            }
        }
    }

    fn sparklines(&self, l: &Pane, d: &mut Vec<Draw>) {
        let Some(painter) = &self.drawings.painter else {
            return;
        };
        if self.book.sparks(self.sheet).is_empty() {
            return;
        }
        let zoom = self.zoom();
        let mut put = |at: CellRef, x: f32, y: f32, w: f32, h: f32| {
            let list = self.book.sparkline(self.sheet, at, w - 1.0, h - 1.0, zoom);
            if let Some(list) = list {
                let b = l.abs(x, y, w - 1.0, h - 1.0);
                let clip = b.intersect(&l.clip);
                d.push(Draw::Spark(list, painter.clone(), b.origin, clip));
            }
        };
        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let at = CellRef { row, col };
                if !l.covered.contains_key(&at) {
                    put(at, x, y, w, h);
                }
            }
        }
        for m in &l.merges {
            let Area { x, y, w, h } = m.area;
            put(m.r.top_left(), x, y, w, h);
        }
    }

    fn data_bars(&self, l: &Pane, d: &mut Vec<Draw>) {
        if self
            .book
            .sheet(self.sheet)
            .is_none_or(|s| s.rules.is_empty())
        {
            return;
        }
        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let at = CellRef { row, col };
                if l.covered.contains_key(&at) {
                    continue;
                }
                let effect = self.book.effect(self.sheet, at);
                let Some(bar) = effect.and_then(|e| e.bar) else {
                    continue;
                };
                let (x, w) = (x + 2.0, (w - 5.0).max(0.0));
                let c = color(bar.color);
                let pale = c.blend(color(theme::SURFACE).opacity(0.65));
                let to_left = bar.axis.is_some_and(|a| bar.from < a);
                let (left, right) = if to_left { (pale, c) } else { (c, pale) };
                let b = l.abs(x + w * bar.from, y + 2.0, w * (bar.to - bar.from), h - 5.0);
                let shades = linear_gradient(
                    90.,
                    linear_color_stop(left, 0.),
                    linear_color_stop(right, 1.),
                );
                d.push(Draw::Quad(fill(b, shades), l.clip));
                if let Some(axis) = bar.axis {
                    let line = l.abs(x + w * axis, y, 1.0, h - 1.0);
                    rect_quad(d, line, color(theme::HEADER_TEXT), l.clip);
                }
            }
        }
    }

    /// Tints the visible cells that the find bar's text is in.
    fn found_cells(&self, l: &Pane, d: &mut Vec<Draw>) {
        let Some(finder) = self.find.as_ref().and_then(|f| f.finder.as_ref()) else {
            return;
        };
        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let at = CellRef { row, col };
                if self.book.matches(self.sheet, at, finder) {
                    rect_quad(d, l.abs(x, y, w - 1.0, h - 1.0), color(0xffe58a), l.clip);
                }
            }
        }
    }

    fn borders(&self, l: &Pane, d: &mut Vec<Draw>) {
        let clip = l.clip;
        let one = l.dots.line(1.0);
        let mut leaning = Vec::new();
        // One edge: from `at` along the row or column, on the grid line that
        // ends at `on`.
        let mut edge = |across: bool, at: f32, len: f32, on: f32, b: Option<Border>| {
            let Some(b) = b else { return };
            let c = color(b.color.unwrap_or(0x000000));
            let (pattern, thick) = border_pattern(b.line);
            let double = b.line == BorderLine::Double;
            let thick = if double {
                3.0 * one
            } else {
                l.dots.line(thick)
            };
            // Half of it past the grid line, which ends at `on`.
            let past = ((thick * l.dots.scale).round() - 1.0) / 2.0;
            let from = on - thick + past.floor() * l.dots.hair();
            let strips: &[(f32, f32)] = match double {
                true => &[(0.0, one), (2.0 * one, one)],
                false => &[(0.0, thick)],
            };
            for (start, dash) in dashes(pattern, len) {
                for (off, t) in strips {
                    let (a, o) = (at + start, from + off);
                    let q = if across {
                        l.abs(a, o, dash, *t)
                    } else {
                        l.abs(o, a, *t, dash)
                    };
                    rect_quad(d, q, c, clip);
                }
            }
        };
        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let at = CellRef { row, col };
                let effect = self.book.effect(self.sheet, at);
                let style = self.book.drawn_style(self.sheet, at);
                let b = with_look(&style, effect.as_deref()).borders;
                if w <= 0.0 || b == Default::default() {
                    continue;
                }
                let covered = l.covered.get(&at);
                if covered.is_none() && (b.diagonal.is_some() || style.turn != Turn::Level) {
                    let place = (x - one / 2.0, y - one / 2.0, w, h);
                    if let Some(line) = b.diagonal {
                        let c = line.border.color.unwrap_or_default();
                        let lines = crate::table_lines::across(line, place, one);
                        leaning.extend(lines.map(|line| (c, line)));
                    }
                    if let Some(lean) = crate::table_lines::lean(&style, h) {
                        leaning.extend(crate::table_lines::slanted(&b, place, lean, one));
                        continue;
                    }
                }
                // Inside a merged cell there are no lines.
                let m = match l.covered.get(&CellRef { row, col }) {
                    Some(&i) => l.merges[i].r,
                    None => Rect::cell(CellRef { row, col }),
                };
                edge(true, x - one, w + one, y, b.top.filter(|_| m.top == row));
                let bottom = b.bottom.filter(|_| m.bottom == row);
                edge(true, x - one, w + one, y + h, bottom);
                edge(false, y - one, h + one, x, b.left.filter(|_| m.left == col));
                let right = b.right.filter(|_| m.right == col);
                edge(false, y - one, h + one, x + w, right);
            }
        }
        for m in &l.merges {
            let at = m.r.top_left();
            let effect = self.book.effect(self.sheet, at);
            let style = self.book.drawn_style(self.sheet, at);
            if let Some(line) = with_look(&style, effect.as_deref()).borders.diagonal {
                let place = (m.area.x, m.area.y, m.area.w, m.area.h);
                let c = line.border.color.unwrap_or_default();
                let lines = crate::table_lines::across(line, place, one);
                leaning.extend(lines.map(|line| (c, line)));
            }
        }
        for (c, pieces) in leaning {
            crate::table_lines::put(d, &pieces, l.bounds.origin, color(c), clip);
        }
    }

    fn pending_texts(&self, l: &Pane, window: &Window, d: &mut Vec<Draw>) {
        let clip = l.clip;
        for p in self.pending.iter().filter(|p| p.sheet == self.sheet) {
            let Some(b) = l.cell_bounds(p.at) else {
                continue;
            };
            let inner = Bounds::new(
                b.origin,
                size(b.size.width - px(1.), b.size.height - px(1.)),
            );
            d.push(Draw::Quad(
                quad(
                    inner,
                    px(0.),
                    gpui::transparent_black(),
                    px(1.),
                    color(theme::PENDING_BORDER),
                    BorderStyle::Dashed,
                ),
                clip,
            ));
            if p.text.is_empty() {
                continue;
            }
            let style = self.book.cell_style(self.sheet, p.at);
            let f = self.cell_font(window, style).zoomed(self.zoom());
            let line = f.shape(window, &p.text, theme::PENDING_TEXT);
            let w = f32::from(b.size.width);
            let tw = f32::from(line.width);
            let pad = PAD * self.zoom();
            let x = if p.right && tw <= w - 2.0 * pad {
                w - pad - tw
            } else {
                pad
            };
            let line_h = row_height(f.full());
            let y = v_offset(style.v_align, f32::from(b.size.height), line_h);
            d.push(Draw::Line(
                Box::new(line),
                b.origin + point(px(x), px(y)),
                b.intersect(&clip),
                line_h,
            ));
        }
    }

    fn cell_texts(&self, l: &Pane, window: &Window, d: &mut Vec<Draw>) {
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        let pending: std::collections::HashSet<CellRef> = self
            .pending
            .iter()
            .filter(|p| p.sheet == self.sheet)
            .map(|p| p.at)
            .collect();
        let (first_col, last_col) = (l.cols[0].0, l.cols[l.cols.len() - 1].0);
        let editing = match self.edit.as_ref().map(|e| e.target) {
            Some(Target::Cell(at)) => Some(at),
            _ => None,
        };
        // A text runs over neither of these.
        let taken = |at: &CellRef| pending.contains(at) || l.covered.contains_key(at);
        for m in &l.merges {
            let at = m.r.top_left();
            let filled = self.book.has_value(self.sheet, at);
            if filled && editing != Some(at) && !pending.contains(&at) {
                self.cell_text(l, window, d, at, m.area, None);
            }
        }
        // Cells that arrays fill, some way to the left of the view included.
        let filled = self.book.filled_in(
            self.sheet,
            Rect {
                top: l.rows[0].0,
                left: first_col.saturating_sub(50),
                bottom: l.rows[l.rows.len() - 1].0,
                right: last_col,
            },
        );
        for &(row, y, h) in &l.rows {
            // A text to the left of the view may run into it.
            let before = s
                .cells
                .range(
                    CellRef { row, col: 0 }..CellRef {
                        row,
                        col: first_col,
                    },
                )
                .rev()
                .find(|(_, c)| has_content(c));
            let mut list: Vec<u32> = before
                .into_iter()
                .chain(s.cells.range(
                    CellRef {
                        row,
                        col: first_col,
                    }..=CellRef { row, col: last_col },
                ))
                .filter(|(_, c)| has_content(c))
                .map(|(p, _)| p.col)
                .collect();
            let first = filled.partition_point(|p| p.row < row);
            let filled = filled[first..].iter().take_while(|p| p.row == row);
            let own = list.len();
            list.extend(filled.map(|p| p.col));
            if list.len() > own {
                list.sort_unstable();
            }
            for (i, &col) in list.iter().enumerate() {
                let at = CellRef { row, col };
                if editing == Some(at) || taken(&at) {
                    continue;
                }
                let w = self.col_w(col);
                if w <= 0.0 {
                    continue;
                }
                let x = match l.col(col) {
                    Some((x, _)) => x,
                    None => l.cols[0].1 - (col..first_col).map(|c| self.col_w(c)).sum::<f32>(),
                };
                if col < first_col && self.book.merge_at(self.sheet, at).is_some() {
                    continue;
                }
                let around = Around {
                    before: i.checked_sub(1).map_or(0, |p| list[p] + 1),
                    after: list.get(i + 1).copied().unwrap_or(u32::MAX),
                    last_col,
                    taken: &taken,
                };
                self.cell_text(l, window, d, at, Area { x, y, w, h }, Some(around));
            }
        }
    }

    /// Draws the text of one cell in `area`. With `around` it may run over
    /// the empty cells beside it.
    fn cell_text(
        &self,
        l: &Pane,
        window: &Window,
        d: &mut Vec<Draw>,
        at: CellRef,
        area: Area,
        around: Option<Around<'_>>,
    ) {
        let clip = l.clip;
        let CellRef { row, col } = at;
        let Area { x, y, w, h } = area;
        let effect = self.book.effect(self.sheet, at);
        let effect = effect.as_deref();
        let shown = match self.book.formula_shown(self.sheet, at) {
            Some(formula) => crate::format::Shown {
                text: Some(formula),
                align: Align::Left,
                color: None,
                general: None,
                gap: None,
            },
            None => self.book.shown_with(self.sheet, at, effect),
        };
        let style = self.book.drawn_style(self.sheet, at);
        let mut style = with_look(&style, effect);
        if let Some(name) = self.font_tried(at) {
            style.to_mut().font_name = Some(name.to_owned());
        }
        let style = &*style;
        let text_color = style.font_color.or(shown.color).unwrap_or(theme::TEXT);
        let zoom = self.zoom();
        let pad = PAD * zoom;
        let cf = self.cell_font(window, style).zoomed(zoom);
        let align = match style.h_align {
            HAlign::General => shown.align,
            HAlign::Left | HAlign::Justify => Align::Left,
            HAlign::Center => Align::Center,
            HAlign::Right => Align::Right,
        };
        // An indent keeps its side free, like a wider margin.
        let indent = (indent_px(style) + self.box_room(at)) * zoom;
        let w = w - indent;
        let x = match align {
            Align::Right => x,
            _ => x + indent,
        };
        let mut icon_w = 0.0;
        if let Some(e) = effect {
            if let Some(icon) = &e.icon {
                let side = (cf.size * 0.95).min(h - 2.0).max(1.0);
                let ix = match align {
                    Align::Center if e.hide_value => x + (w - side) / 2.0,
                    Align::Right if e.hide_value => x + w - side - pad,
                    _ => x + pad,
                };
                let iy = y + v_offset(style.v_align, h - 2.0, side) + 0.5;
                crate::icons::draw(d, icon, l.abs(ix, iy, side, side), clip);
                icon_w = side + 2.0;
            }
            if e.hide_value {
                return;
            }
        }
        let text = shown.text.as_deref().unwrap_or("#");
        if let Some(turned) = self.turned_text(text, style, zoom)
            && let Some(painter) = &self.drawings.painter
        {
            let area = ed_render::Rect::new(0.0, 0.0, w, h);
            let color = ed_render::Color(text_color << 8 | 0xff);
            let given = (style.h_align != HAlign::General).then_some(align);
            let items = turned.draw(area, pad, given, style.v_align, color, style);
            let clip = match turned.slanted() {
                true => l.abs(0.0, y, l.width(), h).intersect(&clip),
                false => l.abs(x, y, w, h).intersect(&clip),
            };
            let list = ed_render::DisplayList { items };
            let origin = l.abs(x, y, w, h).origin;
            d.push(Draw::List(list.into(), painter.clone(), origin, clip));
            return;
        }
        // Lines under a text for sums reach to the end of the cell.
        let whole = cf
            .special_underline()
            .filter(|k| whole_width(*k, shown.align == Align::Right, style.h_align))
            .map(|_| {
                let left = f32::from(l.bounds.origin.x) + x;
                (left + pad, left + w - pad)
            });
        let (ink, one) = (color(text_color), l.dots.line(1.0));
        let wrapped = self.wrapped_text(at, style, w + indent, zoom);
        let formulas = self.screen().is_some_and(|s| s.formulas);
        if let Some((text, width)) = wrapped.filter(|_| !formulas) {
            let lines = cf.wrap(window, &text, width, text_color);
            let line_h = cf.line_h();
            let text_h = lines.len() as f32 * line_h + 2.0;
            let top = y + v_offset(style.v_align, h, text_h) + 1.0;
            let cell_clip = l.abs(x, y, w, h).intersect(&clip);
            for (i, line) in lines.into_iter().enumerate() {
                let room = width - f32::from(line.width);
                let tx = x
                    + pad
                    + match align {
                        Align::Left => 0.0,
                        Align::Center => room / 2.0,
                        Align::Right => room,
                    };
                let at = l.bounds.origin + point(px(tx), px(top + i as f32 * line_h));
                put_text(d, &cf, line, ink, at, line_h, whole, one, cell_clip);
            }
            return;
        }
        let avail = w - 2.0 * pad - icon_w;
        let mut cf = cf;
        if style.shrink
            && let Some(text) = &shown.text
        {
            let wide = f32::from(cf.shape(window, text, text_color).width);
            if wide > avail && avail > 0.0 {
                cf.size = (cf.size * avail / wide * 0.995).max(1.0);
            }
        }
        let shape_it = |t: &str| cf.shape(window, t, text_color);
        let hash_w = cf.size * 0.5113;
        let hashes = || "#".repeat(((avail / hash_w).floor() as usize).max(1));
        let is_number = shown.align == Align::Right;
        let mut line = shape_it(&shown.text.clone().unwrap_or_else(hashes));
        // Our digits are a little wider than those of Excel: a number may use
        // most of the margins before it is too wide.
        let room = avail + NUMBER_MARGIN * pad;
        if is_number && f32::from(line.width) > room {
            let mut fitted = None;
            if let Some(v) = shown.general {
                let per_char = f32::from(line.width) / line.text.len().max(1) as f32;
                let mut n = ((room / per_char.max(1.0)).ceil() as usize).min(11);
                while n > 0 {
                    if let Some(t) = general_number(v, n) {
                        let shaped = shape_it(&t);
                        if f32::from(shaped.width) <= room {
                            fitted = Some(shaped);
                            break;
                        }
                    }
                    n -= 1;
                }
            }
            line = fitted.unwrap_or_else(|| shape_it(&hashes()));
        }
        let tw = f32::from(line.width);
        // A currency sign stands at the side, away from its number.
        if let (Some(at), Some(text)) = (shown.gap, &shown.text)
            && line.text.as_ref() == text.as_str()
            && at > 0
        {
            let (sign, number) = text.split_at(at);
            let number = shape_it(number);
            let line_h = row_height(cf.full());
            let top = y + v_offset(style.v_align, h, line_h);
            let right = x + w - pad - f32::from(number.width);
            for (line, tx) in [(shape_it(sign), x + pad + icon_w), (number, right)] {
                let at = l.bounds.origin + point(px(tx), px(top));
                let clip = l.abs(x, y, w, h).intersect(&clip);
                put_text(d, &cf, line, ink, at, line_h, whole, one, clip);
            }
            return;
        }
        let tx = match align {
            _ if shown.gap.is_some() => x + w - pad - tw,
            Align::Left => x + pad + icon_w,
            Align::Right if is_number => (x + w - pad - tw).max(x + pad / 3.0),
            Align::Right => x + w - pad - tw,
            Align::Center => x + (w - tw) / 2.0,
        };
        // Text runs over the empty cells beside it.
        let (mut from, mut to) = (x, x + w);
        if let Some(around) = around.filter(|_| !is_number && tw > avail) {
            let free = |c: u32| !(around.taken)(&CellRef { row, col: c });
            let last_col = around.last_col;
            // Hide the grid line the text crosses.
            let mut open = |left_of: u32, line_x: f32| {
                let style = self
                    .book
                    .drawn_style(self.sheet, CellRef { row, col: left_of });
                if style.fill_color.is_none() && style.borders.right.is_none() {
                    rect_quad(
                        d,
                        l.abs(line_x - 1.0, y, 1.0, h - 1.0),
                        color(theme::SURFACE),
                        clip,
                    );
                }
            };
            let stop = around.after;
            let mut next = col + 1;
            while tx + tw + pad > to && next < stop && next <= last_col && free(next) {
                open(next - 1, to);
                to += self.col_w(next);
                next += 1;
            }
            if next > last_col && next < stop {
                to = to.max(tx + tw + pad);
            }
            let stop = around.before;
            let mut prev = col;
            while tx - pad < from && prev > stop && free(prev - 1) {
                open(prev - 1, from);
                prev -= 1;
                from -= self.col_w(prev);
            }
        }
        let line_h = row_height(cf.full());
        let top = y + v_offset(style.v_align, h, line_h);
        let at = l.bounds.origin + point(px(tx), px(top));
        let clip = l.abs(from, y, to - from, h).intersect(&clip);
        put_text(d, &cf, line, ink, at, line_h, whole, one, clip);
    }

    fn headers(&self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        if l.header_h == 0.0 {
            return;
        }
        let all = l.bounds;
        let sel = self.rect();
        let col_groups = lines(&self.rects(), Axis::Cols);
        let row_groups = lines(&self.rects(), Axis::Rows);
        let hair = l.dots.hair();
        let within = |groups: &[(u32, u32)], i: u32| {
            let after = groups.partition_point(|g| g.0 <= i);
            after > 0 && groups[after - 1].1 >= i
        };
        let cols_on = |col| within(&col_groups, col);
        let rows_on = |row| within(&row_groups, row);
        let hidden_mark = color(theme::MUTED);
        let header_font = font(UI_FONT);
        // Smaller with small cells, so that no number is cut off.
        let header_size = HEADER_SIZE * self.zoom().min(1.0);
        // Column headers: letters, or the names of a table whose header
        // scrolled away.
        let names = self.table_header_gone(l);
        rect_quad(
            d,
            l.abs(0.0, 0.0, l.width(), l.header_h),
            color(theme::RIBBON),
            all,
        );
        // The part of the headings beside a part of the window.
        let beside = |i: usize, axis: Axis| {
            if l.papers.is_some() {
                // The first line can be half under the other headings.
                return match axis {
                    Axis::Cols => l.abs(l.header_w, 0.0, l.width(), l.header_h),
                    Axis::Rows => l.abs(0.0, l.header_h, l.header_w, l.height()),
                };
            }
            if l.bar == (0.0, 0.0) {
                return all;
            }
            match axis {
                Axis::Cols if i < l.fixed.0 => l.abs(0.0, 0.0, l.split.0, l.header_h),
                Axis::Cols => {
                    let from = l.split.0 + l.bar.0;
                    l.abs(from, 0.0, l.width() - from, l.header_h)
                }
                Axis::Rows if i < l.fixed.1 => l.abs(0.0, 0.0, l.header_w, l.split.1),
                Axis::Rows => {
                    let from = l.split.1 + l.bar.1;
                    l.abs(0.0, from, l.header_w, l.height() - from)
                }
            }
        };
        for (i, &(col, x, w)) in l.cols.iter().enumerate() {
            let on = cols_on(col);
            let all = beside(i, Axis::Cols);
            let b = l.abs(x, 0.0, w, l.header_h);
            if on {
                let shade = if sel.full_cols() {
                    0xa9d8b8
                } else {
                    theme::HEADER_ACTIVE
                };
                rect_quad(d, b, color(shade), all);
                rect_quad(
                    d,
                    l.abs(x, l.header_h - 2.0, w, 2.0),
                    color(theme::EXCEL),
                    all,
                );
            }
            rect_quad(
                d,
                l.abs(x + w - hair, 0.0, hair, l.header_h),
                color(theme::BORDER),
                all,
            );
            let tc = if on { theme::EXCEL } else { theme::HEADER_TEXT };
            let name = names
                .and_then(|t| t.column_at(col))
                .map_or_else(|| self.line_name(Axis::Cols, col), |c| c.name.clone());
            let line = shape(window, &name, header_font.clone(), header_size, color(tc));
            let tx = x + ((w - f32::from(line.width)) / 2.0).max(PAD.min(1.0));
            d.push(Draw::Text(
                Box::new(line),
                l.bounds.origin + point(px(tx), px(l.gutter.1 + 1.0)),
                b.intersect(&all),
            ));
        }
        for (i, &(col, x, _)) in l.cols.iter().enumerate() {
            let next = i.checked_sub(1).map_or(l.first.0, |p| l.cols[p].0 + 1);
            // Hidden columns leave a mark; scrolled away ones do not.
            if col > next && (i != l.fixed.0 || l.from.0 < col) {
                rect_quad(d, l.abs(x - 2.0, 0.0, 3.0, l.header_h), hidden_mark, all);
            }
        }
        rect_quad(
            d,
            l.abs(0.0, l.header_h - hair, l.width(), hair),
            color(theme::BORDER),
            all,
        );
        // Row headers.
        rect_quad(
            d,
            l.abs(0.0, l.header_h, l.header_w, l.height()),
            color(theme::RIBBON),
            all,
        );
        for (i, &(row, y, h)) in l.rows.iter().enumerate() {
            let on = rows_on(row);
            let all = beside(i, Axis::Rows);
            let b = l.abs(0.0, y, l.header_w, h);
            if on {
                let shade = if sel.full_rows() {
                    0xa9d8b8
                } else {
                    theme::HEADER_ACTIVE
                };
                rect_quad(d, b, color(shade), all);
                rect_quad(
                    d,
                    l.abs(l.header_w - 2.0, y, 2.0, h),
                    color(theme::EXCEL),
                    all,
                );
            }
            rect_quad(
                d,
                l.abs(0.0, y + h - hair, l.header_w, hair),
                color(theme::BORDER),
                all,
            );
            let tc = if on { theme::EXCEL } else { theme::HEADER_TEXT };
            let line = shape(
                window,
                &self.line_name(Axis::Rows, row),
                header_font.clone(),
                header_size,
                color(tc),
            );
            let tx = (l.header_w + l.gutter.0 - f32::from(line.width)) / 2.0;
            d.push(Draw::Text(
                Box::new(line),
                l.bounds.origin
                    + point(
                        px(tx),
                        px(y + (h - ROW_H) / if h < ROW_H { 2.0 } else { 1.0 }),
                    ),
                b.intersect(&all),
            ));
        }
        for (i, &(row, y, _)) in l.rows.iter().enumerate() {
            let next = i.checked_sub(1).map_or(l.first.1, |p| l.rows[p].0 + 1);
            if row > next && (i != l.fixed.1 || l.from.1 < row) {
                rect_quad(d, l.abs(0.0, y - 2.0, l.header_w, 3.0), hidden_mark, all);
            }
        }
        rect_quad(
            d,
            l.abs(l.header_w - hair, 0.0, hair, l.height()),
            color(theme::BORDER),
            all,
        );
        // Corner: a small triangle stand-in, as Excel's select-all button.
        rect_quad(
            d,
            l.abs(l.header_w - 10.0, l.header_h - 10.0, 6.0, 6.0),
            color(0xbdbdbd),
            all,
        );
    }

    fn cell_editor(&mut self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let Some(e) = &self.edit else { return };
        let Target::Cell(at) = e.target else { return };
        let Some(cb) = self.shown_bounds(l, at) else {
            return;
        };
        let style = self.book.cell_style(self.sheet, at);
        let zoom = self.zoom();
        let f = self.cell_font(window, style).zoomed(zoom);
        let line_h = row_height(f.full());
        let top = v_offset(style.v_align, f32::from(cb.size.height), line_h);
        let probe = f.shape(window, &e.line.text, theme::TEXT);
        let clip = l.cells_clip();
        let width = (f32::from(probe.width) + 2.0 * PAD * zoom + 6.0)
            .max(f32::from(cb.size.width))
            .min(f32::from(clip.right() - cb.left()));
        let b = Bounds::new(cb.origin, size(px(width), cb.size.height));
        rect_quad(d, b, color(theme::SURFACE), clip);
        let border = Bounds::new(
            b.origin - point(px(1.), px(1.)),
            b.size + size(px(1.), px(1.)),
        );
        d.push(Draw::Quad(
            quad(
                border,
                px(0.),
                gpui::transparent_black(),
                px(2.),
                color(theme::EXCEL),
                BorderStyle::Solid,
            ),
            clip,
        ));
        let caret = !e.in_bar;
        let inner = b.intersect(&clip);
        let line = e.line.clone();
        let (shaped, o) = edit_draws(
            d,
            window,
            &line,
            f.font,
            f.size,
            b.origin + point(px(PAD * zoom), px(top)),
            inner,
            line_h,
            caret,
        );
        if caret {
            self.caret_line = Some((shaped, o));
        }
    }

    fn bar_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        let mut d = Vec::new();
        rect_quad(&mut d, bounds, color(theme::SURFACE), bounds);
        let origin = bounds.origin + point(px(6.), (bounds.size.height - px(ROW_H)) / 2.0);
        let clip = bounds;
        let f = font(CELL_FONT);
        match &self.edit {
            Some(e) if matches!(e.target, Target::Cell(_)) => {
                let caret = e.in_bar;
                let line = e.line.clone();
                let (shaped, o) =
                    edit_draws(&mut d, window, &line, f, 14.0, origin, clip, ROW_H, caret);
                if caret {
                    self.caret_line = Some((shaped.clone(), o));
                }
                self.bar_line = Some((shaped, o));
            }
            _ => {
                let mut text = self.book.shown_text(self.sheet, self.sel.active);
                let mut ink = theme::TEXT;
                // A cell that an array fills shows the array's formula.
                if text.is_empty()
                    && let Some((from, _)) = self.book.array_at(self.sheet, self.sel.active)
                {
                    text = self.book.shown_text(self.sheet, from);
                    ink = theme::MUTED;
                }
                let shaped = shape(window, &text, f, 14.0, color(ink));
                d.push(Draw::Text(Box::new(shaped.clone()), origin, clip));
                self.bar_line = Some((shaped, origin));
            }
        }
        d
    }

    fn tab_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        let mut d = Vec::new();
        let Some(e) = &self.edit else { return d };
        if !matches!(e.target, Target::SheetName(_)) {
            return d;
        }
        rect_quad(&mut d, bounds, color(theme::SURFACE), bounds);
        d.push(Draw::Quad(
            quad(
                bounds,
                px(0.),
                gpui::transparent_black(),
                px(1.),
                color(theme::EXCEL),
                BorderStyle::Solid,
            ),
            bounds,
        ));
        let line = e.line.clone();
        let origin = bounds.origin + point(px(4.), (bounds.size.height - px(ROW_H)) / 2.0);
        let (shaped, o) = edit_draws(
            &mut d,
            window,
            &line,
            font(UI_FONT),
            13.0,
            origin,
            bounds,
            ROW_H,
            true,
        );
        self.caret_line = Some((shaped, o));
        d
    }
}

fn paint_draws(draws: &[Draw], window: &mut Window, cx: &mut App) {
    for draw in draws {
        match draw {
            Draw::Quad(q, clip) => window
                .with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    w.paint_quad(q.clone())
                }),
            Draw::Path(path, c, clip) => window
                .with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    w.paint_path(path.clone(), *c)
                }),
            Draw::List(list, painter, origin, clip) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    painter.borrow_mut().paint(list, *origin, w, cx);
                })
            }
            Draw::Spark(list, painter, origin, clip) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    painter.borrow_mut().paint(list, *origin, w, cx);
                })
            }
            Draw::Shape(list, painter, media, origin, clip) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    painter.borrow_mut().paint_with(list, media, *origin, w, cx);
                })
            }
            Draw::Picture(image, b, clip) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    let _ = w.paint_image(*b, *b, Corners::default(), image.clone(), 0, false);
                })
            }
            Draw::Text(line, origin, clip) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    let _ = line.paint(*origin, px(ROW_H), TextAlign::Left, None, w, cx);
                })
            }
            Draw::Line(line, origin, clip, line_h) => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |w| {
                    let _ = line.paint(*origin, px(*line_h), TextAlign::Left, None, w, cx);
                })
            }
        }
    }
}

fn full_size(window: &mut Window, cx: &mut App) -> LayoutId {
    let mut style = Style::default();
    style.size.width = relative(1.).into();
    style.size.height = relative(1.).into();
    window.request_layout(style, [], cx)
}

macro_rules! element_boilerplate {
    () => {
        type RequestLayoutState = ();
        type PrepaintState = (Vec<Draw>, Hitbox);

        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, ()) {
            (full_size(window, cx), ())
        }
    };
}

/// The cells, headers and in-cell editor.
pub(crate) struct GridElement {
    pub view: Entity<SheetView>,
    /// Column borders in the header, where the pointer resizes.
    pub borders: Vec<Hitbox>,
    /// Row borders in the header.
    pub row_borders: Vec<Hitbox>,
    pub buttons: Vec<(Button, Hitbox)>,
    /// Objects, then the handles of the selected ones.
    pub drawings: Vec<(CursorStyle, Hitbox)>,
    /// Ends of pages in Page Break Preview.
    pub page_edges: Vec<(PageEdge, Hitbox)>,
    /// The bars that divide the window.
    pub bars: Vec<(CursorStyle, Hitbox)>,
}

impl Element for GridElement {
    element_boilerplate!();

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Vec<Draw>, Hitbox) {
        let draws = self.view.update(cx, |v, cx| {
            v.load_pictures(cx);
            v.load_background(cx);
            v.frame(bounds, window)
        });
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let borders = self.view.read(cx).layout.as_ref().map_or(Vec::new(), |l| {
            l.ends_of_cols()
                .map(|&(_, x, w)| l.abs(x + w - 3.0, 0.0, 6.0, l.header_h))
                .collect()
        });
        let row_borders = self.view.read(cx).layout.as_ref().map_or(Vec::new(), |l| {
            l.ends_of_rows()
                .map(|&(_, y, h)| l.abs(0.0, y + h - 2.0, l.header_w, 4.0))
                .collect()
        });
        let mut boxes = |list: Vec<Bounds<Pixels>>| {
            list.into_iter()
                .map(|b| window.insert_hitbox(b, HitboxBehavior::Normal))
                .collect()
        };
        let buttons = self.view.read(cx).buttons.clone();
        let (kinds, places): (Vec<_>, Vec<_>) = buttons.into_iter().unzip();
        let places: Vec<Hitbox> = boxes(places);
        self.buttons = kinds.into_iter().zip(places).collect();
        self.borders = boxes(borders);
        let drawings = self.view.read(cx).drawing_grips();
        let (edges, places): (Vec<_>, Vec<_>) = drawings.into_iter().unzip();
        self.drawings = edges.into_iter().zip(boxes(places)).collect();
        self.row_borders = boxes(row_borders);
        let bars = self.view.read(cx).layout.as_ref().map(|l| l.bar_bounds());
        let (across, down) = bars.unwrap_or_default();
        let cross = across.zip(down).map(|(a, b)| a.intersect(&b));
        for (bar, across, down) in [
            (across, true, false),
            (down, false, true),
            (cross, true, true),
        ] {
            let style = crate::split::cursor(across, down);
            let place = boxes(bar.into_iter().collect());
            self.bars.extend(place.into_iter().map(|b| (style, b)));
        }
        let ends = self.view.read(cx).page_edges();
        let (edges, places): (Vec<_>, Vec<_>) = ends.into_iter().unzip();
        self.page_edges = edges.into_iter().zip(boxes(places)).collect();
        (draws, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (draws, hitbox): &mut (Vec<Draw>, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        // A sheet that is only proposed can be looked at and scrolled.
        if self.view.read(cx).is_viewing_proposed() {
            paint_draws(draws, window, cx);
            let (view, hb) = (self.view.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                    let delta = e.delta.pixel_delta(px(ROW_H));
                    view.update(cx, |v, cx| {
                        v.scroll_proposed(e.position, delta, e.modifiers.shift, cx)
                    });
                }
            });
            return;
        }
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        if matches!(self.view.read(cx).drag, Drag::Resize { .. }) {
            window.set_cursor_style(CursorStyle::ResizeLeftRight, hitbox);
        }
        if matches!(self.view.read(cx).drag, Drag::ResizeRow { .. }) {
            window.set_cursor_style(CursorStyle::ResizeUpDown, hitbox);
        }
        for b in &self.row_borders {
            window.set_cursor_style(CursorStyle::ResizeUpDown, b);
        }
        for b in &self.borders {
            window.set_cursor_style(CursorStyle::ResizeLeftRight, b);
        }
        if matches!(self.view.read(cx).drag, Drag::Fill(_)) {
            window.set_cursor_style(CursorStyle::Crosshair, hitbox);
        }
        let v = self.view.read(cx);
        if v.hovered
            .is_some_and(|at| v.book.link_at(v.sheet, at).is_some())
        {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        for (style, b) in &self.drawings {
            window.set_cursor_style(*style, b);
        }
        for (edge, b) in &self.page_edges {
            window.set_cursor_style(edge.cursor(), b);
        }
        for (style, b) in &self.bars {
            window.set_cursor_style(*style, b);
        }
        if let Drag::Split { across, down, .. } = v.drag {
            window.set_cursor_style(crate::split::cursor(across, down), hitbox);
        }
        for (button, b) in &self.buttons {
            let style = match button {
                Button::Fill => CursorStyle::Crosshair,
                Button::Table(_) => CursorStyle::ResizeUpLeftDownRight,
                Button::Filter(_)
                | Button::List
                | Button::Trace(_)
                | Button::Pivot(_)
                | Button::Group { .. }
                | Button::Level { .. } => CursorStyle::PointingHand,
            };
            window.set_cursor_style(style, b);
        }
        paint_draws(draws, window, cx);

        let view = self.view.clone();
        let hb = hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                view.update(cx, |v, cx| v.mouse_down(e, window, cx));
            }
        });
        let view = self.view.clone();
        let hb = hitbox.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if view.read(cx).drag != Drag::None {
                let pressed = e.pressed_button == Some(MouseButton::Left);
                view.update(cx, |v, cx| {
                    v.set_keys(e.modifiers);
                    v.mouse_move(e.position, pressed, cx);
                });
            } else {
                let on = hb.is_hovered(window).then_some(e.position);
                view.update(cx, |v, cx| v.hover(on, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && view.read(cx).drag != Drag::None {
                view.update(cx, |v, cx| {
                    v.set_keys(e.modifiers);
                    v.mouse_up(e.modifiers.control, cx);
                });
            }
        });
        let view = self.view.clone();
        let hb = hitbox.clone();
        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                let delta = e.delta.pixel_delta(px(ROW_H));
                view.update(cx, |v, cx| match e.modifiers.control {
                    true if delta.y == px(0.) => {}
                    true => v.zoom_wheel(delta.y > px(0.), e.position, window, cx),
                    false if v.has_moved_cells() => {
                        v.scroll_proposed(e.position, delta, e.modifiers.shift, cx)
                    }
                    false => v.scroll_at(e.position, delta, e.modifiers.shift, cx),
                });
            }
        });
    }
}

/// The text of the formula bar.
pub(crate) struct BarElement {
    pub view: Entity<SheetView>,
}

impl Element for BarElement {
    element_boilerplate!();

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Vec<Draw>, Hitbox) {
        let draws = self.view.update(cx, |v, _| v.bar_frame(bounds, window));
        (draws, window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        (draws, hitbox): &mut (Vec<Draw>, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        paint_draws(draws, window, cx);
        let view = self.view.clone();
        let hb = hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && e.button == MouseButton::Left
                && hb.is_hovered(window)
            {
                view.update(cx, |v, cx| v.bar_mouse_down(e.position, window, cx));
            }
        });
    }
}

/// A sheet tab's name being edited.
pub(crate) struct TabEditElement {
    pub view: Entity<SheetView>,
}

impl Element for TabEditElement {
    element_boilerplate!();

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Vec<Draw>, Hitbox) {
        let draws = self.view.update(cx, |v, _| v.tab_frame(bounds, window));
        (draws, window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        (draws, hitbox): &mut (Vec<Draw>, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        paint_draws(draws, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_as_high_as_in_excel() {
        // Pixels at 100 % that Excel gives rows of Calibri.
        for (points, pixels) in [
            (11.0, 20.0),
            (14.0, 25.0),
            (16.0, 28.0),
            (18.0, 31.0),
            (20.0, 35.0),
        ] {
            assert_eq!(row_height(points_px(points)), pixels, "{points}");
        }
        assert_eq!(row_height(points_px(5000.0)), MAX_ROW_H);
    }

    #[test]
    fn dashes_cover_a_line_and_stop_at_its_end() {
        assert_eq!(dashes(&[], 50.0), [(0.0, 50.0)]);
        assert_eq!(dashes(&[4.0, 2.0], 11.0), [(0.0, 4.0), (6.0, 4.0)]);
        assert_eq!(
            dashes(&[4.0, 2.0], 14.0),
            [(0.0, 4.0), (6.0, 4.0), (12.0, 2.0)]
        );
    }

    #[test]
    fn text_sits_where_the_alignment_says() {
        assert_eq!(v_offset(VAlign::Top, 60.0, 20.0), 0.0);
        assert_eq!(v_offset(VAlign::Center, 60.0, 20.0), 20.0);
        assert_eq!(v_offset(VAlign::Bottom, 60.0, 20.0), 40.0);
        assert_eq!(v_offset(VAlign::Bottom, 20.0, 60.0), 0.0);
    }

    #[test]
    fn rows_of_different_heights_are_hit_where_they_are() {
        let l = Layout {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.))),
            header_w: 32.0,
            cols: vec![(0, 32.0, 64.0)],
            rows: vec![(4, 22.0, 20.0), (5, 42.0, 50.0), (6, 92.0, 20.0)],
            full_rows: 2,
            ..Default::default()
        };
        assert_eq!(l.row_at(41.0), 4);
        assert_eq!(l.row_at(42.0), 5);
        assert_eq!(l.row_at(91.0), 5);
        assert_eq!(l.row_at(99.0), 6);
        let b = l.cell_bounds(CellRef { row: 5, col: 0 }).unwrap();
        assert_eq!(b.size.height, px(50.));
    }
}
