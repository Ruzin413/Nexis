//! Painting: the grid, the formula bar text and a sheet tab being renamed.
//! Prepaint builds a list of quads and shaped lines from the view's state;
//! paint draws it and registers mouse and input handlers.

use std::collections::{HashMap, HashSet};

use ed_model::sheet::{Border, BorderLine, CellRef, CellValue, HAlign, Style as CellStyle, VAlign};
use ed_model::sheet_ops::MAX_ROWS;
use gpui::{
    App, BorderStyle, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, Font, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, Point, ScrollEvent, ShapedLine, SharedString, StrikethroughStyle, Style,
    TextAlign, TextRun, UnderlineStyle, Window, fill, font, point, px, quad, relative, rgb, rgba,
    size,
};

use crate::edit::LineEdit;
use crate::format::{Align, general_number};
use crate::nav::{Rect, has_content};
use crate::view::{Drag, HEADER_H, ROW_H, SheetView, Target, theme};

const CELL_FONT: &str = "Calibri";
/// Drawn in place of a font that is not installed; the app bundles it.
const FALLBACK_FONT: &str = "Carlito";
/// Excel's tallest row, 409.5 points.
const MAX_ROW_H: f32 = 546.0;
const UI_FONT: &str = "Segoe UI";
const HEADER_SIZE: f32 = 12.0;
const PAD: f32 = 3.0;

/// Where the visible rows and columns are, from the last frame.
#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub bounds: Bounds<Pixels>,
    pub header_w: f32,
    /// Column, x from the left of the element, width.
    pub cols: Vec<(u32, f32, f32)>,
    /// Row, y from the top of the element, height.
    pub rows: Vec<(u32, f32, f32)>,
    /// Rows that fit completely.
    pub full_rows: u32,
}

impl Layout {
    fn width(&self) -> f32 {
        f32::from(self.bounds.size.width)
    }

    fn height(&self) -> f32 {
        f32::from(self.bounds.size.height)
    }

    pub fn cells_width(&self) -> f32 {
        self.width() - self.header_w
    }

    pub fn col_at(&self, x: f32) -> u32 {
        for &(col, cx, w) in &self.cols {
            if x < cx + w {
                return col;
            }
        }
        self.cols.last().map_or(0, |c| c.0)
    }

    pub fn row_at(&self, y: f32) -> u32 {
        self.rows
            .iter()
            .find(|r| y < r.1 + r.2)
            .or(self.rows.last())
            .map_or(0, |r| r.0)
    }

    pub fn last_full_row(&self) -> u32 {
        let first = self.rows.first().map_or(0, |r| r.0);
        first + self.full_rows.saturating_sub(1)
    }

    pub fn last_full_col(&self) -> u32 {
        self.cols
            .iter()
            .rev()
            .find(|c| c.1 + c.2 <= self.width())
            .map(|c| c.0)
            .or_else(|| self.cols.first().map(|c| c.0))
            .unwrap_or(0)
    }

    fn col(&self, col: u32) -> Option<(f32, f32)> {
        let first = self.cols.first()?.0;
        let c = self.cols.get(col.checked_sub(first)? as usize)?;
        Some((c.1, c.2))
    }

    fn row(&self, row: u32) -> Option<(f32, f32)> {
        let first = self.rows.first()?.0;
        let r = self.rows.get(row.checked_sub(first)? as usize)?;
        Some((r.1, r.2))
    }

    /// A visible cell's bounds in window coordinates.
    pub fn cell_bounds(&self, at: CellRef) -> Option<Bounds<Pixels>> {
        let (x, w) = self.col(at.col)?;
        let (y, h) = self.row(at.row)?;
        Some(self.abs(x, y, w, h))
    }

    fn abs(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(
            self.bounds.origin + point(px(x), px(y)),
            size(px(w.max(0.0)), px(h.max(0.0))),
        )
    }

