//! Divides a sheet into pages, with the breaks where Excel has them.
//!
//! Excel measures in dots of the printer. We take 600 to an inch, what
//! nearly every printer has, so that a page always holds the same rows.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::RangeInclusive;

use ed_model::sheet::{
    Anchor, Borders, CellRange, CellRef, CellValue, Corner, HAlign, PageSetup, PrintComments,
    PrintTitles, Sheet, Style, StyleId, Turn,
};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};
use ed_text::{RunStyle, Shaper, StyledRun};

use crate::book::Book;
use crate::nav::{Rect, has_content};
use crate::table_turn::Turned;

/// Dots to an inch.
pub const DOTS: f64 = 600.0;
const PER_POINT: f64 = DOTS / 72.0;
const PER_EMU: f64 = DOTS / 914_400.0;
/// Space at each side of a cell's text, 3 pixels.
pub(crate) const PAD: f64 = 19.0;
/// Rows that Excel makes as high as their text are this much lower on paper
/// than on a screen with 96 dots to an inch.
const ROW_ON_PAPER: f64 = 0.968;
const MAX_ROW: f64 = 409.5 * PER_POINT;

/// A row or column that is not hidden: its number and its size in dots.
type Line = (u32, u32);
/// First and last row or column.
type Span = (u32, u32);

/// The pages of one sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetPages {
    /// 1 is full size.
    pub scale: f64,
    /// Areas start on pages of their own.
    pub areas: Vec<PageArea>,
    /// All that is used is printed: there is no print area.
    pub all: bool,
    pub titles: PrintTitles,
    /// Across the sheet first, then down.
    pub across: bool,
    /// Pages with the notes of the sheet, after all others.
    pub notes: Vec<NotePage>,
}

/// The lines of a page with notes: a label in bold and what it says.
pub type NotePage = Vec<(Option<&'static str>, String)>;

/// Where the texts beside the labels start.
pub(crate) const NOTE_LABEL: f64 = 421.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PageArea {
    pub range: Rect,
    /// The rows of each page, from the top.
    pub rows: Vec<Span>,
    pub cols: Vec<Span>,
}

/// One page of a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetPage {
    pub cells: Rect,
    /// Rows and columns repeated above and left of the cells.
    pub title_rows: Option<Span>,
    pub title_cols: Option<Span>,
}

impl PageArea {
    fn count(&self) -> usize {
        self.rows.len() * self.cols.len()
    }
}

impl SheetPages {
    pub fn count(&self) -> usize {
        self.cell_pages() + self.notes.len()
    }

    /// Those that show cells.
    pub fn cell_pages(&self) -> usize {
        self.areas.iter().map(PageArea::count).sum()
    }

    pub fn page(&self, mut index: usize) -> Option<SheetPage> {
        let area = self.areas.iter().find(|a| {
            let here = index < a.count();
            index -= if here { 0 } else { a.count() };
            here
        })?;
        let (row, col) = match self.across {
            true => (index / area.cols.len(), index % area.cols.len()),
            false => (index % area.rows.len(), index / area.rows.len()),
        };
        let ((top, bottom), (left, right)) = (area.rows[row], area.cols[col]);
        Some(SheetPage {
            cells: Rect {
                top,
                left,
                bottom,
                right,
            },
            title_rows: repeated(self.titles.rows, top),
            title_cols: repeated(self.titles.cols, left),
        })
    }

    /// The page that shows a cell, and the area it is in.
    pub fn page_of(&self, at: CellRef) -> Option<usize> {
        let mut before = 0;
        for a in &self.areas {
            let find = |spans: &[Span], i| {
                let at = spans.partition_point(|s| s.1 < i);
                spans.get(at).is_some_and(|s| s.0 <= i).then_some(at)
            };
            if let (Some(row), Some(col)) = (find(&a.rows, at.row), find(&a.cols, at.col)) {
                let place = match self.across {
                    true => row * a.cols.len() + col,
                    false => col * a.rows.len() + row,
                };
                return Some(before + place);
            }
            before += a.count();
        }
        None
    }
}

