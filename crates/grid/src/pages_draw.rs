//! Draws a page of a sheet for paper: the preview, a PDF and the printer all
//! show this.

use std::collections::HashMap;
use std::sync::Arc;

use ed_chart::Options;
use ed_model::sheet::header::{
    Content, HeaderColor, HeaderLine, PicturePlace, Section, pieces, split,
};
use ed_model::sheet::{
    Anchor, Border, BorderLine, CellRef, CellValue, Corner, DrawingKind, HAlign, PrintComments,
    PrintErrors, Script, Sheet, Style, UnderlineKind, VAlign,
};
use ed_render::{Color, DisplayList, Item, Layer, PathCmd, Point, Rect as Area, Scale, rect_path};
use ed_text::{RunStyle, ShapedText, Shaper, StyledRun};

use crate::book::Book;
use crate::format::{Align, format_number, general_number};
use crate::nav::{Rect, cell_name, has_content};
use crate::pages::{DOTS, NotePage, PAD, SheetPage, SheetPages, Sizes, scaled};
use crate::paint::NUMBER_MARGIN;
use crate::rules::{Icon, with_look};
use crate::table_turn::Turned;

/// Pixels to a dot; a display list has 96 to an inch.
const PIXEL: f64 = 96.0 / DOTS;
const PER_POINT: f64 = DOTS / 72.0;
const PER_EMU: f64 = DOTS / 914_400.0;
const BLACK: u32 = 0x000000;
const GRID: u32 = 0x9A9A9A;
/// The box of a note that shows beside its cell.
const NOTE: (f64, f64) = (108.0 * PER_POINT, 59.25 * PER_POINT);

/// What headers say about the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageAbout {
    /// Name of the file, such as `Sales.xlsx`.
    pub file: String,
    /// Its folder, with a separator at the end.
    pub folder: String,
    /// The number of the first page and of all pages, when more than this
    /// sheet is printed.
    pub first: Option<i64>,
    pub total: Option<usize>,
}

/// A page ready to be painted.
#[derive(Clone, Debug, Default)]
pub struct DrawnPage {
    /// Pixels at 96 to an inch.
    pub width: f32,
    pub height: f32,
    pub list: DisplayList,
    /// The files of the pictures in `list`.
    pub media: Vec<(String, Arc<[u8]>)>,
}

/// Rows or columns side by side: number, start and size in dots.
type Placed = Vec<(u32, f64, f64)>;

/// A part of the page with cells: titles or the rest.
struct Pane {
    rows: Placed,
    cols: Placed,
}

impl Pane {
    fn cells(&self) -> Rect {
        Rect {
            top: self.rows[0].0,
            left: self.cols[0].0,
            bottom: self.rows[self.rows.len() - 1].0,
            right: self.cols[self.cols.len() - 1].0,
        }
    }

    fn clip(&self) -> Frame {
        let end = |l: &Placed| l.last().map_or(0.0, |l| l.1 + l.2);
        let (x, y) = (self.cols[0].1, self.rows[0].1);
        Frame {
            x,
            y,
            w: end(&self.cols) - x,
            h: end(&self.rows) - y,
        }
    }
}

/// A rectangle in dots.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Frame {
    fn area(&self) -> Area {
        let px = |v: f64| (v * PIXEL) as f32;
        Area::new(px(self.x), px(self.y), px(self.w), px(self.h))
    }

    fn holds(&self, o: &Frame) -> bool {
        o.x >= self.x - 1.0
            && o.y >= self.y - 1.0
            && o.x + o.w <= self.x + self.w + 1.0
            && o.y + o.h <= self.y + self.h + 1.0
    }

    fn meets(&self, o: &Frame) -> bool {
        o.x < self.x + self.w && self.x < o.x + o.w && o.y < self.y + self.h && self.y < o.y + o.h
    }
}

/// How a text is put on the page.
#[derive(Clone, Copy, Default)]
struct Ink {
    color: u32,
    underline: Option<UnderlineKind>,
    strike: bool,
    script: Script,
    /// Where lines as wide as the cell go.
    wide: Option<(f64, f64)>,
}

struct Pen<'a> {
    book: &'a Book,
    sheet: &'a Sheet,
    index: usize,
    shaper: &'a dyn Shaper,
    sizes: Sizes<'a>,
    scale: f64,
    plain: bool,
    items: Vec<Item>,
    media: HashMap<String, Arc<[u8]>>,
}

impl Book {
    /// The page `index` of `pages`, which [`Book::pages`] gave.
    pub fn draw_page(
        &self,
        sheet: usize,
        pages: &SheetPages,
        index: usize,
        about: &PageAbout,
        shaper: &dyn Shaper,
    ) -> Option<DrawnPage> {
        let s = self.sheet(sheet)?;
        let setup = &s.page;
        let mut pen = Pen {
            book: self,
            sheet: s,
            index: sheet,
            shaper,
            sizes: Sizes::new(self, s, shaper),
            scale: pages.scale,
            plain: setup.black_white,
            items: Vec::new(),
            media: HashMap::new(),
        };
        match pages.page(index) {
            Some(page) => pen.cells(&page),
            None => pen.notes(pages.notes.get(index - pages.cell_pages())?),
        }
        pen.headers(pages, index, about);
        let (w, h) = setup.page_size();
        let mut media: Vec<_> = pen.media.into_iter().collect();
        media.sort_by(|a, b| a.0.cmp(&b.0));
        Some(DrawnPage {
            width: (w * 96.0 / 72.0) as f32,
            height: (h * 96.0 / 72.0) as f32,
            list: DisplayList { items: pen.items },
            media,
        })
    }
}

impl Book {
    /// Only the header and footer of a page.
    pub(crate) fn draw_page_headers(
        &self,
        sheet: usize,
        pages: &SheetPages,
        index: usize,
        about: &PageAbout,
        shaper: &dyn Shaper,
    ) -> Option<DrawnPage> {
        let s = self.sheet(sheet)?;
        let mut pen = Pen {
            book: self,
            sheet: s,
            index: sheet,
            shaper,
            sizes: Sizes::new(self, s, shaper),
            scale: pages.scale,
            plain: s.page.black_white,
            items: Vec::new(),
            media: HashMap::new(),
        };
        pen.headers(pages, index, about);
        Some(DrawnPage {
            list: DisplayList { items: pen.items },
            media: pen.media.into_iter().collect(),
            ..DrawnPage::default()
        })
    }
}