    /// A rectangle's bounds, running past the edges where it continues off
    /// screen, or `None` when none of it is visible.
    fn rect_bounds(&self, r: Rect) -> Option<Bounds<Pixels>> {
        let (first_col, last_col) = (self.cols.first()?.0, self.cols.last()?.0);
        let (first_row, last_row) = (self.rows.first()?.0, self.rows.last()?.0);
        if r.left > last_col || r.right < first_col || r.top > last_row || r.bottom < first_row {
            return None;
        }
        let far = 10_000.0;
        let x0 = self.col(r.left).map_or(self.header_w - far, |c| c.0);
        let x1 = self.col(r.right).map_or(self.width() + far, |c| c.0 + c.1);
        let y0 = self.row(r.top).map_or(HEADER_H - far, |r| r.0);
        let y1 = self
            .row(r.bottom)
            .map_or(self.height() + far, |r| r.0 + r.1);
        Some(self.abs(x0, y0, x1 - x0, y1 - y0))
    }

    fn cells_clip(&self) -> Bounds<Pixels> {
        self.abs(
            self.header_w,
            HEADER_H,
            self.cells_width(),
            self.height() - HEADER_H,
        )
    }
}

pub(crate) enum Draw {
    Quad(PaintQuad, Bounds<Pixels>),
    Text(Box<ShapedLine>, Point<Pixels>, Bounds<Pixels>),
    /// A line of a cell's text with its line height.
    Line(Box<ShapedLine>, Point<Pixels>, Bounds<Pixels>, f32),
}

/// A cell's text style, ready to shape.
#[derive(Clone)]
pub(crate) struct CellFont {
    font: Font,
    /// Pixels.
    size: f32,
    underline: bool,
    strike: bool,
}

