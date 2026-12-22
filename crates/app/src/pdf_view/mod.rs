//! Shows PDF files: pages under each other, drawn away from the window's
//! thread into parts that scrolling only moves.
//!
//! The file is not trusted. It is only read: nothing in it runs, and
//! nothing it names opens but by a click on a link, and then only web and
//! mail addresses.

mod draw;
pub mod file;
mod fonts;
mod layout;
mod nav;
mod pane;
pub mod seek;
mod side;
mod tiles;
mod times;
mod words;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed_ui::actions::Copy;
use ed_ui::{PdfCommand, PdfFit, PdfSide, PdfState};
use gpui::{
    App, Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels,
    Point as ScreenPoint, UniformListScrollHandle, Window, actions, point, px,
};

use self::draw::{Drawer, Grid};
use self::file::PdfFile;
use self::layout::{Column, GAP, MAX_ZOOM, MIN_ZOOM, PX_PER_PT, Spot};
use self::nav::{Link, web_address};
use self::seek::{Finder, Search, read_words};
use self::tiles::{Key, Tiles};
use self::words::{Folded, Words};
pub use self::{nav::Target, seek::find_lines};
use crate::canvas::Area;

const CONTEXT: &str = "PdfView";

actions!(
    pdf,
    [
        LineUp, LineDown, GoLeft, GoRight, ScreenUp, ScreenDown, FirstPage, LastPage, PageBefore,
        PageAfter, Larger, Smaller, WholePage, ActualSize, PageWidth, SelectAll, Unselect, Find,
        FindNext, FindBefore, Back, Forward,
    ]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    macro_rules! keys {
        ($($key:literal $action:expr;)*) => {
            vec![$(KeyBinding::new($key, $action, Some(CONTEXT)),)*]
        };
    }
    keys! {
        "up" LineUp;
        "down" LineDown;
        "left" GoLeft;
        "right" GoRight;
        "pageup" ScreenUp;
        "pagedown" ScreenDown;
        "shift-space" ScreenUp;
        "space" ScreenDown;
        "home" FirstPage;
        "end" LastPage;
        "ctrl-home" FirstPage;
        "ctrl-end" LastPage;
        "ctrl-pageup" PageBefore;
        "ctrl-pagedown" PageAfter;
        "ctrl-=" Larger;
        "ctrl-+" Larger;
        "ctrl--" Smaller;
        "ctrl-0" WholePage;
        "ctrl-1" ActualSize;
        "ctrl-2" PageWidth;
        "ctrl-a" SelectAll;
        "ctrl-c" Copy;
        "ctrl-insert" Copy;
        "escape" Unselect;
        "ctrl-f" Find;
        "f3" FindNext;
        "shift-f3" FindBefore;
        "alt-left" Back;
        "alt-right" Forward;
    }
}

/// Bytes of drawn pages kept, on top of what shows.
const KEPT_PAGES: usize = 96 << 20;
const KEPT_THUMBS: usize = 16 << 20;
/// Pages whose words and links are kept.
const KEPT_WORDS: usize = 48;
/// Pages are drawn anew once zooming paused for this long.
const SETTLE: Duration = Duration::from_millis(120);
/// Time in which scrolling covers most of its way, in seconds.
const GLIDE: f64 = 0.055;
/// Pixels of a line of the mouse wheel.
const WHEEL_LINE: f32 = 32.0;
/// Pixels of a press on an arrow key.
const KEY_LINE: f64 = 56.0;
/// Places to go back to.
const MAX_TRAIL: usize = 100;
/// Longest side of a page in the side panel.
const THUMB: f32 = 150.0;

/// A place in the text of the file: page and byte.
type At = (usize, usize);

/// What the view asks of the window around it.
pub enum PdfEvent {
    /// Put the keyboard in the find box.
    Find,
}

/// The words and links of a page.
struct Info {
    words: Words,
    links: Vec<Link>,
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Letter,
    Word,
    Line,
}

/// What the held mouse button moves.
enum Drag {
    Select {
        unit: Unit,
        /// What was under the mouse at first.
        from: (At, At),
        /// A link was pressed: following it needs a click without a move.
        link: Option<(usize, usize)>,
        moved: bool,
    },
    /// A scroll bar, held this far from its start.
    Bar { down: bool, grip: f32 },
}

/// What the mouse is over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hover {
    #[default]
    Nothing,
    Text,
    /// Page and number of the link.
    Link(usize, usize),
}

/// The work for the drawing thread.
struct Job {
    key: Key,
    scale: f32,
    area: Area,
    thumb: bool,
}