impl Pen<'_> {
    fn color(&self, c: u32) -> Color {
        Color(if self.plain { BLACK } else { c } << 8 | 0xff)
    }

    fn rect(&mut self, f: Frame, c: u32) {
        if f.w > 0.0 && f.h > 0.0 {
            let color = self.color(c);
            self.items.push(Item::Rect {
                rect: f.area(),
                color,
            });
        }
    }

    fn shape(&self, text: &str, style: RunStyle) -> ShapedText {
        let size = (f64::from(style.size) * PIXEL * self.scale) as f32;
        let run = StyledRun {
            len: text.len(),
            style: RunStyle { size, ..style },
        };
        let text = text.replace(['\n', '\r', '\t'], " ");
        self.shaper.shape_runs(&text, &[run])
    }

    /// Puts a line of text with its left end at `x`; the line is `h` high
    /// and starts at `y`.
    fn text(&mut self, shaped: ShapedText, x: f64, y: f64, h: f64, size: f64, ink: Ink) {
        let (x, y, h) = ((x * PIXEL) as f32, (y * PIXEL) as f32, (h * PIXEL) as f32);
        // Small letters keep the base line that large ones would have.
        let small = ink.script.scale();
        let base = y + h / 2.0 + (shaped.ascent - shaped.descent) / 2.0 / small;
        let full = (size * PIXEL * self.scale) as f32;
        let em = full * small;
        let baseline = base + ink.script.drop() * full;
        let color = self.color(ink.color);
        let line = |at: f32, items: &mut Vec<Item>| {
            items.push(Item::Rect {
                rect: Area::new(x, baseline + at * em, shaped.width, (em * 0.06).max(0.4)),
                color,
            });
        };
        if let Some(kind) = ink.underline {
            let (low, double) = crate::table_lines::under(kind);
            let (from, to) = ink.wide.map_or((x, x + shaped.width), |(a, b)| {
                ((a * PIXEL) as f32, (b * PIXEL) as f32)
            });
            let thick = (full * 0.06).max(0.4);
            for i in 0..=i32::from(double) {
                let at = base + low * full + 2.0 * thick * i as f32;
                self.items.push(Item::Rect {
                    rect: Area::new(from, at, to - from, thick),
                    color,
                });
            }
        }
        if ink.strike {
            line(-0.26, &mut self.items);
        }
        if !shaped.glyphs.is_empty() {
            self.items.push(Item::Glyphs {
                origin: Point::new(x, baseline),
                size: em,
                color,
                glyphs: shaped.glyphs,
            });
        }
    }

    /// Cuts what was added since `from` at a frame.
    fn cut(&mut self, from: usize, clip: Frame) {
        let items: Vec<Item> = self.items.drain(from..).collect();
        if !items.is_empty() {
            self.items.push(Item::Layer(Layer {
                clip: Some(rect_path(clip.area())),
                alpha: 1.0,
                blend: Default::default(),
                items,
            }));
        }
    }

    // ---- Cells ----

    fn cells(&mut self, page: &SheetPage) {
        let sheet = self.sheet;
        let setup = &sheet.page;
        let scale = self.scale;
        let (above, side) = match setup.headings {
            true => {
                let (above, side) = self.sizes.headings(page.cells.bottom);
                (scaled(above, scale), scaled(side, scale))
            }
            false => (0, 0),
        };
        let start = |inches: f64, room: u32, used: f64, center: bool| {
            let free = (f64::from(room) - used).max(0.0) / 2.0;
            (inches * DOTS).round() + if center { free.round() } else { 0.0 }
        };
        let rows = |pen: &mut Self, (a, b): (u32, u32)| pen.sizes.rows(a..=b);
        let cols = |pen: &mut Self, (a, b): (u32, u32)| pen.sizes.cols(a, b);
        let title_rows = page.title_rows.map_or(Vec::new(), |t| rows(self, t));
        let title_cols = page.title_cols.map_or(Vec::new(), |t| cols(self, t));
        let body_rows = rows(self, (page.cells.top, page.cells.bottom));
        let body_cols = cols(self, (page.cells.left, page.cells.right));
        let total = |a: &[(u32, u32)], b: &[(u32, u32)], first: u32| {
            let all = a.iter().chain(b).map(|l| f64::from(scaled(l.1, scale)));
            all.sum::<f64>() + f64::from(first)
        };
        let room = crate::pages::room(setup);
        let (w, h) = (
            total(&title_cols, &body_cols, side),
            total(&title_rows, &body_rows, above),
        );
        let x0 = start(setup.margins.left, room.0, w, setup.center_x);
        let y0 = start(setup.margins.top, room.1, h, setup.center_y);
        let place = |lines: Vec<(u32, u32)>, at: &mut f64| -> Placed {
            let mut out = Vec::with_capacity(lines.len());
            for (line, size) in lines {
                let size = f64::from(scaled(size, scale));
                if size > 0.0 {
                    out.push((line, *at, size));
                }
                *at += size;
            }
            out
        };
        let (mut x, mut y) = (x0 + f64::from(side), y0 + f64::from(above));
        let cols = [place(title_cols, &mut x), place(body_cols, &mut x)];
        let rows = [place(title_rows, &mut y), place(body_rows, &mut y)];
        if setup.headings {
            self.headings(&rows, &cols, (x0, y0), (f64::from(side), f64::from(above)));
        }
        for rows in &rows {
            for cols in &cols {
                if !rows.is_empty() && !cols.is_empty() {
                    let pane = Pane {
                        rows: rows.clone(),
                        cols: cols.clone(),
                    };
                    self.pane(&pane);
                }
            }
        }
    }

    fn headings(
        &mut self,
        rows: &[Placed; 2],
        cols: &[Placed; 2],
        (x0, y0): (f64, f64),
        (side, above): (f64, f64),
    ) {
        let points = self.book.default_font().1 * 10.0 / 11.0;
        let (name, _) = self.book.default_font();
        let style = crate::pages::run_style(self.shaper, name, points, &Style::default());
        let ink = Ink {
            color: BLACK,
            ..Ink::default()
        };
        let label = |pen: &mut Self, text: String, f: Frame| {
            let shaped = pen.shape(&text, style);
            let x = f.x + (f.w - f64::from(shaped.width) / PIXEL) / 2.0;
            pen.text(shaped, x, f.y, f.h, points * PER_POINT, ink);
            pen.outline(f, 3.0, BLACK);
        };
        let corner = Frame {
            x: x0,
            y: y0,
            w: side,
            h: above,
        };
        label(self, String::new(), corner);
        for &(col, x, w) in cols.iter().flatten() {
            let f = Frame {
                x,
                y: y0,
                w,
                h: above,
            };
            let name = cell_name(CellRef { row: 0, col });
            label(self, name.trim_end_matches('1').to_owned(), f);
        }
        for &(row, y, h) in rows.iter().flatten() {
            let f = Frame {
                x: x0,
                y,
                w: side,
                h,
            };
            label(self, (row + 1).to_string(), f);
        }
    }

    /// The four sides of a frame.
    fn outline(&mut self, f: Frame, width: f64, c: u32) {
        let half = width / 2.0;
        let line = |x: f64, y: f64, w: f64, h: f64| Frame { x, y, w, h };
        for side in [
            line(f.x - half, f.y - half, f.w + width, width),
            line(f.x - half, f.y + f.h - half, f.w + width, width),
            line(f.x - half, f.y - half, width, f.h + width),
            line(f.x + f.w - half, f.y - half, width, f.h + width),
        ] {
            self.rect(side, c);
        }
    }

    fn pane(&mut self, pane: &Pane) {
        let merges = self.merges(pane);
        self.fills(pane, &merges);
        if self.sheet.page.gridlines {
            self.grid(pane, &merges);
        }
        if !self.sheet.page.draft {
            self.borders(pane, &merges);
            self.sparklines(pane, &merges);
        }
        self.texts(pane, &merges);
        if !self.sheet.page.draft {
            self.drawings(pane);
        }
        if self.sheet.page.comments == PrintComments::InPlace {
            self.note_boxes(pane);
        }
    }

    /// Start of a row or column that may be before the pane or after it.
    fn row_at(&mut self, pane: &Pane, row: u32) -> f64 {
        let (first, last) = (pane.rows[0], pane.rows[pane.rows.len() - 1]);
        let i = pane.rows.partition_point(|r| r.0 < row);
        if row >= first.0
            && let Some(r) = pane.rows.get(i)
        {
            return r.1;
        }
        let scale = self.scale;
        let mut sum = |a: u32, b: u32| {
            let rows = self.sizes.rows(a..=b);
            rows.iter()
                .map(|r| f64::from(scaled(r.1, scale)))
                .sum::<f64>()
        };
        match row < first.0 {
            true => first.1 - sum(row, first.0 - 1),
            false if row == last.0 + 1 => last.1 + last.2,
            false => last.1 + last.2 + sum(last.0 + 1, row - 1),
        }
    }

    fn col_at(&self, pane: &Pane, col: u32) -> f64 {
        let (first, last) = (pane.cols[0], pane.cols[pane.cols.len() - 1]);
        let i = pane.cols.partition_point(|c| c.0 < col);
        if col >= first.0
            && let Some(c) = pane.cols.get(i)
        {
            return c.1;
        }
        let size = |c: u32| f64::from(scaled(self.sizes.col(c), self.scale));
        match col < first.0 {
            true => first.1 - (col..first.0).map(size).sum::<f64>(),
            false => last.1 + last.2 + (last.0 + 1..col).map(size).sum::<f64>(),
        }
    }

    /// The merged cells of a pane and where all of each is.
    fn merges(&mut self, pane: &Pane) -> Vec<(Rect, Frame)> {
        let list: Vec<Rect> = self.book.merges_in(self.index, pane.cells()).collect();
        list.into_iter()
            .map(|r| {
                let (x, y) = (self.col_at(pane, r.left), self.row_at(pane, r.top));
                let f = Frame {
                    x,
                    y,
                    w: self.col_at(pane, r.right + 1) - x,
                    h: self.row_at(pane, r.bottom + 1) - y,
                };
                (r, f)
            })
            .collect()
    }

    fn style(&self, at: CellRef) -> Style {
        let effect = self.book.effect(self.index, at);
        let style = self.book.drawn_style(self.index, at);
        with_look(&style, effect.as_deref()).into_owned()
    }

    fn fills(&mut self, pane: &Pane, merges: &[(Rect, Frame)]) {
        let book = self.book;
        for &(row, y, h) in &pane.rows {
            // Cells of one color side by side are one piece, without seams.
            let mut open: Option<(Frame, u32)> = None;
            for &(col, x, w) in &pane.cols {
                let at = CellRef { row, col };
                let of = merges.iter().find(|m| m.0.contains(at));
                let from = of.map_or(at, |m| m.0.top_left());
                let effect = book.effect(self.index, from);
                let look = effect.as_ref().and_then(|e| e.look.fill_color);
                let fill = look.or(book.drawn_style(self.index, from).shown_fill());
                let fill = fill.filter(|_| !self.plain);
                // With slanted text the cell leans.
                let style = book.drawn_style(self.index, at);
                let cell = Frame { x, y, w, h }.area();
                let lean = crate::table_lines::lean(&style, cell.h).filter(|_| of.is_none());
                if let (Some(c), Some(lean)) = (fill, lean) {
                    if let Some((f, c)) = open.take() {
                        self.rect(f, c);
                    }
                    let piece = crate::table_lines::leaning(cell.x, cell.y, cell.w, cell.h, lean);
                    let color = self.color(c);
                    self.items.push(crate::table_lines::item(&[piece], color));
                    continue;
                }
                if let Some((f, c)) = &mut open
                    && fill == Some(*c)
                {
                    f.w += w;
                } else {
                    if let Some((f, c)) = open.take() {
                        self.rect(f, c);
                    }
                    open = fill.map(|c| (Frame { x, y, w, h }, c));
                }
                if let Some(bar) = effect.as_ref().and_then(|e| e.bar)
                    && of.is_none()
                    && !self.plain
                {
                    if let Some((f, c)) = open.take() {
                        self.rect(f, c);
                    }
                    let pad = 12.0 * self.scale;
                    let (left, wide) = (x + pad, (w - 2.0 * pad).max(0.0));
                    let bar_f = Frame {
                        x: left + wide * f64::from(bar.from),
                        y: y + pad,
                        w: wide * f64::from(bar.to - bar.from),
                        h: (h - 2.0 * pad).max(0.0),
                    };
                    self.rect(bar_f, pale(bar.color));
                }
            }
            if let Some((f, c)) = open {
                self.rect(f, c);
            }
        }
    }

    fn sparklines(&mut self, pane: &Pane, merges: &[(Rect, Frame)]) {
        let book = self.book;
        if book.sparks(self.index).is_empty() {
            return;
        }
        let cells = pane.rows.iter().flat_map(|&(row, y, h)| {
            let cols = pane.cols.iter();
            cols.map(move |&(col, x, w)| (CellRef { row, col }, Frame { x, y, w, h }))
        });
        let alone = |at: CellRef| !merges.iter().any(|m| m.0.contains(at));
        let cells = cells.filter(|c| alone(c.0));
        let merged = merges.iter().map(|m| (m.0.top_left(), m.1));
        for (at, f) in cells.chain(merged) {
            let area = f.area();
            let zoom = self.scale as f32;
            let list = book.sparkline(self.index, at, area.w, area.h, zoom);
            let Some(list) = list else { continue };
            let place = Scale {
                s: 1.0,
                dx: area.x,
                dy: area.y,
            };
            let from = self.items.len();
            self.items.extend(place.items(&list.items));
            self.cut(from, f);
        }
    }

    /// Lines around every cell, but not inside merged ones.
    fn grid(&mut self, pane: &Pane, merges: &[(Rect, Frame)]) {
        let line = 3.0;
        let clip = pane.clip();
        let edges = |lines: &Placed| -> Vec<(Option<u32>, f64)> {
            let mut out: Vec<_> = lines.iter().map(|l| (Some(l.0), l.1)).collect();
            out.extend(lines.last().map(|l| (None, l.1 + l.2)));
            out
        };
        for (row, y) in edges(&pane.rows) {
            let crossed = |m: &&(Rect, Frame)| row.is_some_and(|r| m.0.top < r && r <= m.0.bottom);
            let gaps: Vec<_> = merges
                .iter()
                .filter(crossed)
                .map(|m| (m.1.x, m.1.x + m.1.w))
                .collect();
            for (a, b) in without(clip.x, clip.x + clip.w, gaps) {
                let f = Frame {
                    x: a,
                    y: y - line / 2.0,
                    w: b - a,
                    h: line,
                };
                self.rect(f, GRID);
            }
        }
        for (col, x) in edges(&pane.cols) {
            let crossed = |m: &&(Rect, Frame)| col.is_some_and(|c| m.0.left < c && c <= m.0.right);
            let gaps: Vec<_> = merges
                .iter()
                .filter(crossed)
                .map(|m| (m.1.y, m.1.y + m.1.h))
                .collect();
            for (a, b) in without(clip.y, clip.y + clip.h, gaps) {
                let f = Frame {
                    x: x - line / 2.0,
                    y: a,
                    w: line,
                    h: b - a,
                };
                self.rect(f, GRID);
            }
        }
    }

    fn borders(&mut self, pane: &Pane, merges: &[(Rect, Frame)]) {
        let dot = 6.0 * self.scale.clamp(0.5, 1.5);
        for &(row, y, h) in &pane.rows {
            for &(col, x, w) in &pane.cols {
                let at = CellRef { row, col };
                let b = self.style(at).borders;
                if b == Default::default() {
                    continue;
                }
                let merged = merges.iter().find(|m| m.0.contains(at));
                let m = merged.map_or(Rect::cell(at), |m| m.0);
                let place = merged.map_or(Frame { x, y, w, h }, |m| m.1).area();
                let place = (place.x, place.y, place.w, place.h);
                let one = (dot * PIXEL) as f32;
                if let Some(line) = b
                    .diagonal
                    .filter(|_| merged.is_none() || m.top_left() == at)
                {
                    let color = self.color(line.border.color.unwrap_or(BLACK));
                    let lines = crate::table_lines::across(line, place, one);
                    for lines in lines.iter().filter(|lines| !lines.is_empty()) {
                        self.items.push(crate::table_lines::item(lines, color));
                    }
                }
                let lean = crate::table_lines::lean(&self.style(at), place.3);
                if let Some(lean) = lean.filter(|_| merged.is_none()) {
                    for (c, lines) in crate::table_lines::slanted(&b, place, lean, one) {
                        let color = self.color(c);
                        self.items.push(crate::table_lines::item(&lines, color));
                    }
                    continue;
                }
                let sides = [
                    (true, y, b.top.filter(|_| m.top == row)),
                    (true, y + h, b.bottom.filter(|_| m.bottom == row)),
                    (false, x, b.left.filter(|_| m.left == col)),
                    (false, x + w, b.right.filter(|_| m.right == col)),
                ];
                for (across, on, border) in sides {
                    let Some(border) = border else { continue };
                    let (from, len) = if across { (x, w) } else { (y, h) };
                    self.border(across, from, len, on, border, dot);
                }
            }
        }
    }

    fn border(&mut self, across: bool, from: f64, len: f64, on: f64, b: Border, dot: f64) {
        let (pattern, thick) = crate::paint::border_pattern(b.line);
        let thick = f64::from(thick) * dot;
        let strips = match b.line {
            BorderLine::Double => vec![(-thick / 2.0, dot), (thick / 2.0 - dot, dot)],
            _ => vec![(-thick / 2.0, thick)],
        };
        // Corners close.
        let (from, len) = match pattern.is_empty() {
            true => (from - thick / 2.0, len + thick),
            false => (from, len),
        };
        for (start, dash) in crate::paint::dashes(pattern, (len / dot) as f32) {
            let (a, d) = (from + f64::from(start) * dot, f64::from(dash) * dot);
            for (off, t) in &strips {
                let f = match across {
                    true => Frame {
                        x: a,
                        y: on + off,
                        w: d,
                        h: *t,
                    },
                    false => Frame {
                        x: on + off,
                        y: a,
                        w: *t,
                        h: d,
                    },
                };
                self.rect(f, b.color.unwrap_or(BLACK));
            }
        }
    }

    fn texts(&mut self, pane: &Pane, merges: &[(Rect, Frame)]) {
        let (sheet, book, index) = (self.sheet, self.book, self.index);
        for &(r, f) in merges {
            if book.has_value(index, r.top_left()) {
                self.cell_text(pane, r.top_left(), f, None);
            }
        }
        let cells = pane.cells();
        // Texts from up to 50 columns beside the page may run into it.
        let near = Rect {
            left: cells.left.saturating_sub(50),
            ..cells
        };
        let filled = book.filled_in(index, near);
        for &(row, y, h) in &pane.rows {
            let from = CellRef {
                row,
                col: near.left,
            };
            let to = CellRef {
                row,
                col: cells.right + 50,
            };
            let own = sheet.cells.range(from..=to);
            let mut list: Vec<u32> = own.filter(|c| has_content(c.1)).map(|c| c.0.col).collect();
            let start = filled.partition_point(|p| p.row < row);
            let more = filled[start..].iter().take_while(|p| p.row == row);
            let count = list.len();
            list.extend(more.map(|p| p.col));
            if list.len() > count {
                list.sort_unstable();
            }
            for (i, &col) in list.iter().enumerate() {
                let at = CellRef { row, col };
                let inside = (cells.left..=cells.right).contains(&col);
                if book.merge_at(index, at).is_some() || sheet.hidden_cols.contains(col) {
                    continue;
                }
                let before = i.checked_sub(1).map_or(near.left, |p| list[p] + 1);
                let after = list.get(i + 1).copied().unwrap_or(u32::MAX);
                // Only a neighbour whose text runs this way is of interest.
                let reaches = col < cells.left && after > cells.left
                    || col > cells.right && before <= cells.right;
                if !inside && !reaches {
                    continue;
                }
                let f = Frame {
                    x: self.col_at(pane, col),
                    y,
                    w: f64::from(scaled(self.sizes.col(col), self.scale)),
                    h,
                };
                self.cell_text(pane, at, f, Some((before, after)));
            }
        }
    }

    /// The text of one cell in `f`. With `free`, the empty columns around,
    /// it may run over them.
    fn cell_text(&mut self, pane: &Pane, at: CellRef, f: Frame, free: Option<(u32, u32)>) {
        let (book, index, scale) = (self.book, self.index, self.scale);
        let clip = pane.clip();
        let effect = book.effect(index, at);
        let effect = effect.as_deref();
        let style = self.style(at);
        let mut shown = book.shown_with(index, at, effect);
        if matches!(*book.value_at(index, at), CellValue::Error(_)) {
            let instead = match self.sheet.page.errors {
                PrintErrors::Shown => None,
                PrintErrors::Blank => Some(""),
                PrintErrors::Dash => Some("--"),
                PrintErrors::NotAvailable => Some("#N/A"),
            };
            if let Some(text) = instead {
                shown.text = Some(text.to_owned());
            }
        }
        let align = match style.h_align {
            HAlign::General => shown.align,
            HAlign::Left | HAlign::Justify => Align::Left,
            HAlign::Center => Align::Center,
            HAlign::Right => Align::Right,
        };
        let ink = Ink {
            color: style.font_color.or(shown.color).unwrap_or(BLACK),
            underline: style.underline.then_some(style.underline_kind),
            strike: style.strike,
            script: style.script,
            wide: None,
        };
        let points = book.font_of(&style).1;
        let size = points * PER_POINT;
        let run = self.sizes.run(&style);
        let line = f64::from(scaled(crate::pages::line_height(points), scale));
        let pad = PAD * scale;
        let indent = match style.h_align {
            HAlign::Left | HAlign::Right => f64::from(style.indent) * 9.0 / PIXEL * scale,
            _ => 0.0,
        };
        let w = f.w - indent;
        let x = f.x + if align == Align::Right { 0.0 } else { indent };
        let top = |text_h: f64| match style.v_align {
            VAlign::Top => f.y,
            VAlign::Center => f.y + ((f.h - text_h) / 2.0).max(0.0),
            VAlign::Bottom => f.y + (f.h - text_h).max(0.0),
        };
        let mut icon_w = 0.0;
        if let Some(e) = effect {
            if let Some(icon) = &e.icon {
                let side = (size * scale * 0.95).min(f.h);
                let ix = match align {
                    Align::Center if e.hide_value => x + (w - side) / 2.0,
                    Align::Right if e.hide_value => x + w - side - pad,
                    _ => x + pad,
                };
                let place = Frame {
                    x: ix,
                    y: top(side),
                    w: side,
                    h: side,
                };
                if clip.meets(&place) {
                    self.icon(icon, place);
                }
                icon_w = side + pad / 2.0;
            }
            if e.hide_value {
                return;
            }
        }
        let whole = |k| crate::table_lines::whole_width(k, align == Align::Right, style.h_align);
        let ink = Ink {
            wide: ink
                .underline
                .is_some_and(whole)
                .then_some((x + pad, x + w - pad)),
            ..ink
        };
        let start = self.items.len();
        let text = shown.text.as_deref().unwrap_or("#");
        let dots = RunStyle {
            size: (f64::from(run.size) * PIXEL * scale) as f32,
            ..run
        };
        let tall = (line * PIXEL) as f32;
        if let Some(turned) = Turned::new(self.shaper, text, style.turn, dots, tall) {
            let cell = Frame { x, w, ..f };
            let color = self.color(ink.color);
            let pad = (pad * PIXEL) as f32;
            let given = (style.h_align != HAlign::General).then_some(align);
            let items = turned.draw(cell.area(), pad, given, style.v_align, color, &style);
            self.items.extend(items);
            let limit = match turned.slanted() {
                true => Frame {
                    y: f.y,
                    h: f.h,
                    ..clip
                },
                false => cell,
            };
            return self.cut(start, both(limit, clip));
        }
        let place = |tw: f64| match align {
            Align::Left => x + pad + icon_w,
            Align::Right => x + w - pad - tw,
            Align::Center => x + (w - tw) / 2.0,
        };
        let wide = |t: &ShapedText| f64::from(t.width) / PIXEL;
        if (style.wrap || style.h_align == HAlign::Justify)
            && let CellValue::Text(text) = &*book.value_at(index, at)
        {
            let room = (w - 2.0 * pad) / scale;
            let lines = self.sizes.lines(text, &style, room.max(1.0));
            let first = top(lines.len() as f64 * line);
            for (i, text) in lines.iter().enumerate() {
                let y = first + i as f64 * line;
                if y > f.y + f.h || y > clip.y + clip.h {
                    break;
                }
                let shaped = self.shape(text, run);
                self.text(shaped.clone(), place(wide(&shaped)), y, line, size, ink);
            }
            let whole = lines.len() as f64 * line <= f.h + 1.0 && clip.holds(&f);
            if !whole {
                self.cut(start, both(f, clip));
            }
            return;
        }
        let avail = w - 2.0 * pad - icon_w;
        let hashes = || {
            let one = size * scale * 0.5;
            "#".repeat(((avail / one).floor().max(1.0) as usize).min(255))
        };
        let is_number = shown.align == Align::Right;
        let mut run = run;
        let mut shaped = self.shape(&shown.text.clone().unwrap_or_else(hashes), run);
        let mut size = size;
        if style.shrink && shown.text.is_some() && wide(&shaped) > avail && avail > 0.0 {
            let less = avail / wide(&shaped) * 0.995;
            run.size = (f64::from(run.size) * less) as f32;
            size *= less;
            shaped = self.shape(shown.text.as_deref().unwrap_or_default(), run);
        }
        if let (Some(gap), Some(text)) = (shown.gap, &shown.text)
            && gap > 0
            && wide(&shaped) <= avail + 1.0
        {
            let (sign, number) = text.split_at(gap);
            let (sign, number) = (self.shape(sign, run), self.shape(number, run));
            let right = x + w - pad - wide(&number);
            self.text(sign, x + pad + icon_w, top(line), line, size, ink);
            self.text(number, right, top(line), line, size, ink);
            if !clip.holds(&f) {
                self.cut(start, both(f, clip));
            }
            return;
        }
        let room = avail + f64::from(NUMBER_MARGIN) * pad;
        if is_number && wide(&shaped) > room {
            let shorter = shown.general.and_then(|v| {
                (1..=11).rev().find_map(|n| {
                    let shaped = self.shape(&general_number(v, n)?, run);
                    (wide(&shaped) <= room).then_some(shaped)
                })
            });
            shaped = shorter.unwrap_or_else(|| self.shape(&hashes(), run));
        }
        let tw = wide(&shaped);
        let tx = place(tw);
        let (mut from, mut to) = (f.x, f.x + f.w);
        if let Some((before, after)) = free.filter(|_| !is_number && tw > avail) {
            let taken = |c: u32| {
                book.merge_at(
                    index,
                    CellRef {
                        row: at.row,
                        col: c,
                    },
                )
                .is_some()
            };
            let size = |c: u32| f64::from(scaled(self.sizes.col(c), scale));
            let mut next = at.col + 1;
            while tx + tw > to
                && next < after
                && next < ed_model::sheet_ops::MAX_COLS
                && !taken(next)
            {
                to += size(next);
                next += 1;
            }
            let mut prev = at.col;
            while tx < from && prev > before && !taken(prev - 1) {
                prev -= 1;
                from -= size(prev);
            }
        }
        let seen = Frame {
            x: from,
            w: to - from,
            ..f
        };
        let text = Frame {
            x: tx,
            y: top(line),
            w: tw,
            h: line,
        };
        if !clip.meets(&seen) || !clip.meets(&text) {
            return;
        }
        self.text(shaped, tx, text.y, line, size, ink);
        let limit = both(seen, clip);
        if !limit.holds(&text) {
            self.cut(start, limit);
        }
    }

    fn icon(&mut self, icon: &Icon, f: Frame) {
        let b = f.area();
        for part in crate::icons::outlines(icon) {
            let at = |&(x, y): &(f32, f32)| Point::new(b.x + b.w * x, b.y + b.h * y);
            let mut cmds: Vec<PathCmd> = Vec::with_capacity(part.points.len() + 1);
            for (i, p) in part.points.iter().enumerate() {
                cmds.push(match i {
                    0 => PathCmd::MoveTo(at(p)),
                    _ => PathCmd::LineTo(at(p)),
                });
            }
            if part.stroke.is_none() {
                cmds.push(PathCmd::Close);
            }
            let color = self.color(part.color);
            self.items.push(Item::Path {
                cmds,
                color,
                stroke: part.stroke.map(|s| s * b.w),
            });
        }
    }

    // ---- Charts, pictures and notes ----

    fn drawings(&mut self, pane: &Pane) {
        let sheet = self.sheet;
        let clip = pane.clip();
        let cells = pane.cells();
        for (i, d) in sheet.drawings.iter().enumerate() {
            if d.hidden {
                continue;
            }
            let zero = CellRef { row: 0, col: 0 };
            let (from, size) = match d.anchor {
                Anchor::Cells { from, .. } => (from, None),
                Anchor::Cell {
                    from,
                    width,
                    height,
                } => (from, Some((width, height))),
                Anchor::Sheet {
                    x,
                    y,
                    width,
                    height,
                } => (
                    Corner {
                        cell: zero,
                        dx: x,
                        dy: y,
                    },
                    Some((width, height)),
                ),
            };
            let end = self.sizes.drawing_end(&d.anchor);
            if from.cell.row > cells.bottom
                || from.cell.col > cells.right
                || end.row < cells.top
                || end.col < cells.left
            {
                continue;
            }
            let scale = self.scale;
            let dots = |emu: i64| emu.max(0) as f64 * PER_EMU * scale;
            let x = self.col_at(pane, from.cell.col) + dots(from.dx);
            let dy = dots(from.dy);
            let sizes = size.map(|(w, h)| (dots(w), dots(h)));
            let y = self.row_at(pane, from.cell.row) + dy;
            let (w, h) = match (sizes, d.anchor) {
                (Some(size), _) => size,
                (None, Anchor::Cells { to, .. }) => {
                    let right = self.col_at(pane, to.cell.col) + dots(to.dx);
                    let bottom = self.row_at(pane, to.cell.row) + dots(to.dy);
                    (right - x, bottom - y)
                }
                _ => continue,
            };
            let f = Frame { x, y, w, h };
            // A line may have no height.
            let least = match d.kind {
                DrawingKind::Shape(_) => w.max(h),
                _ => w.min(h),
            };
            if least < 1.0 || !clip.meets(&f) {
                continue;
            }
            let start = self.items.len();
            self.drawing(i, f);
            if !clip.holds(&f) {
                self.cut(start, clip);
            }
        }
    }

    fn drawing(&mut self, i: usize, f: Frame) {
        let area = f.area();
        let sheet = self.sheet;
        match &sheet.drawings[i].kind {
            DrawingKind::Other => {}
            DrawingKind::Shape(_) => {
                let s = self.scale as f32;
                let theme = &self.book.object_theme();
                let size = (area.w / s, area.h / s);
                let (list, media) =
                    crate::objects::print(&sheet.drawings[i], theme, size, self.shaper);
                let place = Scale {
                    s,
                    dx: area.x,
                    dy: area.y,
                };
                self.items.extend(place.items(&list.items));
                self.media
                    .extend(media.into_iter().map(|(key, m)| (key, m.bytes)));
            }
            DrawingKind::Picture(bytes) => self.picture(
                format!("sheet {} picture {i}", self.index),
                bytes.clone(),
                area,
            ),
            DrawingKind::Chart(_) => {
                let Some(chart) = self.book.chart(self.index, i) else {
                    return;
                };
                let date1904 = chart.date1904 || self.book.workbook().date1904;
                let format = |n: f64, code: &str| {
                    let shown = format_number(n, code, date1904).text;
                    shown.unwrap_or_else(|| ed_formula::number_to_text(n))
                };
                let options = Options {
                    format: &format,
                    theme: self.book.chart_theme(),
                    ..Options::default()
                };
                // Laid out as on the screen, then made smaller.
                let s = self.scale as f32;
                let drawn = ed_chart::draw(&chart, self.shaper, &options, area.w / s, area.h / s);
                let place = Scale {
                    s,
                    dx: area.x,
                    dy: area.y,
                };
                self.items.extend(place.items(&drawn.list.items));
            }
        }
    }

    fn picture(&mut self, media: String, bytes: Arc<[u8]>, rect: Area) {
        self.media.insert(media.clone(), bytes);
        self.items.push(Item::Image { rect, media });
    }

    /// The notes of a pane in boxes beside their cells.
    fn note_boxes(&mut self, pane: &Pane) {
        let sheet = self.sheet;
        let cells = pane.cells();
        for (at, note) in sheet.comments.range(cells.top_left()..) {
            if at.row > cells.bottom {
                break;
            }
            if !cells.contains(*at) {
                continue;
            }
            let f = Frame {
                x: self.col_at(pane, at.col + 1) + 90.0 * self.scale,
                y: (self.row_at(pane, at.row) - 60.0 * self.scale).max(pane.clip().y),
                w: NOTE.0 * self.scale,
                h: NOTE.1 * self.scale,
            };
            let from = self.items.len();
            self.items.push(Item::Rect {
                rect: f.area(),
                color: Color(if self.plain { 0xFFFF_FFFF } else { 0xFFFF_E1FF }),
            });
            self.outline(f, 5.0 * self.scale, BLACK);
            let style = Style {
                font_name: Some("Tahoma".into()),
                font_size: Some(9.0),
                ..Style::default()
            };
            let run = self.sizes.run(&style);
            let line = f64::from(scaled(crate::pages::line_height(9.0), self.scale));
            let room = (f.w / self.scale - 2.0 * PAD).max(1.0);
            let ink = Ink {
                color: BLACK,
                ..Ink::default()
            };
            let lines = self.sizes.lines(&note.text, &style, room);
            for (i, text) in lines.iter().enumerate() {
                let y = f.y + PAD * self.scale + i as f64 * line;
                if y > f.y + f.h {
                    break;
                }
                let shaped = self.shape(text, run);
                self.text(
                    shaped,
                    f.x + PAD * self.scale,
                    y,
                    line,
                    9.0 * PER_POINT,
                    ink,
                );
            }
            self.cut(from, f);
        }
    }

    /// A page with notes after the sheet.
    fn notes(&mut self, page: &NotePage) {
        self.scale = 1.0;
        let setup = &self.sheet.page;
        let (x0, y0) = (setup.margins.left * DOTS, setup.margins.top * DOTS);
        let style = Style::default();
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let points = self.book.default_font().1;
        let line = f64::from(crate::pages::line_height(points));
        let ink = Ink {
            color: BLACK,
            ..Ink::default()
        };
        for (i, (label, text)) in page.iter().enumerate() {
            let y = y0 + i as f64 * line;
            if let Some(label) = label {
                let shaped = self.shape(label, self.sizes.run(&bold));
                let x = x0 + crate::pages::NOTE_LABEL - 25.0 - f64::from(shaped.width) / PIXEL;
                self.text(shaped, x, y, line, points * PER_POINT, ink);
            }
            let shaped = self.shape(text, self.sizes.run(&style));
            self.text(
                shaped,
                x0 + crate::pages::NOTE_LABEL,
                y,
                line,
                points * PER_POINT,
                ink,
            );
        }
    }

    // ---- Headers and footers ----

    fn headers(&mut self, pages: &SheetPages, index: usize, about: &PageAbout) {
        let setup = &self.sheet.page;
        let first = about.first.unwrap_or(1);
        let first = setup.first_page.map_or(first, i64::from);
        let number = first + index as i64;
        let (texts, which) = setup.header.on_page(index, number);
        let texts = texts.clone();
        let total = about.total.unwrap_or(pages.count());
        self.scale = match setup.header.scale_with_sheet {
            true => pages.scale,
            false => 1.0,
        };
        let (w, h) = setup.page_size();
        let (w, h) = (w * PER_POINT, h * PER_POINT);
        let m = &setup.margins;
        let sides = match setup.header.align_with_margins {
            true => (m.left, m.right),
            false => (0.7, 0.7),
        };
        let (left, right) = (sides.0 * DOTS, w - sides.1 * DOTS);
        for (footer, text) in [(false, &texts.header), (true, &texts.footer)] {
            for (section, code) in Section::ALL.into_iter().zip(split(text)) {
                let place = PicturePlace {
                    pages: which,
                    footer,
                    section,
                };
                let lines = self.header_lines(&code, number, total, about, place);
                let all: f64 = lines.iter().map(|l| l.height).sum();
                let mut y = match footer {
                    false => m.header * DOTS,
                    true => h - m.footer * DOTS - all,
                };
                for line in lines {
                    let x = match section {
                        Section::Left => left,
                        Section::Center => (left + right - line.width) / 2.0,
                        Section::Right => right - line.width,
                    };
                    self.header_line(line, x, &mut y);
                }
            }
        }
    }

    fn header_line(&mut self, line: HeaderRow, mut x: f64, y: &mut f64) {
        for part in line.parts {
            match part {
                HeaderPart::Text {
                    shaped,
                    size,
                    rise,
                    ink,
                } => {
                    let wide = f64::from(shaped.width) / PIXEL;
                    // All of a line stand on one baseline.
                    let up = (line.descent - f64::from(shaped.descent) / PIXEL) + rise;
                    let h = f64::from(shaped.ascent + shaped.descent) / PIXEL;
                    let top = *y + line.height - h - up;
                    self.text(shaped, x, top, h, size, ink);
                    x += wide;
                }
                HeaderPart::Picture { key, data, w, h } => {
                    let f = Frame {
                        x,
                        y: *y + line.height - h,
                        w,
                        h,
                    };
                    self.picture(key, data, f.area());
                    x += w;
                }
            }
        }
        *y += line.height;
    }

    /// The lines of one section, shaped.
    fn header_lines(
        &self,
        code: &str,
        number: i64,
        total: usize,
        about: &PageAbout,
        place: PicturePlace,
    ) -> Vec<HeaderRow> {
        let wb = self.book.workbook();
        let now = self.book.now().serial(wb.date1904).unwrap_or(0.0);
        let date = |code: &str| {
            let text = format_number(now, code, wb.date1904).text;
            text.unwrap_or_default()
        };
        let (font, usual) = self.book.default_font();
        let mut rows = vec![HeaderRow::default()];
        for piece in pieces(code) {
            let look = &piece.look;
            let points = look.size.unwrap_or(usual).clamp(1.0, 409.0);
            let small = look.superscript || look.subscript;
            let drawn = if small { points * 0.65 } else { points };
            let text = match piece.content {
                Content::Text(t) => t,
                Content::Page(more) => (number + i64::from(more)).to_string(),
                Content::Pages => total.to_string(),
                Content::Date => date("m/d/yyyy"),
                Content::Time => date("h:mm AM/PM"),
                Content::File => about.file.clone(),
                Content::Path => about.folder.clone(),
                Content::Sheet => self.sheet.name.clone(),
                Content::Picture => {
                    if let Some(p) = self.sheet.page.header.pictures.get(&place)
                        && let Some(row) = rows.last_mut()
                    {
                        let (w, h) = (
                            p.width * PER_POINT * self.scale,
                            p.height * PER_POINT * self.scale,
                        );
                        row.width += w;
                        row.height = row.height.max(h);
                        row.parts.push(HeaderPart::Picture {
                            key: format!("sheet {} header {place:?}", self.index),
                            data: p.data.clone(),
                            w,
                            h,
                        });
                    }
                    continue;
                }
            };
            let style = Style {
                font_name: Some(look.font.clone().unwrap_or_else(|| font.to_owned())),
                font_size: Some(drawn),
                bold: look.bold,
                italic: look.italic,
                ..Style::default()
            };
            let run = self.sizes.run(&style);
            let ink = Ink {
                color: look.color.map_or(BLACK, |c| match c {
                    HeaderColor::Rgb(c) => c,
                    HeaderColor::Theme(i, tint) => {
                        tinted(wb.theme.0.get(i as usize).copied().unwrap_or(BLACK), tint)
                    }
                }),
                underline: match look.underline {
                    HeaderLine::None => None,
                    HeaderLine::Double => Some(UnderlineKind::Double),
                    _ => Some(UnderlineKind::Single),
                },
                strike: look.strike,
                ..Ink::default()
            };
            for (i, text) in text.split('\n').enumerate() {
                if i > 0 {
                    rows.push(HeaderRow::default());
                }
                let shaped = self.shape(text.trim_end_matches('\r'), run);
                let Some(row) = rows.last_mut() else { continue };
                let h = f64::from(crate::pages::line_height(points)) * self.scale;
                row.height = row.height.max(h);
                row.width += f64::from(shaped.width) / PIXEL;
                row.descent = row
                    .descent
                    .max(f64::from(shaped.descent) / PIXEL + 15.0 * self.scale);
                let em = points * PER_POINT * self.scale;
                let rise = match (look.superscript, look.subscript) {
                    (true, _) => em * 0.35,
                    (_, true) => -em * 0.12,
                    _ => 0.0,
                };
                if !text.is_empty() {
                    row.parts.push(HeaderPart::Text {
                        shaped,
                        size: drawn * PER_POINT,
                        rise,
                        ink,
                    });
                }
            }
        }
        if rows.len() == 1 && rows[0].parts.is_empty() {
            rows.clear();
        }
        rows
    }
}

