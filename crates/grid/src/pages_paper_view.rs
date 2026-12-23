//! Page Layout view: the cells on their pages, with margins, headers and
//! footers, as they are printed.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use ed_model::doc::Media;
use ed_model::sheet::{CellRef, SheetViewKind};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};
use ed_render::Scale;
use gpui::{BorderStyle, Bounds, Pixels, Point, Window, point, px, quad, rgba, size};

use crate::dots::Dots;
use crate::objects::MediaMap;
use crate::pages::Sizes;
use crate::pages_draw::PageAbout;
use crate::pages_header::boxes;
use crate::pages_paper::{GAP, Paper, sizes};
use crate::paint::{Draw, Layout, color, plain_line, rect_quad};
use crate::view::{HEADER_H, SheetView, theme};

const DESK: u32 = 0xE4E4E4;
const PAPER_EDGE: u32 = 0xC6C6C6;
const SHADOW: u32 = 0x0000_0018;
/// Paper that would not be printed, since nothing is on it.
const UNUSED: u32 = 0xF6F6F6;
const HINT: u32 = 0x7A7A_7AFF;

/// A drawn header and footer: at what zoom, and its pictures.
type Header = (f32, Rc<ed_render::DisplayList>, Rc<MediaMap>);

/// What the view keeps for its pages.
#[derive(Default)]
pub(crate) struct PaperView {
    paper: Option<Paper>,
    /// What is at the top left corner of the window, at 100%.
    at: (f64, f64),
    /// The sheet and its first row and column as the last frame left them.
    /// When they changed since, that is where to go.
    seen: Option<(usize, u32, u32)>,
    pub reveal: Option<CellRef>,
    headers: HashMap<usize, Header>,
    pub about: PageAbout,
    pub typing: Option<crate::pages_header::Typing>,
}

/// The part of the pages along one axis that is in sight, on the screen.
#[derive(Clone, Debug)]
pub(crate) struct Band {
    pub page: usize,
    /// Its first line.
    first: u32,
    /// Where the paper starts and ends.
    pub paper: (f32, f32),
    /// Where the cells start and end.
    cells: (f32, f32),
    /// Its lines among those of the layout.
    lines: Range<usize>,
    titles: Vec<(u32, f32, f32)>,
}

#[derive(Debug)]
pub(crate) struct Papers {
    pub rows: Vec<Band>,
    pub cols: Vec<Band>,
}

/// The place in the view that shows what was asked for, no further than its
/// ends. `room` is the size of the window.
fn settle(
    paper: &mut Paper,
    sizes: &mut Sizes<'_>,
    axis: Axis,
    now: f64,
    room: f64,
    (first, shown): (Option<u32>, Option<u32>),
) -> f64 {
    let mut at = now;
    // The first line of a page comes with the margin before it.
    let mut start = |paper: &mut Paper, line: u32| {
        let (page, from, to) = paper.place(sizes, axis, line);
        let whole = paper.span(axis, page).is_none_or(|s| line <= s.0);
        let edge = paper.page_start(axis, page) - GAP;
        (if whole { edge } else { from }, from, to)
    };
    if let Some(line) = first {
        at = start(paper, line).0;
    }
    if let Some(line) = shown {
        let (edge, from, to) = start(paper, line);
        if from < at {
            at = if to - edge <= room { edge } else { from };
        } else if to > at + room {
            at = (to - room).min(from);
        }
    }
    if let Some(count) = paper.find_to(sizes, axis, at + room) {
        let all = count as f64 * paper.pitch(axis) + GAP;
        at = at.min(all - room);
    }
    at.max(0.0)
}

/// Puts the lines of a view on the screen.
struct Screen {
    axis: Axis,
    dots: Dots,
    /// Of the grid in the window.
    origin: f32,
    /// Where the cells start and end in it.
    from: f32,
    to: f32,
    at: f64,
    zoom: f64,
    /// A line that is being resized, and by how much it grows.
    grown: Option<(u32, f64)>,
}

