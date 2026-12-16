//! Painting: the grid, the formula bar text and a sheet tab being renamed.
//! Prepaint builds a list of quads and shaped lines from the view's state;
//! paint draws it and registers mouse and input handlers.

use ed_model::sheet::CellRef;
use ed_model::sheet_ops::MAX_ROWS;
use gpui::{
    App, BorderStyle, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, Font, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, Point, ScrollEvent, ShapedLine, SharedString, Style, TextAlign, TextRun,
    UnderlineStyle, Window, fill, font, point, px, quad, relative, rgb, rgba, size,
};

use crate::edit::LineEdit;
use crate::format::{Align, general_number};
use crate::nav::{Rect, has_content};
use crate::view::{Drag, HEADER_H, ROW_H, SheetView, Target, theme};

const CELL_FONT: &str = "Calibri";
const CELL_SIZE: f32 = 14.667;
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
    /// Row, y from the top of the element.
    pub rows: Vec<(u32, f32)>,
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
        let first = self.rows.first().map_or(0, |r| r.0);
        let i = ((y - HEADER_H) / ROW_H).floor().max(0.0) as u32;
        (first + i).min(MAX_ROWS - 1)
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

    fn row(&self, row: u32) -> Option<f32> {
        let first = self.rows.first()?.0;
        self.rows.get(row.checked_sub(first)? as usize).map(|r| r.1)
    }

    /// A visible cell's bounds in window coordinates.
    pub fn cell_bounds(&self, at: CellRef) -> Option<Bounds<Pixels>> {
        let (x, w) = self.col(at.col)?;
        let y = self.row(at.row)?;
        Some(self.abs(x, y, w, ROW_H))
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
        let y0 = self.row(r.top).unwrap_or(HEADER_H - far);
        let y1 = self
            .row(r.bottom)
            .map_or(self.height() + far, |y| y + ROW_H);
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

fn cell_font(bold: bool, italic: bool) -> Font {
    let mut f = font(CELL_FONT);
    if bold {
        f = f.bold();
    }
    if italic {
        f = f.italic();
    }
    f
}

pub(crate) fn shape_cell(
    window: &Window,
    text: &str,
    bold: bool,
    italic: bool,
    c: u32,
) -> ShapedLine {
    shape(window, text, cell_font(bold, italic), CELL_SIZE, color(c))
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
            Bounds::new(o + point(a, px(2.)), size(b - a, px(ROW_H - 4.))),
            rgba(0x0078d455),
            clip,
        );
    }
    d.push(Draw::Text(Box::new(shaped.clone()), o, clip));
    if caret {
        rect_quad(
            d,
            Bounds::new(o + point(caret_x, px(2.)), size(px(1.5), px(ROW_H - 4.))),
            color(theme::TEXT),
            clip,
        );
    }
    (shaped, o)
}