/// The titles above a page that starts at `start`.
pub(crate) fn repeated(titles: Option<Span>, start: u32) -> Option<Span> {
    titles
        .filter(|t| t.0 < start)
        .map(|t| (t.0, t.1.min(start - 1)))
}

/// Sizes of the lines of a sheet on paper, at full size.
pub(crate) struct Sizes<'a> {
    book: &'a Book,
    sheet: &'a Sheet,
    shaper: &'a dyn Shaper,
    /// Of the widest digit of the workbook's font.
    digit: f64,
    /// The width of a column that says nothing, in digits.
    usual: f64,
    styles: HashMap<StyleId, StyleSize>,
}

#[derive(Clone, Copy)]
struct StyleSize {
    line: u32,
    wraps: bool,
    /// Something of it shows without a text.
    seen: bool,
}

/// The height of a row with this font size.
pub(crate) fn line_height(points: f64) -> u32 {
    let pixels = (points * 96.0 / 72.0 * 1.2207).round() + 2.0;
    (pixels * DOTS / 96.0 * ROW_ON_PAPER).round() as u32
}

/// The height of a row with text in this font.
fn row_height((name, points): (&str, f64)) -> u32 {
    let pixels = f64::from(crate::fonts::row_px(name, points));
    (pixels * DOTS / 96.0 * ROW_ON_PAPER).round() as u32
}

/// How a font of `points` is shaped, its size in dots.
pub(crate) fn run_style(shaper: &dyn Shaper, name: &str, points: f64, style: &Style) -> RunStyle {
    RunStyle {
        family: shaper.match_font(name).family,
        bold: style.bold,
        italic: style.italic,
        ..RunStyle::new((points * PER_POINT) as f32 * style.script.scale())
    }
}

impl<'a> Sizes<'a> {
    pub fn new(book: &'a Book, sheet: &'a Sheet, shaper: &'a dyn Shaper) -> Self {
        let (name, points) = book.default_font();
        let style = run_style(shaper, name, points.round(), &Style::default());
        let size = (points * PER_POINT).round() as f32;
        let run = StyledRun {
            len: 1,
            style: RunStyle { size, ..style },
        };
        let digit = shaper.shape_runs("0", &[run]).width.round().max(1.0);
        Sizes {
            book,
            sheet,
            shaper,
            digit: f64::from(digit),
            usual: crate::fonts::default_width(name, points),
            styles: HashMap::new(),
        }
    }

    pub fn col(&self, col: u32) -> u32 {
        if self.sheet.hidden_cols.contains(col) {
            return 0;
        }
        let width = self.sheet.col_widths.get(&col);
        (width.copied().unwrap_or(self.usual).clamp(0.0, 256.0) * self.digit).round() as u32
    }

    /// The heading above the columns, and the one left of rows up to `last`.
    pub fn headings(&self, last: u32) -> (u32, u32) {
        let digits = f64::from((last + 1).ilog10() + 1).max(3.0);
        let side = digits * self.digit + 32.0;
        (row_height(self.book.default_font()), side as u32)
    }

    fn style(&mut self, id: StyleId) -> StyleSize {
        let book = self.book;
        *self.styles.entry(id).or_insert_with(|| {
            let style = book.style(id);
            StyleSize {
                line: row_height(book.font_of(style)),
                wraps: style.wrap || style.h_align == HAlign::Justify,
                seen: style.shown_fill().is_some() || style.borders != Borders::default(),
            }
        })
    }