impl Screen {
    fn on(&self, v: f64) -> f32 {
        self.from + ((v - self.at) * self.zoom) as f32
    }

    fn bands(&self, paper: &mut Paper, sizes: &mut Sizes<'_>) -> (Vec<Band>, Vec<(u32, f32, f32)>) {
        let mut out = Vec::new();
        let mut bands = Vec::new();
        let room = f64::from(self.to - self.from) / self.zoom;
        let first = (self.at / paper.pitch(self.axis)) as usize;
        for page in first.. {
            let start = paper.page_start(self.axis, page);
            let Some(span) = paper.span(self.axis, page) else {
                break;
            };
            if start > self.at + room {
                break;
            }
            let lines = paper.lines(sizes, self.axis, page);
            let mut more = 0.0;
            let mut place = |list: &[(u32, f64, f64)]| -> Vec<(u32, f32, f32)> {
                let mut placed = Vec::with_capacity(list.len());
                for &(line, at, size) in list {
                    let grown = self.grown.filter(|g| g.0 == line).map_or(0.0, |g| g.1);
                    let size = (size + grown).max(0.0);
                    let from = self.on(start + at + more);
                    let (y, h) = self
                        .dots
                        .between(self.origin, from, (size * self.zoom) as f32);
                    more += grown;
                    if h > 0.0 {
                        placed.push((line, y, h));
                    }
                }
                placed
            };
            let titles = place(&lines.titles);
            let placed = place(&lines.lines);
            let ends = lines.ends();
            let edge = |v: f64| self.dots.edge(self.origin, self.on(start + v));
            let cells = match (placed.first(), placed.last()) {
                (Some(a), Some(b)) => (a.1, b.1 + b.2),
                _ => (edge(ends.0), edge(ends.1)),
            };
            let from = out.len();
            let seen = placed
                .into_iter()
                .filter(|l| l.1 + l.2 > self.from && l.1 < self.to);
            out.extend(seen);
            bands.push(Band {
                page,
                first: span.0,
                paper: (edge(0.0), edge(paper.size(self.axis))),
                cells,
                lines: from..out.len(),
                titles,
            });
        }
        (bands, out)
    }
}

impl Layout {
    /// The part of a page where rows and columns meet.
    fn on_page(
        &self,
        rows: (&[(u32, f32, f32)], u32, (f32, f32)),
        cols: (&[(u32, f32, f32)], u32, (f32, f32)),
    ) -> Option<(Layout, Bounds<Pixels>)> {
        if rows.0.is_empty() || cols.0.is_empty() {
            return None;
        }
        let l = Layout {
            dots: self.dots,
            cols: cols.0.to_vec(),
            rows: rows.0.to_vec(),
            fixed: (0, 0),
            from: (cols.1, rows.1),
            bounds: self.bounds,
            header_h: self.header_h,
            header_w: self.header_w,
            gutter: self.gutter,
            full_rows: self.full_rows,
            split: self.split,
            ..Layout::default()
        };
        let ((left, right), (top, bottom)) = (cols.2, rows.2);
        // Frames of selected cells stand on the edge.
        let clip = self.abs(
            left - 1.0,
            top - 1.0,
            right - left + 2.0,
            bottom - top + 2.0,
        );
        let clip = clip.intersect(&self.cells_clip());
        (clip.size.width > px(0.) && clip.size.height > px(0.)).then_some((l, clip))
    }

    /// The cells of every page in sight, each with its clip.
    pub(crate) fn page_panes(&self, papers: &Papers) -> Vec<(Layout, Bounds<Pixels>)> {
        let mut out = Vec::new();
        for r in &papers.rows {
            for c in &papers.cols {
                out.extend(self.on_page(
                    (&self.rows[r.lines.clone()], r.first, r.cells),
                    (&self.cols[c.lines.clone()], c.first, c.cells),
                ));
            }
        }
        out
    }