impl SheetView {
    fn compute_layout(&self, bounds: Bounds<Pixels>) -> Layout {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let visible = ((h - HEADER_H) / ROW_H).ceil().max(1.0) as u32;
        let last_row = (self.top + visible).min(MAX_ROWS);
        let digits = last_row.to_string().len() as f32;
        let header_w = (digits * 7.0 + 14.0).max(32.0);
        let rows: Vec<(u32, f32)> = (self.top..last_row)
            .enumerate()
            .map(|(i, r)| (r, HEADER_H + i as f32 * ROW_H))
            .collect();
        let full_rows = ((h - HEADER_H) / ROW_H).floor().max(1.0) as u32;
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
        let l = self.compute_layout(bounds);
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
        for &(_, y) in &l.rows {
            rect_quad(
                &mut d,
                l.abs(l.header_w, y + ROW_H - 1.0, right, 1.0),
                color(theme::GRID_LINE),
                clip,
            );
        }

        let (first_col, last_col) = (l.cols[0].0, l.cols[l.cols.len() - 1].0);
        let sheet = self.sheet;
        // Fills.
        if let Some(s) = self.book.sheet(sheet) {
            for &(row, y) in &l.rows {
                for (p, c) in s.cells.range(
                    CellRef {
                        row,
                        col: first_col,
                    }..=CellRef { row, col: last_col },
                ) {
                    if let Some(f) = self.book.style(c.style).fill_color
                        && let Some((x, w)) = l.col(p.col)
                    {
                        rect_quad(&mut d, l.abs(x, y, w, ROW_H), color(f), clip);
                    }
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
            let line = shape_cell(
                window,
                &p.text,
                style.bold,
                style.italic,
                theme::PENDING_TEXT,
            );
            let w = f32::from(b.size.width);
            let tw = f32::from(line.width);
            let x = if p.right && tw <= w - 2.0 * PAD {
                w - PAD - tw
            } else {
                PAD
            };
            d.push(Draw::Text(
                Box::new(line),
                b.origin + point(px(x), px(0.)),
                b.intersect(&clip),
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
        for &(row, y) in &l.rows {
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
                let avail = w - 2.0 * PAD;
                let shape_it =
                    |t: &str| shape_cell(window, t, style.bold, style.italic, text_color);
                let hashes = || "#".repeat(((avail / 7.5).floor() as usize).max(1));
                let mut line = shape_it(&shown.text.clone().unwrap_or_else(hashes));
                if shown.align == Align::Right && f32::from(line.width) > avail {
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
                // Left-aligned text runs over empty cells to its right.
                let mut span = w;
                if shown.align == Align::Left && tw > avail {
                    let stop = list.get(i + 1).copied().unwrap_or(u32::MAX);
                    let mut next = col + 1;
                    while tw > span - 2.0 * PAD
                        && next < stop
                        && next <= last_col
                        && !pending.contains(&CellRef { row, col: next })
                    {
                        let nw = self.col_px(next);
                        // Hide the grid line the text crosses.
                        if self
                            .book
                            .cell_style(self.sheet, CellRef { row, col: next - 1 })
                            .fill_color
                            .is_none()
                        {
                            rect_quad(
                                d,
                                l.abs(x + span - 1.0, y, 1.0, ROW_H - 1.0),
                                color(theme::SURFACE),
                                clip,
                            );
                        }
                        span += nw;
                        next += 1;
                    }
                    if next > last_col && tw > span - 2.0 * PAD && next < stop {
                        span = tw + 2.0 * PAD;
                    }
                }
                let tx = match shown.align {
                    Align::Left => x + PAD,
                    Align::Right => x + w - PAD - tw,
                    Align::Center => x + (w - tw) / 2.0,
                };
                let cell_clip = l.abs(x, y, span, ROW_H).intersect(&clip);
                d.push(Draw::Text(
                    Box::new(line),
                    l.bounds.origin + point(px(tx), px(y)),
                    cell_clip,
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
        for &(row, y) in &l.rows {
            let on = (sel.top..=sel.bottom).contains(&row);
            let b = l.abs(0.0, y, l.header_w, ROW_H);
            if on {
                let shade = if sel.full_rows() {
                    0xa9d8b8
                } else {
                    theme::HEADER_ACTIVE
                };
                rect_quad(d, b, color(shade), all);
                rect_quad(
                    d,
                    l.abs(l.header_w - 2.0, y, 2.0, ROW_H),
                    color(theme::EXCEL),
                    all,
                );
            }
            rect_quad(
                d,
                l.abs(0.0, y + ROW_H - 1.0, l.header_w, 1.0),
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
                l.bounds.origin + point(px(tx), px(y)),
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
        let f = cell_font(style.bold, style.italic);
        let probe = shape(
            window,
            &e.line.text,
            f.clone(),
            CELL_SIZE,
            color(theme::TEXT),
        );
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
            f,
            CELL_SIZE,
            b.origin + point(px(PAD), px(0.)),
            inner,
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
                let (shaped, o) = edit_draws(&mut d, window, &line, f, 14.0, origin, clip, caret);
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