/// An open file and how it is shown.
struct Open {
    /// Tells late answers for an earlier file apart.
    id: usize,
    path: PathBuf,
    name: String,
    file: Arc<PdfFile>,
    column: Column,
    drawer: Arc<Mutex<Drawer>>,
    zoom: f32,
    fit: Option<PdfFit>,
    /// The first layout chooses the zoom.
    fresh: bool,
    x: f32,
    y: f64,
    /// Where scrolling is going.
    goal: Option<f64>,
    last_frame: Instant,
    /// Scrolling went up last: that side is drawn ahead first.
    up: bool,
    /// Zooming may go on until then.
    settle: Option<Instant>,
    /// The page last jumped to, and the scroll position it gave. At the end
    /// of the file a page cannot come to the top.
    pinned: Option<(usize, f64)>,
    pages: Tiles,
    thumbs: Tiles,
    drawing: bool,
    /// The thumbnails that show.
    listed: Range<usize>,
    /// Pages of which something is missing.
    damaged: HashSet<usize>,
    info: HashMap<usize, Arc<Info>>,
    reading: bool,
    select: Option<(At, At)>,
    finder: Finder,
    search: Search,
    /// A match to bring into view once its page was read.
    aim: Option<(usize, Range<usize>)>,
    /// Jumped from these, and back from those.
    trail: Vec<Spot>,
    ahead: Vec<Spot>,
    /// Entries of the outline whose own entries are hidden.
    folded: HashSet<usize>,
}

pub struct PdfView {
    focus: FocusHandle,
    open: Option<Open>,
    opened: usize,
    /// Where the pages show in the window.
    area: Bounds<Pixels>,
    /// Device pixels of a pixel.
    dense: f32,
    side: Option<PdfSide>,
    drag: Option<Drag>,
    mouse: ScreenPoint<Pixels>,
    hover: Hover,
    side_scroll: UniformListScrollHandle,
    side_page: usize,
    /// For `--pdf-times`.
    times: Option<times::Times>,
}

impl EventEmitter<PdfEvent> for PdfView {}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Open {
    fn new(file: PdfFile, path: PathBuf, id: usize) -> Self {
        let file = Arc::new(file);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        // A long outline starts with its chapters only.
        let folded = if file.outline.len() > 60 {
            (0..file.outline.len()).collect()
        } else {
            HashSet::new()
        };
        let drawer = Drawer::new(file.document.clone());
        Open {
            id,
            path,
            name: name.unwrap_or_default(),
            column: Column::new(&file.pages),
            drawer: Arc::new(Mutex::new(drawer)),
            file,
            zoom: 1.0,
            fit: None,
            fresh: true,
            x: 0.0,
            y: 0.0,
            goal: None,
            last_frame: Instant::now(),
            up: false,
            settle: None,
            pinned: None,
            pages: Tiles::new(KEPT_PAGES),
            thumbs: Tiles::new(KEPT_THUMBS),
            drawing: false,
            listed: 0..0,
            damaged: HashSet::new(),
            info: HashMap::new(),
            reading: false,
            select: None,
            finder: Finder::default(),
            search: Search::default(),
            aim: None,
            trail: Vec::new(),
            ahead: Vec::new(),
            folded,
        }
    }

    /// Pixels of a point.
    fn px(&self) -> f32 {
        self.zoom * PX_PER_PT
    }

    fn spot(&self, area: &Bounds<Pixels>, at: ScreenPoint<Pixels>) -> Spot {
        let width = area.size.width.as_f32();
        let y = self.y + f64::from((at.y - area.origin.y).as_f32());
        let page = self.column.page_at(y, self.zoom);
        let left = self.column.left(page, self.zoom, width, self.x);
        Spot {
            page,
            x: ((at.x - area.origin.x).as_f32() - left) / self.px(),
            y: ((y - self.column.top(page, self.zoom)) / f64::from(self.px())) as f32,
        }
    }

    /// Scrolls so that `spot` lies at `at`.
    fn hold(&mut self, area: &Bounds<Pixels>, spot: Spot, at: ScreenPoint<Pixels>) {
        let top = self.column.top(spot.page, self.zoom);
        let down = f64::from((at.y - area.origin.y).as_f32());
        self.y = top + f64::from(spot.y) * f64::from(self.px()) - down;
        let left = self
            .column
            .left(spot.page, self.zoom, area.size.width.as_f32(), 0.0);
        self.x = left + spot.x * self.px() - (at.x - area.origin.x).as_f32();
        self.goal = None;
        self.clamp(area);
    }