    /// The rows and columns that pages repeat from the start of the sheet.
    fn title_panes(&self, papers: &Papers) -> Vec<(Layout, Bounds<Pixels>)> {
        let mut out = Vec::new();
        let titles = |b: &Band| -> Option<(u32, (f32, f32))> {
            let (a, z) = (b.titles.first()?, b.titles.last()?);
            Some((a.0, (a.1, z.1 + z.2)))
        };
        for r in &papers.rows {
            for c in &papers.cols {
                let (above, side) = (titles(r), titles(c));
                let rows = (&self.rows[r.lines.clone()], r.first, r.cells);
                let cols = (&self.cols[c.lines.clone()], c.first, c.cells);
                let above = above.map(|t| (&r.titles[..], t.0, t.1));
                let side = side.map(|t| (&c.titles[..], t.0, t.1));
                out.extend(above.and_then(|t| self.on_page(t, cols)));
                out.extend(side.and_then(|t| self.on_page(rows, t)));
                out.extend(above.zip(side).and_then(|(a, s)| self.on_page(a, s)));
            }
        }
        out
    }

    /// Whether a place, seen from the corner of the grid, is on a cell that
    /// can be clicked, not on a margin or beside the pages.
    pub(crate) fn on_cells(&self, x: f32, y: f32) -> bool {
        let Some(papers) = &self.papers else {
            return true;
        };
        let on = |bands: &[Band], v: f32| bands.iter().any(|b| (b.cells.0..b.cells.1).contains(&v));
        (x < self.header_w || on(&papers.cols, x)) && (y < self.header_h || on(&papers.rows, y))
    }
}

impl SheetView {
    /// Whether the cells show on their pages.
    pub(crate) fn on_paper(&self) -> bool {
        self.drawings.painter.is_some()
            && self
                .screen()
                .is_some_and(|s| s.view == SheetViewKind::PageLayout)
    }

    /// The scale the sheet is printed at, while it shows on paper.
    pub(crate) fn paper_scale(&self) -> Option<f32> {
        let paper = self.paged.paper.paper.as_ref()?;
        let here = self.on_paper() && paper.key.1 == self.sheet;
        here.then_some(paper.pages.scale as f32)
    }

    /// The size on the screen of a line that a page showed.
    pub(crate) fn paper_line(&self, axis: Axis, line: u32) -> Option<f32> {
        self.paper_scale()?;
        let known = self.paged.paper.paper.as_ref()?.known(axis, line)?;
        Some(known as f32 * self.own_zoom())
    }

    /// Looks a row up that no page showed yet.
    pub(crate) fn find_paper_row(&mut self, row: u32) {
        let (Some(mut paper), Some(painter), Some(s)) = (
            self.paged.paper.paper.take(),
            self.drawings.painter.clone(),
            self.book.sheet(self.sheet),
        ) else {
            return;
        };
        let painter = painter.borrow();
        paper.place(&mut sizes(&self.book, s, painter.shaper()), Axis::Rows, row);
        self.paged.paper.paper = Some(paper);
    }

    /// Divides the sheet into pages again when something changed.
    fn find_paper(&mut self) {
        let key = (self.book.version(), self.sheet);
        if self
            .paged
            .paper
            .paper
            .as_ref()
            .is_some_and(|p| p.key == key)
        {
            return;
        }
        let (Some(painter), Some(s)) = (&self.drawings.painter, self.book.sheet(self.sheet)) else {
            return;
        };
        let painter = painter.borrow();
        let pages = Rc::new(self.book.pages(self.sheet, painter.shaper()));
        let sizes = sizes(&self.book, s, painter.shaper());
        self.paged.paper.paper = Some(Paper::new(key, &s.page, pages, &sizes));
        self.paged.paper.headers.clear();
    }