    /// The rows of a stretch that are not hidden.
    pub fn rows(&mut self, rows: RangeInclusive<u32>) -> Vec<Line> {
        let sheet = self.sheet;
        let (first, last) = (*rows.start(), *rows.end());
        let usual = {
            let ids: HashSet<_> = sheet.col_styles.values().copied().collect();
            let usual = self.style(StyleId::default()).line;
            ids.into_iter()
                .map(|id| self.style(id).line)
                .fold(usual, u32::max)
        };
        let mut heights = vec![usual; (last - first + 1) as usize];
        for (row, id) in sheet.row_styles.range(first..=last) {
            heights[(row - first) as usize] = self.style(*id).line;
        }
        let from = CellRef { row: first, col: 0 };
        let to = CellRef {
            row: last,
            col: MAX_COLS,
        };
        let given = |row| sheet.row_heights.contains(row) || sheet.hidden_rows.contains(row);
        for (at, cell) in sheet.cells.range(from..=to) {
            let style = self.style(cell.style);
            let height = &mut heights[(at.row - first) as usize];
            *height = (*height).max(style.line);
            let look = self.book.style(cell.style);
            if look.turn != Turn::Level && !given(at.row) {
                let merged = self.book.merges_in(self.index(), Rect::cell(*at)).next();
                let text = self.book.shown(self.index(), *at).text;
                if let (None, Some(text)) = (merged, text) {
                    let (run, line) = (self.run(look), style.line as f32);
                    let turned = Turned::new(self.shaper, &text, look.turn, run, line);
                    *height = (*height).max(turned.map_or(0, |t| t.h.ceil() as u32 + 4));
                }
                continue;
            }
            if style.wraps
                && let CellValue::Text(text) = &cell.value
                && !given(at.row)
                && self
                    .book
                    .merges_in(self.index(), Rect::cell(*at))
                    .next()
                    .is_none()
            {
                let style_of = self.book.style(cell.style);
                let room = f64::from(self.col(at.col)) - 2.0 * PAD;
                let lines = self.lines(text, style_of, room).len() as u32;
                *height = (*height).max(lines.max(1) * style.line);
            }
        }
        for run in sheet.row_heights.runs() {
            if run.last < first || run.first > last {
                continue;
            }
            let height = (run.value * PER_POINT).round() as u32;
            let (a, b) = (run.first.max(first) - first, run.last.min(last) - first);
            heights[a as usize..=b as usize].fill(height);
        }
        let mut hidden = sheet.hidden_rows.runs().iter().peekable();
        (first..)
            .zip(heights)
            .filter(|(row, _)| {
                while hidden.next_if(|h| h.last < *row).is_some() {}
                hidden.peek().is_none_or(|h| h.first > *row)
            })
            .map(|(row, h)| (row, f64::from(h).min(MAX_ROW) as u32))
            .collect()
    }

    fn index(&self) -> usize {
        let sheets = &self.book.workbook().sheets;
        let here = sheets.iter().position(|s| std::ptr::eq(s, self.sheet));
        here.unwrap_or_default()
    }

    pub fn cols(&self, first: u32, last: u32) -> Vec<Line> {
        (first..=last)
            .map(|c| (c, self.col(c)))
            .filter(|c| c.1 > 0)
            .collect()
    }

    /// The style of a cell's text, ready to shape.
    pub fn run(&self, style: &Style) -> RunStyle {
        let (name, points) = self.book.font_of(style);
        run_style(self.shaper, name, points, style)
    }

    pub fn width(&self, text: &str, run: RunStyle) -> f64 {
        let run = StyledRun {
            len: text.len(),
            style: run,
        };
        f64::from(self.shaper.shape_runs(text, &[run]).width)
    }