    fn max_y(&self, area: &Bounds<Pixels>) -> f64 {
        let height = f64::from(area.size.height.as_f32());
        (self.column.height(self.zoom) - height).max(0.0)
    }

    fn max_x(&self, area: &Bounds<Pixels>) -> f32 {
        (self.column.width(self.zoom) - area.size.width.as_f32()).max(0.0)
    }

    fn clamp(&mut self, area: &Bounds<Pixels>) {
        self.y = self.y.clamp(0.0, self.max_y(area));
        self.x = self.x.clamp(0.0, self.max_x(area));
    }

    /// Brings a page, or a place `y` points down it, to the top.
    fn jump(&mut self, area: &Bounds<Pixels>, page: usize, y: Option<f32>) {
        let page = page.min(self.column.len() - 1);
        let down = f64::from(y.unwrap_or(0.0) * self.px());
        self.goal = None;
        self.y = self.column.top(page, self.zoom) + down - GAP;
        self.clamp(area);
        self.pinned = Some((page, self.y));
    }

    /// The page to name in the bar: the first of which enough shows.
    fn page(&self, area: &Bounds<Pixels>) -> usize {
        if let Some((page, y)) = self.pinned
            && y == self.goal.unwrap_or(self.y)
        {
            return page;
        }
        let height = f64::from(area.size.height.as_f32());
        let last = self.column.len() - 1;
        if self.y > 0.0 && self.y >= self.max_y(area) - 1.0 {
            return last;
        }
        let first = self.column.page_at(self.y + GAP + 1.0, self.zoom);
        let end = self.column.top(first + 1, self.zoom) - GAP;
        let whole = end - self.column.top(first, self.zoom);
        let shown = end - self.y;
        if shown < whole / 2.0 && shown < height / 2.0 {
            (first + 1).min(last)
        } else {
            first
        }
    }

    fn info(&self, page: usize) -> Option<&Info> {
        self.info.get(&page).map(Arc::as_ref)
    }

    /// The part of a page's text that is selected.
    fn selected(&self, page: usize) -> Option<Range<usize>> {
        let (from, to) = self.select?;
        if from == to || !(from.0..=to.0).contains(&page) {
            return None;
        }
        let start = if page == from.0 { from.1 } else { 0 };
        let end = if page == to.0 { to.1 } else { usize::MAX };
        Some(start..end)
    }

    /// The part of the pages in or near the view that is to be drawn next.
    fn next_job(&self, area: &Bounds<Pixels>, dense: f32) -> Option<Job> {
        let height = f64::from(area.size.height.as_f32());
        let scale = self.px() * dense;
        let part = |from: f64, to: f64, top_first: bool| -> Option<Job> {
            let mut pages = self.column.visible(from.max(0.0), to, self.zoom);
            let across = |page: usize| self.part_of(page, area, from, to, dense);
            let mut pick = |page: usize| {
                let (grid, columns, rows) = across(page)?;
                let mut keys = rows.flat_map(|row| {
                    columns.clone().map(move |column| Key {
                        page,
                        scale: scale.to_bits(),
                        column,
                        row,
                    })
                });
                let key = keys.find(|key| !self.pages.done(key))?;
                Some(Job {
                    key,
                    scale,
                    area: grid.area(key.column, key.row),
                    thumb: false,
                })
            };
            if top_first {
                pages.find_map(&mut pick)
            } else {
                pages.rev().find_map(&mut pick)
            }
        };
        if self.settle.is_none() {
            let showing = part(self.y, self.y + height, true);
            let below = || part(self.y + height, self.y + 2.0 * height, true);
            let above = || part(self.y - height, self.y, false);
            let found = showing.or_else(|| {
                if self.up {
                    above().or_else(below)
                } else {
                    below().or_else(above)
                }
            });
            if found.is_some() {
                return found;
            }
        }
        self.listed.clone().find_map(|page| {
            let (key, scale) = self.thumb_key(page, dense)?;
            let (width, height) = self.column.size(page);
            let grid = Grid::new(width, height, scale);
            (!self.thumbs.done(&key)).then(|| Job {
                key,
                scale,
                area: grid.area(0, 0),
                thumb: true,
            })
        })
    }