/// One line of a header.
#[derive(Default)]
struct HeaderRow {
    parts: Vec<HeaderPart>,
    width: f64,
    height: f64,
    /// From the baseline to the bottom of the line.
    descent: f64,
}

enum HeaderPart {
    Text {
        shaped: ShapedText,
        size: f64,
        rise: f64,
        ink: Ink,
    },
    Picture {
        key: String,
        data: Arc<[u8]>,
        w: f64,
        h: f64,
    },
}

/// What two frames share.
fn both(a: Frame, b: Frame) -> Frame {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Frame {
        x,
        y,
        w: ((a.x + a.w).min(b.x + b.w) - x).max(0.0),
        h: ((a.y + a.h).min(b.y + b.h) - y).max(0.0),
    }
}

/// `from..to` without the gaps.
fn without(from: f64, to: f64, mut gaps: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in gaps {
        if a > at {
            out.push((at, a.min(to)));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

fn mix(c: u32, with: u32, part: f64) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (
            f64::from(c >> shift & 0xff),
            f64::from(with >> shift & 0xff),
        );
        ((a + (b - a) * part).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The color of a data bar on paper: that of its middle on the screen.
fn pale(c: u32) -> u32 {
    mix(c, 0xFFFFFF, 0.3)
}

fn tinted(c: u32, tint: f64) -> u32 {
    let to = if tint < 0.0 { BLACK } else { 0xFFFFFF };
    mix(c, to, tint.abs().min(1.0))
}