    /// Breaks a text at its line ends and where it is wider than `room`.
    pub fn lines<'t>(&self, text: &'t str, style: &Style, room: f64) -> Vec<&'t str> {
        let style = self.run(style);
        let mut out = Vec::new();
        for text in text.split('\n').map(|t| t.trim_end_matches('\r')) {
            let run = StyledRun {
                len: text.len(),
                style,
            };
            let shaped = self.shaper.shape_runs(text, &[run]);
            if f64::from(shaped.width) <= room {
                out.push(text);
                continue;
            }
            let end = |at: usize| {
                let i = shaped.clusters.partition_point(|c| c.text.start < at);
                shaped.clusters.get(i).map_or(shaped.width, |c| c.x)
            };
            let breaks = self.shaper.line_breaks(text);
            let (mut start, mut last) = (0, 0);
            let fits = |from: usize, to: usize| {
                let to = from + text[from..to].trim_end().len();
                f64::from(end(to) - end(from)) <= room
            };
            for &at in &breaks {
                if fits(start, at) {
                    last = at;
                    continue;
                }
                if last > start {
                    out.push(text[start..last].trim_end());
                    start = last;
                }
                // A word wider than the cell breaks anywhere.
                for c in &shaped.clusters {
                    let (from, to) = (c.text.start, c.text.end);
                    if from > start && to <= at && !fits(start, to) {
                        out.push(&text[start..from]);
                        start = from;
                    }
                }
                last = at;
            }
            out.push(text[start..].trim_end());
        }
        out
    }

    /// The part of the sheet that shows something, from the first cell on.
    /// `None` when there is nothing.
    fn used(&mut self) -> Option<Rect> {
        let (book, sheet, index) = (self.book, self.sheet, self.index());
        let mut end: Option<(u32, u32)> = None;
        let mut grow = |row: u32, col: u32| {
            let (r, c) = end.unwrap_or((0, 0));
            end = Some((r.max(row), c.max(col)));
        };
        for (at, cell) in &sheet.cells {
            if has_content(cell) || self.style(cell.style).seen {
                grow(at.row, at.col);
            }
        }
        for (col, id) in &sheet.col_styles {
            if self.style(*id).seen {
                grow(0, *col);
            }
        }
        for (row, id) in &sheet.row_styles {
            if self.style(*id).seen {
                grow(*row, 0);
            }
        }
        for a in book.arrays_in(index, Rect::whole_sheet()) {
            grow(a.bottom, a.right);
        }
        for r in sheet
            .merges
            .iter()
            .chain(sheet.tables.iter().map(|t| &t.range))
        {
            grow(r.bottom, r.right);
        }
        for d in &sheet.drawings {
            let to = self.drawing_end(&d.anchor);
            grow(to.row, to.col);
        }
        let (bottom, right) = end?;
        Some(Rect {
            top: 0,
            left: 0,
            bottom,
            right: self.text_end(right),
        })
    }

    /// The last column that a text runs into, where it is past `right`.
    fn text_end(&self, right: u32) -> u32 {
        let mut starts = vec![0.0];
        for c in 0..=right {
            starts.push(starts[c as usize] + f64::from(self.col(c)));
        }
        let mut far = starts[right as usize + 1];
        let mut cells = self.sheet.cells.iter().peekable();
        while let Some((at, cell)) = cells.next() {
            // Only the last cell of a row has free cells beside it.
            let last = cells.peek().is_none_or(|(next, _)| next.row != at.row);
            let CellValue::Text(text) = &cell.value else {
                continue;
            };
            let style = self.book.style(cell.style);
            let left = matches!(style.h_align, HAlign::General | HAlign::Left);
            if !last || !left || style.wrap {
                continue;
            }
            let from = starts[at.col as usize] + PAD;
            let em = self.book.font_of(style).1 * PER_POINT;
            // No letter is wider than this; most texts end far before.
            if from + text.chars().count() as f64 * em * 1.5 > far {
                far = far.max(from + self.width(text, self.run(style)));
            }
        }
        let mut col = right;
        let mut at = starts[right as usize + 1];
        while at < far && col + 1 < MAX_COLS {
            col += 1;
            at += f64::from(self.col(col));
        }
        col
    }

    /// The last cell that a drawing touches.
    pub fn drawing_end(&mut self, anchor: &Anchor) -> CellRef {
        let (from, width, height) = match *anchor {
            Anchor::Cells { to, .. } => return to.cell,
            Anchor::Cell {
                from,
                width,
                height,
            } => (from, width, height),
            Anchor::Sheet {
                x,
                y,
                width,
                height,
            } => {
                let corner = Corner {
                    cell: CellRef { row: 0, col: 0 },
                    dx: x,
                    dy: y,
                };
                (corner, width, height)
            }
        };
        let mut x = (from.dx.max(0) as f64 + width.max(0) as f64) * PER_EMU;
        let mut y = (from.dy.max(0) as f64 + height.max(0) as f64) * PER_EMU;
        let mut at = from.cell;
        x -= f64::from(self.col(at.col));
        while x > 0.0 && at.col + 1 < MAX_COLS {
            at.col += 1;
            x -= f64::from(self.col(at.col));
        }
        // Rows in stretches: a drawing far down is rare, but there are.
        while y > 0.0 && at.row + 1 < MAX_ROWS {
            let last = (at.row + 255).min(MAX_ROWS - 1);
            for (row, h) in self.rows(at.row..=last) {
                at.row = row;
                y -= f64::from(h);
                if y <= 0.0 {
                    return at;
                }
            }
            at.row = last;
        }
        at
    }
}