    /// Where everything is in this frame. `None` without pages.
    pub(crate) fn paper_layout(
        &mut self,
        bounds: Bounds<Pixels>,
        dots: Dots,
        gutter: (f32, f32),
    ) -> Option<Layout> {
        self.find_paper();
        let grown_col = self.resize_width.map(|(col, w)| {
            let was = self.paged.paper.paper.as_ref();
            let was = was.and_then(|p| p.known(Axis::Cols, col)).unwrap_or(0.0);
            let old = std::mem::take(&mut self.resize_width);
            let usual = f64::from(self.col_px(col));
            self.resize_width = old;
            let scale = f64::from(self.paper_scale().unwrap_or(1.0));
            let new = match usual > 0.0 {
                true => was * f64::from(w) / usual,
                false => f64::from(w) * scale,
            };
            (col, new - was)
        });
        let grown_row = self.resize_height.map(|(row, h)| {
            let was = self.paged.paper.paper.as_ref();
            let was = was.and_then(|p| p.known(Axis::Rows, row)).unwrap_or(0.0);
            let scale = f64::from(self.paper_scale().unwrap_or(1.0));
            (row, f64::from(h) * scale - was)
        });
        let zoom = f64::from(self.own_zoom());
        let headings = self.screen().is_none_or(|s| s.headings);
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let (left_edge, top_edge) = (f32::from(bounds.left()), f32::from(bounds.top()));
        let header_h = if headings { HEADER_H + gutter.1 } else { 0.0 };
        let header_h = dots.edge(top_edge, header_h);

        let mut paper = self.paged.paper.paper.take()?;
        let painter = self.drawings.painter.clone()?;
        let painter = painter.borrow();
        let s = self.book.sheet(self.sheet)?;
        let mut sizes = sizes(&self.book, s, painter.shaper());
        let seen = self.paged.paper.seen.filter(|s| s.0 == self.sheet);
        let reveal = self.paged.paper.reveal.take();
        let shown = self.reveal.take().or(reveal.map(|r| r.row));

        let room = f64::from((h - header_h).max(0.0)) / zoom;
        let jump = (seen.map(|s| s.1) != Some(self.top)).then_some(self.top.min(MAX_ROWS - 1));
        let now = self.paged.paper.at;
        let y = settle(
            &mut paper,
            &mut sizes,
            Axis::Rows,
            now.1,
            room,
            (jump, shown),
        );
        let (row_bands, rows) = Screen {
            axis: Axis::Rows,
            dots,
            origin: top_edge,
            from: header_h,
            to: h.max(header_h),
            at: y,
            zoom,
            grown: grown_row,
        }
        .bands(&mut paper, &mut sizes);
        let digits = rows.last().map_or(1, |r| r.0 + 1).to_string().len() as f32;
        let header_w = match headings {
            true => (digits * 7.0 + 14.0).max(32.0) + gutter.0,
            false => 0.0,
        };
        let header_w = dots.edge(left_edge, header_w);

        let room = f64::from((w - header_w).max(0.0)) / zoom;
        let jump = (seen.map(|s| s.2) != Some(self.left)).then_some(self.left.min(MAX_COLS - 1));
        let x = settle(
            &mut paper,
            &mut sizes,
            Axis::Cols,
            now.0,
            room,
            (jump, reveal.map(|r| r.col)),
        );
        let (col_bands, cols) = Screen {
            axis: Axis::Cols,
            dots,
            origin: left_edge,
            from: header_w,
            to: w.max(header_w),
            at: x,
            zoom,
            grown: grown_col,
        }
        .bands(&mut paper, &mut sizes);
        self.paged.paper.paper = Some(paper);
        self.paged.paper.at = (x, y);

        let first = |lines: &[(u32, f32, f32)], from: f32, now: u32| {
            let whole = lines.iter().find(|l| l.1 >= from - 0.5);
            whole.or(lines.last()).map_or(now, |l| l.0)
        };
        self.top = first(&rows, header_h, self.top);
        self.left = first(&cols, header_w, self.left);
        self.paged.paper.seen = Some((self.sheet, self.top, self.left));
        let full = rows
            .iter()
            .filter(|r| r.1 >= header_h - 0.5 && r.1 + r.2 <= h)
            .count();
        Some(Layout {
            bounds,
            dots,
            header_h,
            header_w,
            gutter,
            full_rows: full.max(1) as u32,
            fixed: (0, 0),
            split: (header_w, header_h),
            from: (
                cols.first().map_or(0, |c| c.0),
                rows.first().map_or(0, |r| r.0),
            ),
            cols,
            rows,
            papers: Some(Rc::new(Papers {
                rows: row_bands,
                cols: col_bands,
            })),
            ..Layout::default()
        })
    }

