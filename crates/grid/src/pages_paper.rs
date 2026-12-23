//! Page Layout view: where the pages are on which the cells are printed, and
//! which cells each of them has. Everything is in pixels at 96 to an inch and
//! at a zoom of 100%.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use ed_model::sheet::{PageSetup, Sheet};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};
use ed_text::Shaper;

use crate::book::Book;
use crate::pages::{DOTS, SheetPages, Sizes, divide, repeated, room, scaled};

/// Between two pages, and before the first one.
pub(crate) const GAP: f64 = 18.0;
const PIXEL: f64 = 96.0 / DOTS;
/// How many lines are measured at once beyond the printed ones.
const CHUNK: u32 = 2048;

/// Number, start and size of a line, from the start of its page.
pub(crate) type Placed = (u32, f64, f64);

/// The lines of a page along one axis.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct PageLines {
    /// Repeated from the start of the sheet.
    pub titles: Vec<Placed>,
    pub lines: Vec<Placed>,
}

impl PageLines {
    /// Where the first line starts and the last one ends.
    pub fn ends(&self) -> (f64, f64) {
        let first = self.lines.first().map_or(0.0, |l| l.1);
        (first, self.lines.last().map_or(first, |l| l.1 + l.2))
    }
}

/// The pages along one axis.
struct Bands {
    axis: Axis,
    /// Paper, and where its margins leave room.
    size: f64,
    start: f64,
    room: u32,
    center: bool,
    /// First and last line of each page, found as far as they were needed.
    spans: Vec<(u32, u32)>,
    /// The first line that no page has yet.
    next: u32,
    /// Where a page starts in any case.
    breaks: BTreeSet<u32>,
    /// The pages that are printed, when all are of one area.
    printed: Vec<(u32, u32)>,
    titles: Option<(u32, u32)>,
    lines: HashMap<usize, Rc<PageLines>>,
}

pub(crate) struct Paper {
    /// Version of the book and number of the sheet.
    pub key: (u64, usize),
    pub pages: Rc<SheetPages>,
    cols: Bands,
    rows: Bands,
}

impl Bands {
    fn last_line(&self) -> u32 {
        match self.axis {
            Axis::Rows => MAX_ROWS,
            Axis::Cols => MAX_COLS,
        }
    }

    fn measure(&self, sizes: &mut Sizes<'_>, first: u32, last: u32) -> Vec<(u32, u32)> {
        match self.axis {
            Axis::Rows => sizes.rows(first..=last),
            Axis::Cols => sizes.cols(first, last),
        }
    }

    /// Finds more pages until `enough` of them are known, or all.
    fn find(&mut self, sizes: &mut Sizes<'_>, scale: f64, enough: impl Fn(&Self) -> bool) {
        let all = self.last_line();
        let titles = self
            .titles
            .map_or(Vec::new(), |(a, b)| self.measure(sizes, a, b));
        let mut chunk = CHUNK;
        while self.next < all && !enough(self) {
            let first = self.printed.first().map(|p| p.0);
            if first == Some(self.next) {
                self.next = self.printed.last().map_or(all, |p| p.1 + 1);
                self.spans.append(&mut self.printed);
                continue;
            }
            // Up to the next page that is known, or to the end of the sheet.
            let stop = first.filter(|f| *f > self.next).unwrap_or(all);
            let end = self.next.saturating_add(chunk).min(stop);
            let lines = self.measure(sizes, self.next, end - 1);
            let mut found = divide(&lines, &titles, self.room, scale, Some(&self.breaks));
            if end < stop {
                // The last one may go on.
                match found.pop() {
                    Some(_) if found.is_empty() => {
                        chunk = chunk.saturating_mul(2);
                        continue;
                    }
                    Some((next, _)) => self.next = next,
                    None => self.next = end,
                }
            } else {
                self.next = end;
            }
            self.spans.extend(found);
        }
    }

    fn page_lines(&mut self, sizes: &mut Sizes<'_>, scale: f64, page: usize) -> Rc<PageLines> {
        if let Some(lines) = self.lines.get(&page) {
            return lines.clone();
        }
        let Some(&(first, last)) = self.spans.get(page) else {
            return Rc::default();
        };
        let titles = repeated(self.titles, first);
        let titles = titles.map_or(Vec::new(), |(a, b)| self.measure(sizes, a, b));
        let lines = self.measure(sizes, first, last);
        let size = |l: &(u32, u32)| f64::from(scaled(l.1, scale));
        let used: f64 = titles.iter().chain(&lines).map(size).sum();
        let free = (f64::from(self.room) - used).max(0.0) / 2.0;
        let mut at = self.start * DOTS / 96.0 + if self.center { free } else { 0.0 };
        let mut place = |lines: &[(u32, u32)]| -> Vec<Placed> {
            let mut out = Vec::with_capacity(lines.len());
            for l in lines {
                let size = size(l);
                out.push((l.0, at * PIXEL, size * PIXEL));
                at += size;
            }
            out
        };
        let lines = Rc::new(PageLines {
            titles: place(&titles),
            lines: place(&lines),
        });
        // As many as a window shows, and some to go back to.
        if self.lines.len() > 400 {
            self.lines.clear();
        }
        self.lines.insert(page, lines.clone());
        lines
    }
}