impl CellFont {
    fn runs(&self, len: usize, c: Hsla) -> [TextRun; 1] {
        [TextRun {
            len,
            font: self.font.clone(),
            color: c,
            background_color: None,
            underline: self.underline.then(|| UnderlineStyle {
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
        line_height(self.size)
    }
}

/// Points to pixels at 96 per inch.
fn points_px(points: f64) -> f32 {
    (points.clamp(1.0, 409.0) * 96.0 / 72.0) as f32
}

/// The height Excel gives a row of Calibri at this size in pixels, 20 at 11
/// points. Lines of a wrapped text are 2 pixels closer.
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

/// On and off lengths of a border's dashes, and its thickness.
fn border_pattern(line: BorderLine) -> (&'static [f32], f32) {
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
fn dashes(pattern: &[f32], len: f32) -> Vec<(f32, f32)> {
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

fn color(c: u32) -> Hsla {
    rgb(c).into()
}

fn rect_quad(d: &mut Vec<Draw>, b: Bounds<Pixels>, c: impl Into<Hsla>, clip: Bounds<Pixels>) {
    d.push(Draw::Quad(fill(b, c.into()), clip));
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

impl SheetView {
    /// The font a cell is drawn in: its own, or the bundled one when it is
    /// not installed.
    pub(crate) fn cell_font(&self, window: &Window, style: &CellStyle) -> CellFont {
        let (name, points) = self.book.font_of(style);
        let fonts = self.fonts.get_or_init(|| {
            let names = window.text_system().all_font_names();
            names.iter().map(|n| n.to_lowercase()).collect()
        });
        let known = fonts.contains(&name.to_lowercase());
        let mut f = font(if known {
            name.to_owned()
        } else {
            FALLBACK_FONT.to_owned()
        });
        if style.bold {
            f = f.bold();
        }
        if style.italic {
            f = f.italic();
        }
        CellFont {
            font: f,
            size: points_px(points),
            underline: style.underline,
            strike: style.strike,
        }
    }

    /// The text of a cell that breaks into lines, and the width it has.
    fn wrapped_text(&self, at: CellRef, style: &CellStyle) -> Option<(&str, f32)> {
        let wraps = style.wrap || style.h_align == HAlign::Justify;
        match self.book.cell(self.sheet, at).map(|c| &c.value) {
            Some(CellValue::Text(t)) if wraps => {
                let width = self.col_px(at.col) - 2.0 * PAD;
                (width > 0.0).then_some((t.as_str(), width))
            }
            _ => None,
        }
    }

    /// Height of a row: its largest font and its longest wrapped text.
    fn row_px(&mut self, row: u32, window: &Window) -> f32 {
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
            let (_, points) = self.book.font_of(self.book.style(id));
            row_height(points_px(points))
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
            if let Some((text, width)) = self.wrapped_text(*at, style) {
                let f = self.cell_font(window, style);
                let lines = f.wrap(window, text, width, theme::TEXT);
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
        let mut used = self.row_px(row, window);
        let mut first = row;
        while first > self.top {
            used += self.row_px(first - 1, window);
            if used > height {
                self.top = first;
                return;
            }
            first -= 1;
        }
    }

    fn compute_layout(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Layout {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if let Some(row) = self.reveal.take() {
            self.reveal_row(row, h - HEADER_H, window);
        }
        let mut rows = Vec::new();
        let mut y = HEADER_H;
        let mut row = self.top;
        while row < MAX_ROWS && (y < h || rows.is_empty()) {
            let rh = self.row_px(row, window);
            rows.push((row, y, rh));
            y += rh;
            row += 1;
        }
        let full = rows.iter().filter(|r| r.1 + r.2 <= h).count();
        let full_rows = full.max(1) as u32;
        let digits = row.to_string().len() as f32;
        let header_w = (digits * 7.0 + 14.0).max(32.0);
        let mut cols = Vec::new();
        let mut x = header_w;
        let mut col = self.left;
        while x < w && col < ed_model::sheet_ops::MAX_COLS {
            let cw = self.col_px(col);
            cols.push((col, x, cw));
            x += cw;
            col += 1;
        }
        Layout {
            bounds,
            header_w,
            cols,
            rows,
            full_rows,
        }
    }

    /// Everything the grid shows, in painting order.
    fn grid_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        let l = self.compute_layout(bounds, window);
        let mut d = Vec::new();
        let all = bounds;
        let clip = l.cells_clip();
        rect_quad(&mut d, all, color(theme::SURFACE), all);
        if l.cols.is_empty() || l.rows.is_empty() {
            self.layout = Some(l);
            return d;
        }
        let bottom = l.height();
        let right = l.width();

        // Grid lines.
        for &(_, x, w) in &l.cols {
            rect_quad(
                &mut d,
                l.abs(x + w - 1.0, HEADER_H, 1.0, bottom),
                color(theme::GRID_LINE),
                clip,
            );
        }
        for &(_, y, h) in &l.rows {
            rect_quad(
                &mut d,
                l.abs(l.header_w, y + h - 1.0, right, 1.0),
                color(theme::GRID_LINE),
                clip,
            );
        }

        let sheet = self.sheet;
        for &(row, y, h) in &l.rows {
            for &(col, x, w) in &l.cols {
                let style = self.book.cell_style(sheet, CellRef { row, col });
                if let Some(f) = style.fill_color {
                    rect_quad(&mut d, l.abs(x, y, w, h), color(f), clip);
                }
            }
        }

        // Selection tint, leaving the active cell clear.
        let sel = self.sel.rect();
        if !self.sel.is_cell()
            && let Some(b) = l.rect_bounds(sel)
        {
            rect_quad(&mut d, b, rgba(0x2173_4622), clip);
            if let Some(cb) = l.cell_bounds(self.sel.active) {
                let fill_color = self
                    .book
                    .cell_style(sheet, self.sel.active)
                    .fill_color
                    .unwrap_or(theme::SURFACE);
                let inner = Bounds::new(
                    cb.origin,
                    size(cb.size.width - px(1.), cb.size.height - px(1.)),
                );
                rect_quad(&mut d, inner, color(fill_color), clip);
            }
        }

        // Suggested changes: tinted and framed, text drawn after the others.
        for p in self.pending.iter().filter(|p| p.sheet == sheet) {
            if let Some(b) = l.cell_bounds(p.at) {
                rect_quad(&mut d, b, color(theme::PENDING_FILL), clip);
            }
        }

        self.borders(&l, &mut d);
        self.cell_texts(&l, window, &mut d);
        self.pending_texts(&l, window, &mut d);

        // Copy marquee.
        if let Some(c) = &self.clip
            && c.sheet == sheet
            && let Some(b) = l.rect_bounds(c.rect)
        {
            d.push(Draw::Quad(
                quad(
                    b,
                    px(0.),
                    gpui::transparent_black(),
                    px(2.),
                    color(theme::EXCEL),
                    BorderStyle::Dashed,
                ),
                clip,
            ));
        }

        // Selection border.
        if let Some(b) = l.rect_bounds(sel) {
            let b = Bounds::new(
                b.origin - point(px(1.), px(1.)),
                b.size + size(px(1.), px(1.)),
            );
            d.push(Draw::Quad(
                quad(
                    b,
                    px(0.),
                    gpui::transparent_black(),
                    px(2.),
                    color(theme::EXCEL),
                    BorderStyle::Solid,
                ),
                clip,
            ));
        }

        self.headers(&l, window, &mut d);
        self.cell_editor(&l, window, &mut d);
        self.layout = Some(l);
        d
    }

    fn borders(&self, l: &Layout, d: &mut Vec<Draw>) {
        let clip = l.cells_clip();
        // One edge: from `at` along the row or column, on the grid line at
        // `on`.
        let mut edge = |across: bool, at: f32, len: f32, on: f32, b: Option<Border>| {
            let Some(b) = b else { return };
            let c = color(b.color.unwrap_or(0x000000));
            let (pattern, thick) = border_pattern(b.line);
            let from = on - (thick / 2.0).floor();
            let strips: &[(f32, f32)] = if b.line == BorderLine::Double {
                &[(0.0, 1.0), (2.0, 1.0)]
            } else {
                &[(0.0, thick)]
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
                let b = self
                    .book
                    .cell_style(self.sheet, CellRef { row, col })
                    .borders;
                if w <= 0.0 || b == Default::default() {
                    continue;
                }
                edge(true, x - 1.0, w + 1.0, y - 1.0, b.top);
                edge(true, x - 1.0, w + 1.0, y + h - 1.0, b.bottom);
                edge(false, y - 1.0, h + 1.0, x - 1.0, b.left);
                edge(false, y - 1.0, h + 1.0, x + w - 1.0, b.right);
            }
        }
    }

    fn pending_texts(&self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let clip = l.cells_clip();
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
            let f = self.cell_font(window, style);
            let line = f.shape(window, &p.text, theme::PENDING_TEXT);
            let w = f32::from(b.size.width);
            let tw = f32::from(line.width);
            let x = if p.right && tw <= w - 2.0 * PAD {
                w - PAD - tw
            } else {
                PAD
            };
            let line_h = row_height(f.size);
            let y = v_offset(style.v_align, f32::from(b.size.height), line_h);
            d.push(Draw::Line(
                Box::new(line),
                b.origin + point(px(x), px(y)),
                b.intersect(&clip),
                line_h,
            ));
        }
    }

    fn cell_texts(&self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        let pending: std::collections::HashSet<CellRef> = self
            .pending
            .iter()
            .filter(|p| p.sheet == self.sheet)
            .map(|p| p.at)
            .collect();
        let clip = l.cells_clip();
        let (first_col, last_col) = (l.cols[0].0, l.cols[l.cols.len() - 1].0);
        let editing = match self.edit.as_ref().map(|e| e.target) {
            Some(Target::Cell(at)) => Some(at),
            _ => None,
        };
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
            let list: Vec<u32> = before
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
            for (i, &col) in list.iter().enumerate() {
                let at = CellRef { row, col };
                if editing == Some(at) || pending.contains(&at) {
                    continue;
                }
                let x = match l.col(col) {
                    Some((x, _)) => x,
                    None => l.header_w - (col..first_col).map(|c| self.col_px(c)).sum::<f32>(),
                };
                let w = self.col_px(col);
                if w <= 0.0 {
                    continue;
                }
                let shown = self.book.shown(self.sheet, at);
                let style = self.book.cell_style(self.sheet, at);
                let text_color = style.font_color.or(shown.color).unwrap_or(theme::TEXT);
                let cf = self.cell_font(window, style);
                let align = match style.h_align {
                    HAlign::General => shown.align,
                    HAlign::Left | HAlign::Justify => Align::Left,
                    HAlign::Center => Align::Center,
                    HAlign::Right => Align::Right,
                };
                if let Some((text, width)) = self.wrapped_text(at, style) {
                    let lines = cf.wrap(window, text, width, text_color);
                    let line_h = cf.line_h();
                    let text_h = lines.len() as f32 * line_h + 2.0;
                    let top = y + v_offset(style.v_align, h, text_h) + 1.0;
                    let cell_clip = l.abs(x, y, w, h).intersect(&clip);
                    for (i, line) in lines.into_iter().enumerate() {
                        let room = width - f32::from(line.width);
                        let tx = x
                            + PAD
                            + match align {
                                Align::Left => 0.0,
                                Align::Center => room / 2.0,
                                Align::Right => room,
                            };
                        let at = point(px(tx), px(top + i as f32 * line_h));
                        d.push(Draw::Line(
                            Box::new(line),
                            l.bounds.origin + at,
                            cell_clip,
                            line_h,
                        ));
                    }
                    continue;
                }
                let avail = w - 2.0 * PAD;
                let shape_it = |t: &str| cf.shape(window, t, text_color);
                let hash_w = cf.size * 0.5113;
                let hashes = || "#".repeat(((avail / hash_w).floor() as usize).max(1));
                let is_number = shown.align == Align::Right;
                let mut line = shape_it(&shown.text.clone().unwrap_or_else(hashes));
                if is_number && f32::from(line.width) > avail {
                    let mut fitted = None;
                    if let Some(v) = shown.general {
                        let per_char = f32::from(line.width) / line.text.len().max(1) as f32;
                        let mut n = ((avail / per_char.max(1.0)).floor() as usize).min(11);
                        while n > 0 {
                            if let Some(t) = general_number(v, n) {
                                let shaped = shape_it(&t);
                                if f32::from(shaped.width) <= avail {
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
                let tx = match align {
                    Align::Left => x + PAD,
                    Align::Right => x + w - PAD - tw,
                    Align::Center => x + (w - tw) / 2.0,
                };
                // Text runs over the empty cells beside it.
                let (mut from, mut to) = (x, x + w);
                if !is_number && tw > avail {
                    let free = |c: u32| !pending.contains(&CellRef { row, col: c });
                    // Hide the grid line the text crosses.
                    let mut open = |left_of: u32, line_x: f32| {
                        let style = self
                            .book
                            .cell_style(self.sheet, CellRef { row, col: left_of });
                        if style.fill_color.is_none() && style.borders.right.is_none() {
                            rect_quad(
                                d,
                                l.abs(line_x - 1.0, y, 1.0, h - 1.0),
                                color(theme::SURFACE),
                                clip,
                            );
                        }
                    };
                    let stop = list.get(i + 1).copied().unwrap_or(u32::MAX);
                    let mut next = col + 1;
                    while tx + tw + PAD > to && next < stop && next <= last_col && free(next) {
                        open(next - 1, to);
                        to += self.col_px(next);
                        next += 1;
                    }
                    if next > last_col && next < stop {
                        to = to.max(tx + tw + PAD);
                    }
                    let stop = i.checked_sub(1).map(|p| list[p] + 1).unwrap_or(0);
                    let mut prev = col;
                    while tx - PAD < from && prev > stop && free(prev - 1) {
                        open(prev - 1, from);
                        prev -= 1;
                        from -= self.col_px(prev);
                    }
                }
                let line_h = row_height(cf.size);
                let top = y + v_offset(style.v_align, h, line_h);
                d.push(Draw::Line(
                    Box::new(line),
                    l.bounds.origin + point(px(tx), px(top)),
                    l.abs(from, y, to - from, h).intersect(&clip),
                    line_h,
                ));
            }
        }
    }

    fn headers(&self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let all = l.bounds;
        let sel = self.sel.rect();
        let header_font = font(UI_FONT);
        // Column headers.
        rect_quad(
            d,
            l.abs(0.0, 0.0, l.width(), HEADER_H),
            color(theme::RIBBON),
            all,
        );
        for &(col, x, w) in &l.cols {
            let on = (sel.left..=sel.right).contains(&col);
            let b = l.abs(x, 0.0, w, HEADER_H);
            if on {
                let shade = if sel.full_cols() {
                    0xa9d8b8
                } else {
                    theme::HEADER_ACTIVE
                };
                rect_quad(d, b, color(shade), all);
                rect_quad(
                    d,
                    l.abs(x, HEADER_H - 2.0, w, 2.0),
                    color(theme::EXCEL),
                    all,
                );
            }
            rect_quad(
                d,
                l.abs(x + w - 1.0, 0.0, 1.0, HEADER_H),
                color(theme::BORDER),
                all,
            );
            let tc = if on { theme::EXCEL } else { theme::HEADER_TEXT };
            let line = shape(
                window,
                &ed_formula::column_name(col),
                header_font.clone(),
                HEADER_SIZE,
                color(tc),
            );
            let tx = x + (w - f32::from(line.width)) / 2.0;
            d.push(Draw::Text(
                Box::new(line),
                l.bounds.origin + point(px(tx), px(1.0)),
                b,
            ));
        }
        rect_quad(
            d,
            l.abs(0.0, HEADER_H - 1.0, l.width(), 1.0),
            color(theme::BORDER),
            all,
        );
        // Row headers.
        rect_quad(
            d,
            l.abs(0.0, HEADER_H, l.header_w, l.height()),
            color(theme::RIBBON),
            all,
        );
        for &(row, y, h) in &l.rows {
            let on = (sel.top..=sel.bottom).contains(&row);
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
                l.abs(0.0, y + h - 1.0, l.header_w, 1.0),
                color(theme::BORDER),
                all,
            );
            let tc = if on { theme::EXCEL } else { theme::HEADER_TEXT };
            let line = shape(
                window,
                &(row + 1).to_string(),
                header_font.clone(),
                HEADER_SIZE,
                color(tc),
            );
            let tx = (l.header_w - f32::from(line.width)) / 2.0;
            d.push(Draw::Text(
                Box::new(line),
                l.bounds.origin + point(px(tx), px(y + h - ROW_H)),
                b,
            ));
        }
        rect_quad(
            d,
            l.abs(l.header_w - 1.0, 0.0, 1.0, l.height()),
            color(theme::BORDER),
            all,
        );
        // Corner: a small triangle stand-in, as Excel's select-all button.
        rect_quad(
            d,
            l.abs(l.header_w - 10.0, HEADER_H - 10.0, 6.0, 6.0),
            color(0xbdbdbd),
            all,
        );
    }

    fn cell_editor(&mut self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let Some(e) = &self.edit else { return };
        let Target::Cell(at) = e.target else { return };
        let Some(cb) = l.cell_bounds(at) else { return };
        let style = self.book.cell_style(self.sheet, at);
        let f = self.cell_font(window, style);
        let line_h = row_height(f.size);
        let top = v_offset(style.v_align, f32::from(cb.size.height), line_h);
        let probe = f.shape(window, &e.line.text, theme::TEXT);
        let clip = l.cells_clip();
        let width = (f32::from(probe.width) + 2.0 * PAD + 6.0)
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
            b.origin + point(px(PAD), px(top)),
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
                let text = self.book.edit_text(self.sheet, self.sel.active);
                let shaped = shape(window, &text, f, 14.0, color(theme::TEXT));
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
        let draws = self.view.update(cx, |v, _| v.grid_frame(bounds, window));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let borders = self.view.read(cx).layout.as_ref().map_or(Vec::new(), |l| {
            l.cols
                .iter()
                .map(|&(_, x, w)| l.abs(x + w - 3.0, 0.0, 6.0, HEADER_H))
                .collect()
        });
        self.borders = borders
            .into_iter()
            .map(|b| window.insert_hitbox(b, HitboxBehavior::Normal))
            .collect();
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
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        if matches!(self.view.read(cx).drag, Drag::Resize { .. }) {
            window.set_cursor_style(CursorStyle::ResizeLeftRight, hitbox);
        }
        for b in &self.borders {
            window.set_cursor_style(CursorStyle::ResizeLeftRight, b);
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
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && view.read(cx).drag != Drag::None {
                let pressed = e.pressed_button == Some(MouseButton::Left);
                view.update(cx, |v, cx| v.mouse_move(e.position, pressed, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && view.read(cx).drag != Drag::None {
                view.update(cx, |v, cx| v.mouse_up(cx));
            }
        });
        let view = self.view.clone();
        let hb = hitbox.clone();
        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                let delta = e.delta.pixel_delta(px(ROW_H));
                view.update(cx, |v, cx| v.scroll(delta, e.modifiers.shift, cx));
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
        };
        assert_eq!(l.row_at(41.0), 4);
        assert_eq!(l.row_at(42.0), 5);
        assert_eq!(l.row_at(91.0), 5);
        assert_eq!(l.row_at(99.0), 6);
        let b = l.cell_bounds(CellRef { row: 5, col: 0 }).unwrap();
        assert_eq!(b.size.height, px(50.));
    }
}