    /// Scrolls the pages by pixels of the screen.
    pub(crate) fn scroll_paper(&mut self, dx: f32, dy: f32) {
        let zoom = f64::from(self.own_zoom());
        let at = &mut self.paged.paper.at;
        at.0 = (at.0 - f64::from(dx) / zoom).max(0.0);
        at.1 = (at.1 - f64::from(dy) / zoom).max(0.0);
    }

    /// Another zoom, with what is at `pos` staying there.
    pub(crate) fn zoom_paper(&mut self, percent: u16, pos: Point<Pixels>) {
        let Some(l) = &self.layout else { return };
        let local = pos - l.bounds.origin;
        let x = f64::from(f32::from(local.x) - l.header_w).max(0.0);
        let y = f64::from(f32::from(local.y) - l.header_h).max(0.0);
        let was = f64::from(self.own_zoom());
        self.book.set_zoom(self.sheet, percent);
        let by = 1.0 / was - 1.0 / f64::from(self.own_zoom());
        let at = &mut self.paged.paper.at;
        *at = ((at.0 + x * by).max(0.0), (at.1 + y * by).max(0.0));
    }

    /// The printed page, counted from 0, that two bands of a layout are.
    pub(crate) fn printed_page(&self, rows: &Band, cols: &Band) -> Option<usize> {
        let paper = self.paged.paper.paper.as_ref()?;
        paper.printed(rows.page, cols.page)
    }

    /// Paper, headers and the rows that every page repeats, below the cells.
    pub(crate) fn draw_papers(&mut self, l: &Layout, window: &Window, d: &mut Vec<Draw>) {
        let Some(papers) = l.papers.clone() else {
            return;
        };
        let clip = l.cells_clip();
        rect_quad(d, clip, color(DESK), clip);
        let hair = px(l.dots.hair());
        let zoom = self.own_zoom();
        let grid = self.screen().is_none_or(|s| s.gridlines);
        for r in &papers.rows {
            for c in &papers.cols {
                let ((top, bottom), (left, right)) = (r.paper, c.paper);
                let b = l.abs(left, top, right - left, bottom - top);
                let shade = Bounds::new(b.origin + point(px(2.), px(2.)), b.size);
                rect_quad(d, shade, rgba(SHADOW), clip);
                let page = self.printed_page(r, c);
                let back = if page.is_some() {
                    theme::SURFACE
                } else {
                    UNUSED
                };
                let sheet = quad(
                    b,
                    px(0.),
                    color(back),
                    hair,
                    color(PAPER_EDGE),
                    BorderStyle::Solid,
                );
                d.push(Draw::Quad(sheet, clip));
                if grid {
                    // The cells have their lines at the right and below.
                    let line = color(theme::GRID_LINE);
                    let (x, y) = (c.cells.0, r.cells.0);
                    let (w, h) = (c.cells.1 - x, r.cells.1 - y);
                    let one = l.dots.hair();
                    rect_quad(d, l.abs(x - one, y - one, w + one, one), line, clip);
                    rect_quad(d, l.abs(x - one, y - one, one, h + one), line, clip);
                }
                match page {
                    Some(page) => {
                        self.draw_header(page, zoom, b, clip, d);
                        self.draw_header_hints(page, zoom, b, clip, window, d);
                    }
                    None => {
                        let line = plain_line(
                            window,
                            "Click a cell to add data",
                            (13.0 * zoom).clamp(6.0, 26.0),
                            rgba(HINT),
                        );
                        let at = l.abs(c.cells.0, r.cells.0, c.cells.1 - c.cells.0, 0.0);
                        let x = at.center().x - line.width / 2.0;
                        let high = 20.0 * zoom;
                        let y = at.origin.y - px(high * 1.4);
                        d.push(Draw::Line(Box::new(line), point(x, y), clip, high));
                    }
                }
            }
        }
        for (i, (pane, clip)) in l.title_panes(&papers).into_iter().enumerate() {
            let pane = self.pane(pane, clip, window);
            self.pane_frame(&pane, window, d);
            let here = self.place_drawings(1000 + i, &pane, window);
            self.draw_drawings(&here, d);
        }
    }