    /// The columns and rows of a page's parts that lie in the view's width
    /// and between two heights.
    fn part_of(
        &self,
        page: usize,
        area: &Bounds<Pixels>,
        from: f64,
        to: f64,
        dense: f32,
    ) -> Option<(Grid, Range<usize>, Range<usize>)> {
        let (width, height) = self.column.size(page);
        let grid = Grid::new(width, height, self.px() * dense);
        let top = self.column.top(page, self.zoom);
        let wide = area.size.width.as_f32();
        let left = self.column.left(page, self.zoom, wide, self.x);
        let tile = draw::TILE as f64;
        let span = |from: f64, to: f64, count: usize| {
            let first = (from * f64::from(dense) / tile).floor().max(0.0) as usize;
            let last = (to * f64::from(dense) / tile).ceil().max(0.0) as usize;
            first.min(count)..last.min(count)
        };
        let rows = span(from - top, to - top, grid.rows());
        let columns = span(f64::from(-left), f64::from(wide - left), grid.columns());
        (!rows.is_empty() && !columns.is_empty()).then_some((grid, columns, rows))
    }

    fn thumb_key(&self, page: usize, dense: f32) -> Option<(Key, f32)> {
        let (width, height) = self.column.sizes().get(page)?;
        let scale = THUMB / width.max(*height) * dense;
        let key = Key {
            page,
            scale: scale.to_bits(),
            column: 0,
            row: 0,
        };
        Some((key, scale))
    }
}