/// `size` of a line at a scale.
pub(crate) fn scaled(size: u32, scale: f64) -> u32 {
    (f64::from(size) * scale).round() as u32
}

/// Divides lines into pages of `room` dots.
pub(crate) fn divide(
    lines: &[Line],
    titles: &[Line],
    room: u32,
    scale: f64,
    by_hand: Option<&BTreeSet<u32>>,
) -> Vec<Span> {
    let mut out = Vec::new();
    let mut breaks = by_hand.into_iter().flatten().copied().peekable();
    let mut page: Option<(Span, u32)> = None;
    for &(line, size) in lines {
        let size = scaled(size, scale);
        let mut by_hand = false;
        while breaks.next_if(|b| *b <= line).is_some() {
            by_hand = true;
        }
        if let Some((span, left)) = &mut page
            && !by_hand
            && size <= *left
        {
            span.1 = line;
            *left -= size;
            continue;
        }
        out.extend(page.take().map(|p| p.0));
        let above = titles.iter().take_while(|t| t.0 < line);
        let above: u32 = above.map(|t| scaled(t.1, scale)).sum();
        page = Some((
            (line, line),
            room.saturating_sub(above).saturating_sub(size),
        ));
    }
    out.extend(page.map(|p| p.0));
    out
}

/// Room for cells on a page, across and down, in dots.
pub fn room(page: &PageSetup) -> (u32, u32) {
    let (w, h) = page.page_size();
    let m = &page.margins;
    let dots = |points: f64, a: f64, b: f64| ((points / 72.0 - a - b) * DOTS).max(1.0) as u32;
    // The line at the right edge needs a dot: Excel does not fill 4120 of
    // 4120.6 dots.
    (
        dots(w, m.left, m.right).saturating_sub(1),
        dots(h, m.top, m.bottom),
    )
}

/// Lines of one area, ready to be divided.
struct Measured {
    range: Rect,
    rows: Vec<Line>,
    cols: Vec<Line>,
}

impl Book {
    /// How the sheet is divided into pages. Without pages there is nothing
    /// to print.
    pub fn pages(&self, sheet: usize, shaper: &dyn Shaper) -> SheetPages {
        match self.sheet(sheet) {
            Some(s) => self.pages_with(sheet, &s.page, shaper),
            None => SheetPages::default(),
        }
    }