impl Paper {
    pub fn new(
        key: (u64, usize),
        setup: &PageSetup,
        pages: Rc<SheetPages>,
        sizes: &Sizes<'_>,
    ) -> Self {
        let (w, h) = setup.page_size();
        let (across, down) = room(setup);
        let m = &setup.margins;
        let (above, side) = match setup.headings {
            true => {
                let last = pages.areas.iter().map(|a| a.range.bottom).max();
                sizes.headings(last.unwrap_or(0))
            }
            false => (0, 0),
        };
        let (above, side) = (scaled(above, pages.scale), scaled(side, pages.scale));
        let band = |axis| {
            let rows = axis == Axis::Rows;
            let (points, margin, headings, room) = match rows {
                true => (h, m.top, above, down),
                false => (w, m.left, side, across),
            };
            let mut breaks = match setup.fit.on {
                true => BTreeSet::new(),
                false => setup.breaks(axis).clone(),
            };
            let spans = |a: &crate::pages::PageArea| match rows {
                true => a.rows.clone(),
                false => a.cols.clone(),
            };
            let mut printed = match pages.areas.as_slice() {
                [one] => spans(one),
                _ => Vec::new(),
            };
            for a in &pages.areas {
                let spans = spans(a);
                breaks.extend(spans.iter().map(|s| s.0));
                breaks.extend(spans.last().map(|s| s.1 + 1).filter(|_| !pages.all));
            }
            // Without a print area the last page goes on with what is empty
            // below, as in Excel.
            if pages.all {
                printed.pop();
            }
            Bands {
                axis,
                size: points * 96.0 / 72.0,
                start: margin * 96.0 + f64::from(headings) * PIXEL,
                room: room.saturating_sub(headings),
                center: if rows { setup.center_y } else { setup.center_x },
                spans: Vec::new(),
                next: 0,
                breaks,
                printed,
                titles: if rows {
                    pages.titles.rows
                } else {
                    pages.titles.cols
                },
                lines: HashMap::new(),
            }
        };
        Paper {
            key,
            cols: band(Axis::Cols),
            rows: band(Axis::Rows),
            pages,
        }
    }

    fn bands(&self, axis: Axis) -> &Bands {
        match axis {
            Axis::Rows => &self.rows,
            Axis::Cols => &self.cols,
        }
    }

    fn bands_mut(&mut self, axis: Axis) -> &mut Bands {
        match axis {
            Axis::Rows => &mut self.rows,
            Axis::Cols => &mut self.cols,
        }
    }

    /// Width of the paper, or its height for rows.
    pub fn size(&self, axis: Axis) -> f64 {
        self.bands(axis).size
    }

    /// From the start of one page to the start of the next.
    pub fn pitch(&self, axis: Axis) -> f64 {
        self.size(axis) + GAP
    }

    /// Where a page starts.
    pub fn page_start(&self, axis: Axis, page: usize) -> f64 {
        page as f64 * self.pitch(axis) + GAP
    }

    /// First and last line of a page that was found.
    pub fn span(&self, axis: Axis, page: usize) -> Option<(u32, u32)> {
        self.bands(axis).spans.get(page).copied()
    }

    /// The page behind `end` as the place where no more are needed. How many
    /// there are, when that is all.
    pub fn find_to(&mut self, sizes: &mut Sizes<'_>, axis: Axis, end: f64) -> Option<usize> {
        let scale = self.pages.scale;
        let pages = (end.max(0.0) / self.pitch(axis)) as usize + 2;
        let bands = self.bands_mut(axis);
        bands.find(sizes, scale, |b| b.spans.len() > pages);
        (bands.next >= bands.last_line()).then_some(bands.spans.len())
    }

    /// The page that shows a line; for a hidden one the page after it.
    pub fn page_of(&mut self, sizes: &mut Sizes<'_>, axis: Axis, line: u32) -> usize {
        let scale = self.pages.scale;
        let bands = self.bands_mut(axis);
        bands.find(sizes, scale, |b| b.next > line);
        let page = bands.spans.partition_point(|s| s.1 < line);
        page.min(bands.spans.len().saturating_sub(1))
    }

    pub fn lines(&mut self, sizes: &mut Sizes<'_>, axis: Axis, page: usize) -> Rc<PageLines> {
        let scale = self.pages.scale;
        self.bands_mut(axis).page_lines(sizes, scale, page)
    }

    /// Start and end of a line in the whole view.
    pub fn place(&mut self, sizes: &mut Sizes<'_>, axis: Axis, line: u32) -> (usize, f64, f64) {
        let page = self.page_of(sizes, axis, line);
        let lines = self.lines(sizes, axis, page);
        let from = self.page_start(axis, page);
        let i = lines.lines.partition_point(|l| l.0 < line);
        match lines.lines.get(i).or(lines.lines.last()) {
            Some(l) => (page, from + l.1, from + l.1 + l.2),
            None => (page, from, from),
        }
    }

    /// The size of a line that was placed before.
    pub fn known(&self, axis: Axis, line: u32) -> Option<f64> {
        let bands = self.bands(axis);
        let page = bands.spans.partition_point(|s| s.1 < line);
        let lines = &bands.lines.get(&page)?.lines;
        let i = lines.binary_search_by_key(&line, |l| l.0).ok()?;
        Some(lines[i].2)
    }

    /// The number of the printed page that two pages of rows and columns
    /// make, counted from 0.
    pub fn printed(&self, row: usize, col: usize) -> Option<usize> {
        let (rows, cols) = (self.span(Axis::Rows, row)?, self.span(Axis::Cols, col)?);
        self.pages.page_of(ed_model::sheet::CellRef {
            row: rows.0,
            col: cols.0,
        })
    }
}

/// Measures the lines of a sheet; it is made anew for every question, since
/// it holds on to the book.
pub(crate) fn sizes<'a>(book: &'a Book, sheet: &'a Sheet, shaper: &'a dyn Shaper) -> Sizes<'a> {
    Sizes::new(book, sheet, shaper)
}

#[cfg(test)]
#[path = "pages_paper_tests.rs"]
mod tests;