    fn draw_header(
        &mut self,
        page: usize,
        zoom: f32,
        paper: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        d: &mut Vec<Draw>,
    ) {
        let (Some(painter), Some(of)) = (
            self.drawings.painter.clone(),
            self.paged.paper.paper.as_ref(),
        ) else {
            return;
        };
        let known = self.paged.paper.headers.get(&page);
        let drawn = match known.filter(|h| h.0 == zoom) {
            Some(h) => h.clone(),
            None => {
                let about = &self.paged.paper.about;
                let painter = painter.borrow();
                let Some(mut drawn) = self.book.draw_page_headers(
                    self.sheet,
                    &of.pages,
                    page,
                    about,
                    painter.shaper(),
                ) else {
                    return;
                };
                let mut media = MediaMap::new();
                for (key, bytes) in &drawn.media {
                    let kind = ed_editor::picture::picture_type(bytes);
                    let file = Media {
                        content_type: kind.map_or("", |t| t.0).to_owned(),
                        bytes: bytes.clone(),
                    };
                    media.insert(key.clone(), file);
                }
                let scale = Scale {
                    s: zoom,
                    dx: 0.0,
                    dy: 0.0,
                };
                drawn.list.items = scale.items(&drawn.list.items);
                let h: Header = (zoom, Rc::new(drawn.list), Rc::new(media));
                if self.paged.paper.headers.len() > 400 {
                    self.paged.paper.headers.clear();
                }
                self.paged.paper.headers.insert(page, h.clone());
                h
            }
        };
        if !drawn.1.items.is_empty() {
            let clip = clip.intersect(&paper);
            d.push(Draw::Shape(drawn.1, painter, drawn.2, paper.origin, clip));
        }
    }

    /// Says where a header or footer can be typed while there is none.
    fn draw_header_hints(
        &self,
        page: usize,
        zoom: f32,
        paper: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        window: &Window,
        d: &mut Vec<Draw>,
    ) {
        let Some(setup) = self.page_setup().filter(|_| zoom >= 0.5) else {
            return;
        };
        let number = setup.first_page.map_or(1, i64::from) + page as i64;
        let (texts, _) = setup.header.on_page(page, number);
        for (footer, text, hint) in [
            (false, &texts.header, "Click to add a header"),
            (true, &texts.footer, "Click to add a footer"),
        ] {
            if !text.is_empty() {
                continue;
            }
            let (x, y, w, h) = boxes(setup, footer)[1];
            let line = plain_line(window, hint, 12.0 * zoom, rgba(HINT));
            let high = 18.0 * zoom;
            let y = if footer {
                (y + h) * zoom - high
            } else {
                y * zoom
            };
            let x = px((x + w / 2.0) * zoom) - line.width / 2.0;
            d.push(Draw::Line(
                Box::new(line),
                paper.origin + point(x, px(y)),
                clip.intersect(&paper),
                high,
            ));
        }
    }

    pub(crate) fn forget_headers(&mut self) {
        self.paged.paper.headers.clear();
    }