impl PdfView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            open: None,
            opened: 0,
            area: Bounds::default(),
            dense: 1.0,
            side: None,
            drag: None,
            mouse: ScreenPoint::default(),
            hover: Hover::Nothing,
            side_scroll: UniformListScrollHandle::new(),
            side_page: usize::MAX,
            times: None,
        }
    }

    /// Measures from now on, and quits after scrolling through the file.
    pub fn measure(&mut self) {
        self.times = Some(times::Times::new());
    }

    /// Shows a file in place of the one before.
    pub fn show(&mut self, file: PdfFile, path: PathBuf, cx: &mut Context<Self>) {
        self.close(cx);
        self.opened += 1;
        self.open = Some(Open::new(file, path, self.opened));
        self.side = self
            .side
            .filter(|side| *side == PdfSide::Pages || self.has_outline());
        self.side_page = usize::MAX;
        if let Some(times) = &mut self.times {
            times.opened();
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(mut open) = self.open.take() {
            open.pages.clear();
            open.thumbs.clear();
            let gone = open
                .pages
                .dropped()
                .into_iter()
                .chain(open.thumbs.dropped());
            gone.for_each(|image| cx.drop_image(image, None));
        }
        self.drag = None;
        self.hover = Hover::Nothing;
        cx.notify();
    }

    pub fn path(&self) -> Option<&Path> {
        self.open.as_ref().map(|open| open.path.as_path())
    }

    /// The file's name; empty when none is open.
    pub fn name(&self) -> &str {
        self.open.as_ref().map_or("", |open| &open.name)
    }

    pub fn file(&self) -> Option<Arc<PdfFile>> {
        self.open.as_ref().map(|open| open.file.clone())
    }

    /// The page shown, counted from 0.
    pub fn current_page(&self) -> usize {
        self.open.as_ref().map_or(0, |open| open.page(&self.area))
    }

    /// The selected text, as far as its pages were read already.
    pub fn selected_text(&self) -> String {
        let Some(open) = &self.open else {
            return String::new();
        };
        let mut out = String::new();
        let mut pages: Vec<_> = open.info.iter().collect();
        pages.sort_by_key(|(page, _)| **page);
        for (page, info) in pages {
            if let Some(range) = open.selected(*page) {
                out += info.words.slice(range.start, range.end);
                out.push('\n');
            }
        }
        out.truncate(out.trim_end().len());
        out
    }

    fn has_outline(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| !o.file.outline.is_empty())
    }

    pub fn state(&self) -> PdfState {
        let Some(open) = &self.open else {
            return PdfState::default();
        };
        PdfState {
            page: open.page(&self.area) + 1,
            pages: open.column.len(),
            zoom: open.zoom,
            fit: open.fit,
            side: self.side,
            has_outline: self.has_outline(),
            has_selection: open.select.is_some_and(|(from, to)| from != to),
            found: open.search.found(),
            searching: open.search.running,
        }
    }

    pub fn command(&mut self, command: PdfCommand, cx: &mut Context<Self>) {
        match command {
            PdfCommand::GoTo(page) => self.go_to(page.saturating_sub(1), None, cx),
            PdfCommand::Turn(forward) => self.turn(forward, cx),
            PdfCommand::ZoomStep(larger) => {
                let zoom = self.open.as_ref().map(|o| layout::step(o.zoom, larger));
                self.zoom_to(zoom.unwrap_or(1.0), cx);
            }
            PdfCommand::Zoom(zoom) => self.zoom_to(zoom, cx),
            PdfCommand::Fit(fit) => {
                if let Some(open) = &mut self.open {
                    open.fit = Some(fit);
                }
                self.refit();
                cx.notify();
            }
            PdfCommand::Side(side) => {
                self.side = (self.side != Some(side)).then_some(side);
                self.side_page = usize::MAX;
                cx.notify();
            }
            PdfCommand::Find(text) => self.find(&text, cx),
            PdfCommand::FindNext(forward) => {
                if let Some(open) = &mut self.open {
                    open.search.step(forward);
                }
                self.show_match(cx);
            }
        }
    }

    fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        let page = self.current_page();
        let next = if forward {
            Some(page + 1)
        } else {
            page.checked_sub(1)
        };
        let count = self.open.as_ref().map_or(0, |open| open.column.len());
        if let Some(next) = next.filter(|next| *next < count) {
            self.jump(next, None);
            cx.notify();
        }
    }

    /// Shows a page, or a place `y` points down it, and remembers where the
    /// view was.
    fn go_to(&mut self, page: usize, y: Option<f32>, cx: &mut Context<Self>) {
        self.remember();
        self.jump(page, y);
        cx.notify();
    }

    fn remember(&mut self) {
        let corner = self.area.origin;
        if let Some(open) = &mut self.open {
            open.trail.push(open.spot(&self.area, corner));
            if open.trail.len() > MAX_TRAIL {
                open.trail.remove(0);
            }
            open.ahead.clear();
        }
    }

    fn jump(&mut self, page: usize, y: Option<f32>) {
        if let Some(open) = &mut self.open {
            open.jump(&self.area, page, y);
        }
    }

    fn step_back(&mut self, back: bool, cx: &mut Context<Self>) {
        let corner = self.area.origin;
        if let Some(open) = &mut self.open {
            let here = open.spot(&self.area, corner);
            let (from, to) = if back {
                (&mut open.trail, &mut open.ahead)
            } else {
                (&mut open.ahead, &mut open.trail)
            };
            if let Some(spot) = from.pop() {
                to.push(here);
                open.hold(&self.area, spot, corner);
                cx.notify();
            }
        }
    }

    /// Scrolls down by pixels; `glide` moves there over some frames.
    fn scroll_by(&mut self, down: f64, glide: bool, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            let from = open.goal.unwrap_or(open.y);
            let goal = (from + down).clamp(0.0, open.max_y(&self.area));
            open.up = down < 0.0;
            open.pinned = None;
            if glide && !cx.reduce_motion() {
                if open.goal.is_none() {
                    open.last_frame = Instant::now();
                }
                open.goal = Some(goal);
            } else {
                open.goal = None;
                open.y = goal;
            }
            cx.notify();
        }
    }

    fn zoom_to(&mut self, zoom: f32, cx: &mut Context<Self>) {
        // The top of the view stays.
        let anchor = self.area.origin + point(self.area.size.width / 2.0, px(0.0));
        self.zoom_at(zoom, anchor, cx);
    }

    /// Changes the zoom; what is at `anchor` in the window stays there.
    fn zoom_at(&mut self, zoom: f32, anchor: ScreenPoint<Pixels>, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            let spot = open.spot(&self.area, anchor);
            open.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
            open.fit = None;
            open.pinned = None;
            open.hold(&self.area, spot, anchor);
            cx.notify();
        }
    }

    /// Sets the zoom that the chosen fit needs in the present area.
    fn refit(&mut self) {
        let (width, height) = (
            self.area.size.width.as_f32(),
            self.area.size.height.as_f32(),
        );
        let page = self.current_page();
        let corner = self.area.origin;
        let Some(open) = &mut self.open else {
            return;
        };
        let zoom = match open.fit {
            Some(PdfFit::Width) => open.column.fit_width(width),
            Some(PdfFit::Page) => open.column.fit_page(page, width, height),
            None => return,
        };
        if zoom != open.zoom {
            let spot = open.spot(&self.area, corner);
            open.zoom = zoom;
            open.hold(&self.area, spot, corner);
        }
        if open.fit == Some(PdfFit::Page) {
            self.jump(page, None);
        }
    }

    /// Takes in the size of the pane, before the pages are laid out in it.
    fn resize(&mut self, area: Bounds<Pixels>, dense: f32) {
        let changed = self.area.size != area.size;
        self.area = area;
        self.dense = dense;
        let Some(open) = &mut self.open else {
            return;
        };
        if std::mem::take(&mut open.fresh) {
            // Real size, or smaller if that does not fit.
            if open.column.fit_width(area.size.width.as_f32()) < 1.0 {
                open.fit = Some(PdfFit::Width);
            }
            self.refit();
        } else if changed {
            self.refit();
        }
        if let Some(open) = &mut self.open {
            open.clamp(&self.area);
        }
    }

    /// Moves on towards where scrolling goes. Returns whether there is more
    /// to move in the next frame.
    fn glide(&mut self) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let now = Instant::now();
        let passed = (now - open.last_frame).as_secs_f64().min(0.1);
        open.last_frame = now;
        let Some(goal) = open.goal else {
            return false;
        };
        let goal = goal.clamp(0.0, open.max_y(&self.area));
        let left = (goal - open.y) * (-passed / GLIDE).exp();
        if left.abs() < 0.5 {
            open.y = goal;
            open.goal = None;
        } else {
            open.y = goal - left;
        }
        true
    }

    // -- drawing and reading away from the window's thread ----------------

    /// Starts drawing the most wanted part of a page, and reading the words
    /// of a page in view, if none is under way.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.read_next(cx);
        let Some(open) = &mut self.open else {
            return;
        };
        if let Some(settle) = open.settle
            && Instant::now() >= settle
        {
            open.settle = None;
        }
        if open.drawing || self.area.size.height <= px(0.0) {
            return;
        }
        let Some(job) = open.next_job(&self.area, self.dense) else {
            return;
        };
        open.drawing = true;
        let (id, drawer) = (open.id, open.drawer.clone());
        cx.spawn(async move |this, cx| {
            let Job {
                key, scale, area, ..
            } = job;
            let drawn = cx.background_executor().spawn(async move {
                let mut drawer = drawer.lock().ok()?;
                drawer.draw(key.page, scale, area)
            });
            let drawn = drawn.await;
            let _ = this.update(cx, |this, cx| {
                let Some(open) = this.open.as_mut().filter(|open| open.id == id) else {
                    return;
                };
                open.drawing = false;
                let tiles = if job.thumb {
                    &mut open.thumbs
                } else {
                    &mut open.pages
                };
                match drawn {
                    Some(drawn) => {
                        if !drawn.complete {
                            open.damaged.insert(key.page);
                        }
                        tiles.insert(key, drawn.image, drawn.bytes);
                    }
                    None => tiles.fail(key),
                }
                if let Some(times) = &mut this.times {
                    times.drawn();
                }
                this.schedule(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for another look once zooming has paused.
    fn settle_later(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.settle = Some(Instant::now() + SETTLE);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                this.schedule(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn in_view(&self) -> Range<usize> {
        self.open.as_ref().map_or(0..0, |open| {
            let height = f64::from(self.area.size.height.as_f32());
            open.column.visible(open.y, open.y + height, open.zoom)
        })
    }

    fn read_next(&mut self, cx: &mut Context<Self>) {
        let view = self.in_view();
        let Some(open) = &mut self.open else {
            return;
        };
        if open.reading {
            return;
        }
        let aim = open.aim.as_ref().map(|(page, _)| *page);
        let mut wanted = aim.into_iter().chain(view.clone());
        let Some(page) = wanted.find(|page| !open.info.contains_key(page)) else {
            return;
        };
        while open.info.len() >= KEPT_WORDS {
            let far = |page: &usize| page.abs_diff(view.start);
            match open.info.keys().copied().max_by_key(far) {
                Some(old) => open.info.remove(&old),
                None => break,
            };
        }
        open.reading = true;
        let (id, file) = (open.id, open.file.clone());
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                Arc::new(Info {
                    words: read_words(&file, page),
                    links: file.places.links(&file.document, page, &file.pages),
                })
            });
            let info = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.open.as_mut().filter(|open| open.id == id) {
                    open.reading = false;
                    open.info.insert(page, info);
                    this.reach_match();
                    this.read_next(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // -- finding ----------------------------------------------------------

    fn find(&mut self, text: &str, cx: &mut Context<Self>) {
        let start = self.current_page();
        let Some(open) = &mut self.open else {
            return;
        };
        if open.search.text == text {
            return;
        }
        open.search = Search::new(text);
        open.aim = None;
        cx.notify();
        if !open.search.running {
            return;
        }
        let (id, file, finder) = (open.id, open.file.clone(), open.finder.clone());
        let needle = Arc::new(Folded::new(text));
        let text = text.to_owned();
        let count = file.pages.len();
        cx.spawn(async move |this, cx| {
            let mut next = 0;
            loop {
                let (file, finder, needle) = (file.clone(), finder.clone(), needle.clone());
                let slice = cx.background_executor().spawn(async move {
                    finder.run(&file, &needle, |n| (start + n) % count, next)
                });
                let (found, done) = slice.await;
                next = done;
                let more = this.update(cx, |this, cx| {
                    let open = this.open.as_mut();
                    let open = open.filter(|o| o.id == id && o.search.text == text)?;
                    let first = found.first().map(|(page, _)| *page);
                    let begin = first.filter(|_| open.search.current().is_none());
                    for (page, matches) in found {
                        open.search.add(page, matches);
                    }
                    let more = next < count && !open.search.is_full();
                    open.search.running = more;
                    if let Some(page) = begin {
                        open.search.start_at(page);
                        this.show_match(cx);
                    }
                    cx.notify();
                    more.then_some(())
                });
                if !matches!(more, Ok(Some(()))) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Brings the current match into view, at once or when its page is read.
    fn show_match(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.aim = open.search.place();
            self.reach_match();
            self.read_next(cx);
            cx.notify();
        }
    }

    fn reach_match(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some((page, range)) = open.aim.clone() else {
            return;
        };
        let Some(info) = open.info.get(&page) else {
            return;
        };
        open.aim = None;
        let Some(rect) = info.words.rects(range).first().copied() else {
            return;
        };
        let (width, height) = (
            self.area.size.width.as_f32(),
            self.area.size.height.as_f32(),
        );
        let s = open.px();
        let top = open.column.top(page, open.zoom) + f64::from(rect.y * s);
        let bottom = top + f64::from(rect.h * s);
        if top < open.y + 20.0 || bottom > open.y + f64::from(height) - 20.0 {
            open.y = top - f64::from(height) / 3.0;
        }
        let left = open.column.left(page, open.zoom, width, open.x) + rect.x * s;
        if left < 20.0 || left + rect.w * s > width - 20.0 {
            open.x += left - width / 3.0;
        }
        open.goal = None;
        open.pinned = None;
        open.clamp(&self.area);
    }

    // -- selecting and links ----------------------------------------------

    /// The place in the text nearest to a point of the window.
    fn text_at(&self, at: ScreenPoint<Pixels>) -> Option<At> {
        let open = self.open.as_ref()?;
        let spot = open.spot(&self.area, at);
        let words = &open.info(spot.page)?.words;
        Some((spot.page, words.hit(ed_render::Point::new(spot.x, spot.y))))
    }

    fn hover_at(&self, at: ScreenPoint<Pixels>) -> Hover {
        let hover = || {
            let open = self.open.as_ref()?;
            let spot = open.spot(&self.area, at);
            let info = open.info(spot.page)?;
            let p = ed_render::Point::new(spot.x, spot.y);
            let link = info.links.iter().position(|link| {
                let r = link.rect;
                (r.x..r.x + r.w).contains(&p.x) && (r.y..r.y + r.h).contains(&p.y)
            });
            if let Some(link) = link {
                return Some(Hover::Link(spot.page, link));
            }
            info.words.over(p).then_some(Hover::Text)
        };
        hover().unwrap_or_default()
    }

    fn unit(&self, unit: Unit, at: At) -> (At, At) {
        let words = self.open.as_ref().and_then(|open| open.info(at.0));
        let Some(words) = words.map(|info| &info.words) else {
            return (at, at);
        };
        let range = match unit {
            Unit::Letter => at.1..at.1,
            Unit::Word => words.word_at(at.1),
            Unit::Line => words.line_at(at.1),
        };
        ((at.0, range.start), (at.0, range.end))
    }

    fn press(
        &mut self,
        at: ScreenPoint<Pixels>,
        clicks: usize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        self.mouse = at;
        if let Some((down, grip)) = self.bar_at(at) {
            self.drag = Some(Drag::Bar { down, grip });
            self.drag_to(at, cx);
            return;
        }
        let link = match self.hover_at(at) {
            Hover::Link(page, link) => Some((page, link)),
            _ => None,
        };
        let unit = match clicks {
            0 | 1 => Unit::Letter,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        let place = self.text_at(at);
        let held = self.open.as_ref().and_then(|open| open.select);
        let from = match (extend, held, place) {
            (true, Some((from, to)), Some(place)) => {
                // The end that is farther away stays.
                let fixed = if place < from { to } else { from };
                Some((fixed, fixed))
            }
            (_, _, Some(place)) => Some(self.unit(unit, place)),
            _ => None,
        };
        if let Some(open) = &mut self.open {
            open.select = from.filter(|_| !extend).or(open.select);
        }
        self.drag = Some(Drag::Select {
            unit,
            from: from.unwrap_or_default(),
            link: link.filter(|_| !extend && clicks < 2),
            moved: false,
        });
        if extend {
            self.drag_to(at, cx);
        }
        cx.notify();
    }

    fn drag_to(&mut self, at: ScreenPoint<Pixels>, cx: &mut Context<Self>) {
        let away = at - self.mouse;
        self.mouse = at;
        let place = self.text_at(at);
        match &mut self.drag {
            Some(Drag::Bar { down, grip }) => {
                let (down, grip) = (*down, *grip);
                self.drag_bar(at, down, grip);
            }
            Some(Drag::Select {
                unit, from, moved, ..
            }) => {
                if away.x.abs() + away.y.abs() > px(0.0) {
                    *moved = true;
                }
                let (unit, from) = (*unit, *from);
                let Some(place) = place else {
                    return;
                };
                let to = self.unit(unit, place);
                if let Some(open) = &mut self.open {
                    open.select = Some((from.0.min(to.0), from.1.max(to.1)));
                }
            }
            None => return,
        }
        cx.notify();
    }

    fn release(&mut self, at: ScreenPoint<Pixels>, cx: &mut Context<Self>) {
        let drag = self.drag.take();
        if let Some(Drag::Select {
            link: Some((page, link)),
            ..
        }) = drag
            && self.hover_at(at) == Hover::Link(page, link)
            && !self.state().has_selection
        {
            let info = self.open.as_ref().and_then(|open| open.info(page));
            let target = info.and_then(|info| info.links.get(link));
            if let Some(target) = target.map(|link| link.target.clone()) {
                self.follow(&target, cx);
            }
        }
        cx.notify();
    }

    /// Goes where a link or an entry of the outline leads. Only called for
    /// a click.
    fn follow(&mut self, target: &Target, cx: &mut Context<Self>) {
        match target {
            Target::Page { index, y } => self.go_to(*index, *y, cx),
            Target::Web(url) => {
                if let Some(url) = web_address(url) {
                    cx.open_url(url);
                }
            }
        }
    }

    /// Where the link under the mouse leads, to be shown.
    fn link_text(&self) -> Option<String> {
        let Hover::Link(page, link) = self.hover else {
            return None;
        };
        let info = self.open.as_ref()?.info(page)?;
        Some(match &info.links.get(link)?.target {
            Target::Page { index, .. } => format!("Page {}", index + 1),
            Target::Web(url) => url.chars().take(200).collect(),
        })
    }

    /// Moves on while text is selected with the mouse above or below the
    /// pages.
    fn drag_along(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.drag, Some(Drag::Select { moved: true, .. })) {
            return false;
        }
        let (top, bottom) = (self.area.top(), self.area.bottom());
        let beyond = (self.mouse.y - bottom).max(px(0.0)) + (self.mouse.y - top).min(px(0.0));
        if beyond == px(0.0) {
            return false;
        }
        self.scroll_by(f64::from(beyond.as_f32()) * 0.4, false, cx);
        self.drag_to(self.mouse, cx);
        true
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else {
            return;
        };
        let Some((from, to)) = open.select.filter(|(from, to)| from != to) else {
            return;
        };
        let file = open.file.clone();
        let last = to.0.min(file.pages.len() - 1);
        cx.spawn(async move |_, cx| {
            let text = cx.background_executor().spawn(async move {
                let mut out = String::new();
                for page in from.0..=last {
                    let words = read_words(&file, page);
                    let start = if page == from.0 { from.1 } else { 0 };
                    let end = if page == to.0 { to.1 } else { usize::MAX };
                    if page > from.0 {
                        out.push('\n');
                    }
                    out += words.slice(start, end);
                }
                out.replace('\n', "\r\n")
            });
            let text = text.await;
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
        })
        .detach();
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.select = Some(((0, 0), (open.column.len() - 1, usize::MAX)));
            cx.notify();
        }
    }

    /// Something of the page shown is missing.
    fn notice(&self) -> Option<&'static str> {
        let open = self.open.as_ref()?;
        open.damaged
            .contains(&open.page(&self.area))
            .then_some("Some of this page could not be shown: it is damaged or too complex.")
    }

    /// Called for each frame, before it is painted. Returns whether another
    /// one should follow by itself.
    fn frame(&mut self, area: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.resize(area, window.scale_factor());
        let mut moving = self.drag_along(cx);
        moving |= self.glide();
        if let Some(open) = &mut self.open {
            open.pages.next_frame();
            open.thumbs.next_frame();
            let gone = open
                .pages
                .dropped()
                .into_iter()
                .chain(open.thumbs.dropped());
            gone.for_each(|image| cx.drop_image(image, Some(window)));
        }
        self.schedule(cx);
        moving
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
#[cfg(test)]
pub use tests::made;