    /// The pages as they would be with another page setup.
    pub fn pages_with(&self, sheet: usize, page: &PageSetup, shaper: &dyn Shaper) -> SheetPages {
        let Some(s) = self.sheet(sheet) else {
            return SheetPages::default();
        };
        let wb = self.workbook();
        let area = wb.print_area(sheet).unwrap_or_default();
        let all = area.is_empty();
        let mut sizes = Sizes::new(self, s, shaper);
        let used = sizes.used();
        let areas: Vec<Rect> = match area.is_empty() {
            true => used.into_iter().collect(),
            // Of whole rows and columns only what is used.
            false => area.into_iter().map(|r| cut(r, used)).collect(),
        };
        let titles = wb.print_titles(sheet);
        let title_rows = titles.rows.map_or(Vec::new(), |(a, b)| sizes.rows(a..=b));
        let title_cols = titles.cols.map_or(Vec::new(), |(a, b)| sizes.cols(a, b));
        let measured: Vec<Measured> = areas
            .into_iter()
            .map(|range| Measured {
                range,
                rows: sizes.rows(range.top..=range.bottom),
                cols: sizes.cols(range.left, range.right),
            })
            .collect();
        let room = room(page);
        let divided = |scale: f64, by_hand: bool| -> Vec<PageArea> {
            let breaks = |axis| by_hand.then_some(page.breaks(axis));
            let areas = measured.iter().map(|m| {
                let (above, side) = match page.headings {
                    true => sizes.headings(m.range.bottom),
                    false => (0, 0),
                };
                let across = room.0.saturating_sub(scaled(side, scale));
                let down = room.1.saturating_sub(scaled(above, scale));
                PageArea {
                    range: m.range,
                    rows: divide(&m.rows, &title_rows, down, scale, breaks(Axis::Rows)),
                    cols: divide(&m.cols, &title_cols, across, scale, breaks(Axis::Cols)),
                }
            });
            areas.filter(|a| a.count() > 0).collect()
        };
        let percent = match page.fit.on {
            true => fitting(page, |scale| divided(scale, false)),
            false => page.scale,
        };
        let scale = f64::from(percent) / 100.0;
        let notes = match page.comments {
            PrintComments::AtEnd => notes(s, &sizes, room),
            _ => Vec::new(),
        };
        SheetPages {
            scale,
            // Excel leaves breaks by hand out when it fits a sheet.
            areas: divided(scale, !page.fit.on),
            all,
            titles,
            across: page.across,
            notes,
        }
    }
}

/// The notes of a sheet as Excel lists them: the cell, the text, and a line
/// free after each.
fn notes(sheet: &Sheet, sizes: &Sizes<'_>, room: (u32, u32)) -> Vec<NotePage> {
    let style = Style::default();
    let wide = (f64::from(room.0) - NOTE_LABEL).max(1.0);
    let line = line_height(sizes.book.default_font().1).max(1);
    let most = (room.1 / line).max(3) as usize;
    let mut out: Vec<NotePage> = Vec::new();
    let mut page = NotePage::new();
    for (at, note) in &sheet.comments {
        let lines = sizes.lines(&note.text, &style, wide);
        // One that fits on a page is not torn apart.
        if !page.is_empty() && page.len() + lines.len() + 1 > most {
            out.push(std::mem::take(&mut page));
        }
        page.push((Some("Cell:"), crate::nav::cell_name(*at)));
        for (i, text) in lines.into_iter().enumerate() {
            if page.len() >= most {
                out.push(std::mem::take(&mut page));
            }
            page.push(((i == 0).then_some("Comment:"), text.to_owned()));
        }
        page.push((None, String::new()));
    }
    if !page.is_empty() {
        out.push(page);
    }
    out
}

/// The largest scale in percent, 100 at most, with no more pages than asked.
fn fitting(page: &PageSetup, divided: impl Fn(f64) -> Vec<PageArea>) -> u16 {
    let fits = |percent: u16| {
        let areas = divided(f64::from(percent) / 100.0);
        let wide = areas.iter().map(|a| a.cols.len()).max().unwrap_or(0);
        let tall: usize = areas.iter().map(|a| a.rows.len()).sum();
        let within = |count: usize, most: u16| most == 0 || count <= usize::from(most);
        within(wide, page.fit.wide) && within(tall, page.fit.tall)
    };
    let (mut low, mut high) = (ed_model::sheet::MIN_PRINT_SCALE, 100);
    while low < high {
        let middle = (low + high).div_ceil(2);
        match fits(middle) {
            true => low = middle,
            false => high = middle - 1,
        }
    }
    low
}

fn cut(range: CellRange, used: Option<Rect>) -> Rect {
    let mut r = Rect::from(range);
    let used = used.unwrap_or(Rect::cell(r.top_left()));
    if r.bottom == MAX_ROWS - 1 {
        r.bottom = used.bottom.max(r.top);
    }
    if r.right == MAX_COLS - 1 {
        r.right = used.right.max(r.left);
    }
    r
}