    /// The printed page that two pages of rows and columns are.
    pub(crate) fn paper_index(&self, at: (usize, usize)) -> Option<usize> {
        self.paged.paper.paper.as_ref()?.printed(at.0, at.1)
    }

    /// The pages of rows and columns that bands of the last frame show.
    pub(crate) fn pages_at(&self, bands: (usize, usize)) -> Option<(usize, usize)> {
        let papers = self.layout.as_ref()?.papers.as_ref()?;
        Some((
            papers.rows.get(bands.0)?.page,
            papers.cols.get(bands.1)?.page,
        ))
    }

    /// The page a cell is on, down and across.
    pub(crate) fn page_with(&mut self, at: CellRef) -> (usize, usize) {
        self.find_paper();
        let (Some(paper), Some(painter), Some(s)) = (
            &mut self.paged.paper.paper,
            &self.drawings.painter,
            self.book.sheet(self.sheet),
        ) else {
            return (0, 0);
        };
        let painter = painter.borrow();
        let mut sizes = sizes(&self.book, s, painter.shaper());
        (
            paper.page_of(&mut sizes, Axis::Rows, at.row),
            paper.page_of(&mut sizes, Axis::Cols, at.col),
        )
    }

    /// Scrolls so that the start of a page shows, or its end.
    pub(crate) fn show_on_paper(&mut self, axis: Axis, page: usize, end: bool) {
        let zoom = f64::from(self.own_zoom());
        let room = self.layout.as_ref().map_or((800.0, 600.0), |l| {
            let clip = l.cells_clip();
            (f32::from(clip.size.width), f32::from(clip.size.height))
        });
        let Some(paper) = &self.paged.paper.paper else {
            return;
        };
        let start = paper.page_start(axis, page) - GAP;
        let whole = paper.pitch(axis) + GAP;
        let (at, room) = match axis {
            Axis::Rows => (&mut self.paged.paper.at.1, f64::from(room.1) / zoom),
            Axis::Cols => (&mut self.paged.paper.at.0, f64::from(room.0) / zoom),
        };
        let last = (start + whole - room).max(start);
        if end {
            *at = last;
        } else if *at > start || *at + room < start + whole.min(room) {
            *at = start;
        }
        // What the last frame showed first no longer says where to go.
        self.paged.paper.seen = Some((self.sheet, self.top, self.left));
    }

    /// Where a point is on the paper of a page: its bands, and pixels at
    /// 100% from the corner of the paper.
    pub(crate) fn paper_at(&self, pos: Point<Pixels>) -> Option<((usize, usize), (f32, f32))> {
        let l = self.layout.as_ref()?;
        let papers = l.papers.as_ref()?;
        if !l.cells_clip().contains(&pos) {
            return None;
        }
        let local = pos - l.bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        let on = |bands: &[Band], v: f32| {
            let i = bands
                .iter()
                .position(|b| (b.paper.0..b.paper.1).contains(&v))?;
            Some((i, (v - bands[i].paper.0) / self.own_zoom()))
        };
        let ((r, y), (c, x)) = (on(&papers.rows, y)?, on(&papers.cols, x)?);
        Some(((r, c), (x, y)))
    }

    /// A rectangle on the paper of two pages, in the window.
    pub(crate) fn on_paper_of(
        &self,
        rows: usize,
        cols: usize,
        (x, y, w, h): (f32, f32, f32, f32),
    ) -> Option<Bounds<Pixels>> {
        let l = self.layout.as_ref()?;
        let papers = l.papers.as_ref()?;
        let r = papers.rows.iter().find(|b| b.page == rows)?;
        let c = papers.cols.iter().find(|b| b.page == cols)?;
        let zoom = self.own_zoom();
        let corner = l.abs(c.paper.0, r.paper.0, 0.0, 0.0).origin;
        Some(Bounds::new(
            corner + point(px(x * zoom), px(y * zoom)),
            size(px(w * zoom), px(h * zoom)),
        ))
    }
}
