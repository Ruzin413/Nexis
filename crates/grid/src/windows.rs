//! Several windows on one workbook. There is one [`SheetView`]; what belongs
//! to a window is put into it while that window is drawn or gets a click, a
//! key or a command, and taken out again for the next one.

use std::mem::{swap, take};
use std::sync::Arc;
use std::time::Instant;

use ed_model::sheet::{CellRef, Split};
use gpui::{
    App, Bounds, Context, Entity, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollWheelEvent, ShapedLine, Styled, Window, WindowId, canvas,
};

use crate::chart_gallery::Gallery;
use crate::filter_menu::FilterMenu;
use crate::find_bar::FindBar;
use crate::form::{Form, NextFocus};
use crate::menu::ContextMenu;
use crate::name_box::NameBox;
use crate::nav::{Rect, Selection};
use crate::objects_view::Placed;
use crate::paint::{Layout, RowHeights};
use crate::validate_form::ListMenu;
use crate::view::{Button, Drag, Editing, Place, SheetView};

/// The windows of a workbook that has more than one.
#[derive(Default)]
pub(crate) struct Windows {
    /// The one whose part is in the view.
    here: Option<WindowId>,
    /// The one the user works in. Another is only `here` while it is drawn
    /// or the mouse is over it.
    front: Option<WindowId>,
    others: Vec<(WindowId, Seat)>,
}

/// What one window has for itself.
pub(crate) struct Seat {
    sheet: usize,
    sel: Selection,
    others: crate::ranges::Others,
    top: u32,
    left: u32,
    places: Vec<Place>,
    tabs: crate::tabs::TabBar,
    scroll_rest: Point<f32>,
    edit: Option<Editing>,
    message: Option<String>,
    layout: Option<Layout>,
    drag: Drag,
    resize_width: Option<(u32, f32)>,
    resize_height: Option<(u32, f32)>,
    menu: Option<(ContextMenu, Point<Pixels>)>,
    caret_line: Option<(ShapedLine, Point<Pixels>)>,
    bar_line: Option<(ShapedLine, Point<Pixels>)>,
    notified: (usize, Selection),
    heights: RowHeights,
    reveal: Option<u32>,
    buttons: Vec<(Button, Bounds<Pixels>)>,
    find: Option<FindBar>,
    form: Option<Form>,
    filter_menu: Option<FilterMenu>,
    list: Option<ListMenu>,
    gallery: Option<Gallery>,
    fit_zoom: bool,
    name_box: Option<NameBox>,
    hovered: Option<CellRef>,
    pressed: Option<(CellRef, Instant)>,
    focus_next: NextFocus,
    paper: crate::page_layout::PageView,
    paged: crate::pages_view::PagesShown,
    marks: Vec<Rect>,
    pivots: crate::pivot_view::Pivots,
    parts: crate::split::Parts,
    groups: crate::outline_view::Groups,
    placed: Vec<Placed>,
    picked: Option<usize>,
    preview: Option<(usize, Arc<ed_chart::Chart>)>,
    objects: crate::objects_view::Objects,
    /// Zoom and bars of each sheet, which the book has for the window here.
    screens: Vec<(u16, Option<Split>)>,
    /// The versions of the book when the window was left: of any change, and
    /// of those that move cells or sheets.
    seen: (u64, u64),
}

impl Seat {
    /// The first cell of another sheet.
    pub(crate) fn go_to(&mut self, sheet: usize) {
        self.sheet = sheet;
        (self.sel, self.top, self.left) = (Selection::default(), 0, 0);
        self.places
            .resize(self.places.len().max(sheet + 1), Place::default());
    }

    pub(crate) fn layout(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }
}

impl SheetView {
    /// A window begins to show the workbook. The first one has the view as
    /// it is; each later one begins with what the window here shows.
    pub fn add_window(&mut self, id: WindowId) {
        if self.windows.here.is_none() {
            (self.windows.here, self.windows.front) = (Some(id), Some(id));
            return;
        }
        if self.shows_in(id) {
            return;
        }
        self.save_place();
        let seat = self.new_seat();
        self.windows.others.push((id, seat));
    }

    /// Another workbook is shown: the other windows begin where this one does.
    pub(crate) fn reset_windows(&mut self) {
        for i in 0..self.windows.others.len() {
            let seat = self.new_seat();
            self.windows.others[i].1 = seat;
        }
    }

    pub(crate) fn new_seat(&self) -> Seat {
        Seat {
            sheet: self.sheet,
            sel: self.sel,
            others: Default::default(),
            top: self.top,
            left: self.left,
            places: self.places.clone(),
            tabs: crate::tabs::TabBar::of(&self.book),
            scroll_rest: Point::default(),
            edit: None,
            message: None,
            layout: None,
            drag: Drag::None,
            resize_width: None,
            resize_height: None,
            menu: None,
            caret_line: None,
            bar_line: None,
            notified: self.notified,
            heights: RowHeights::default(),
            reveal: None,
            buttons: Vec::new(),
            find: None,
            form: None,
            filter_menu: None,
            list: None,
            gallery: None,
            fit_zoom: false,
            name_box: None,
            hovered: None,
            pressed: None,
            focus_next: None,
            paper: Default::default(),
            paged: Default::default(),
            marks: Vec::new(),
            pivots: Default::default(),
            parts: self.parts,
            groups: Default::default(),
            placed: Vec::new(),
            picked: None,
            preview: None,
            objects: Default::default(),
            screens: self.screens(),
            seen: self.versions(),
        }
    }

    /// A window was closed. Returns how many still show the workbook.
    pub fn remove_window(&mut self, id: WindowId) -> usize {
        if self.windows.here == Some(id) {
            match self.windows.others.first() {
                Some((next, _)) => {
                    let next = *next;
                    self.turn_to(next);
                }
                None => self.windows.here = None,
            }
        }
        self.windows.others.retain(|(other, _)| *other != id);
        if self.windows.front == Some(id) {
            self.windows.front = self.windows.here;
        }
        self.window_count()
    }

    pub fn window_count(&self) -> usize {
        usize::from(self.windows.here.is_some()) + self.windows.others.len()
    }

    fn shows_in(&self, id: WindowId) -> bool {
        self.windows.here == Some(id) || self.windows.others.iter().any(|(o, _)| *o == id)
    }

    /// A window gets a click, a key or a command: what was being typed into
    /// a cell in the window before is entered first.
    pub fn enter_window(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self.windows.others.is_empty() || !self.shows_in(id) {
            return;
        }
        if self.windows.front == Some(id) {
            return self.turn_to(id);
        }
        self.back_to_front();
        if self.edit.is_some() {
            // What cannot be entered stays open in its window.
            self.finish_edit(cx);
        }
        self.drag = Drag::None;
        self.windows.front = Some(id);
        self.turn_to(id);
        cx.notify();
    }

    /// Puts the part of a window into the view. Costs one comparison while
    /// the workbook has one window.
    pub fn turn_to(&mut self, id: WindowId) {
        if self.windows.others.is_empty() || self.windows.here == Some(id) {
            return;
        }
        let Some(i) = self.windows.others.iter().position(|(o, _)| *o == id) else {
            return;
        };
        let (_, mut seat) = self.windows.others.swap_remove(i);
        let screens = self.screens();
        let seen = self.versions();
        self.swap_with(&mut seat);
        let screens = std::mem::replace(&mut seat.screens, screens);
        let left = std::mem::replace(&mut seat.seen, seen);
        if let Some(before) = self.windows.here.replace(id) {
            self.windows.others.push((before, seat));
        }
        self.catch_up(left, screens);
    }

    /// After another window was drawn: what happens next, happens in the one
    /// the user works in.
    pub fn back_to_front(&mut self) {
        if let Some(front) = self.windows.front {
            self.turn_to(front);
        }
    }

    /// Whether the user works in this window.
    pub fn is_front(&self, id: WindowId) -> bool {
        self.windows.others.is_empty() || self.windows.front == Some(id)
    }

    /// Follows what the other windows did to the book meanwhile.
    fn catch_up(&mut self, left: (u64, u64), screens: Vec<(u16, Option<Split>)>) {
        let now = self.versions();
        for (place, screen) in self.places.iter_mut().zip(screens) {
            place.screen = Some(screen);
        }
        if left.1 != now.1 {
            // Its sheets follow the book, and what was copied since stays.
            let clip = self.clip.take();
            self.follow_sheets();
            self.clip = clip;
            self.edit = None;
            self.close_panels();
            self.marks.clear();
            self.drawings.picked = None;
            self.drag = Drag::None;
        }
        if left.0 != now.0 {
            self.heights = RowHeights::default();
            self.drop_others();
        }
        for (sheet, place) in self.places.iter_mut().enumerate() {
            if let (Some((zoom, split)), Some(s)) =
                (take(&mut place.screen), self.book.screen_mut(sheet))
            {
                (s.zoom, s.split) = (zoom, split);
            }
        }
    }

    fn screens(&self) -> Vec<(u16, Option<Split>)> {
        let sheets = self.book.workbook().sheets.iter();
        sheets.map(|s| (s.screen.zoom, s.screen.split)).collect()
    }

    fn versions(&self) -> (u64, u64) {
        (self.book.version(), self.book.structure_version())
    }

    pub(crate) fn swap_with(&mut self, seat: &mut Seat) {
        swap(&mut self.sheet, &mut seat.sheet);
        swap(&mut self.sel, &mut seat.sel);
        swap(&mut self.others, &mut seat.others);
        swap(&mut self.top, &mut seat.top);
        swap(&mut self.left, &mut seat.left);
        swap(&mut self.places, &mut seat.places);
        swap(&mut self.tabs, &mut seat.tabs);
        swap(&mut self.scroll_rest, &mut seat.scroll_rest);
        swap(&mut self.edit, &mut seat.edit);
        swap(&mut self.message, &mut seat.message);
        swap(&mut self.layout, &mut seat.layout);
        swap(&mut self.drag, &mut seat.drag);
        swap(&mut self.resize_width, &mut seat.resize_width);
        swap(&mut self.resize_height, &mut seat.resize_height);
        swap(&mut self.menu, &mut seat.menu);
        swap(&mut self.caret_line, &mut seat.caret_line);
        swap(&mut self.bar_line, &mut seat.bar_line);
        swap(&mut self.notified, &mut seat.notified);
        swap(&mut self.heights, &mut seat.heights);
        swap(&mut self.reveal, &mut seat.reveal);
        swap(&mut self.buttons, &mut seat.buttons);
        swap(&mut self.find, &mut seat.find);
        swap(&mut self.form, &mut seat.form);
        swap(&mut self.filter_menu, &mut seat.filter_menu);
        swap(&mut self.list, &mut seat.list);
        swap(&mut self.gallery, &mut seat.gallery);
        swap(&mut self.fit_zoom, &mut seat.fit_zoom);
        swap(&mut self.name_box, &mut seat.name_box);
        swap(&mut self.hovered, &mut seat.hovered);
        swap(&mut self.pressed, &mut seat.pressed);
        swap(&mut self.focus_next, &mut seat.focus_next);
        swap(&mut self.paper, &mut seat.paper);
        swap(&mut self.paged, &mut seat.paged);
        swap(&mut self.marks, &mut seat.marks);
        swap(&mut self.pivots, &mut seat.pivots);
        swap(&mut self.parts, &mut seat.parts);
        swap(&mut self.groups, &mut seat.groups);
        swap(&mut self.drawings.placed, &mut seat.placed);
        swap(&mut self.drawings.picked, &mut seat.picked);
        swap(&mut self.drawings.preview, &mut seat.preview);
        swap(&mut self.drawings.objects, &mut seat.objects);
        // What was copied can be pasted in every window.
        swap(&mut self.drawings.objects.copied, &mut seat.objects.copied);
    }
}

/// The first thing in a window that shows the sheet, once there are two:
/// every use of the mouse in the window is for its own part of the view.
pub fn watch(view: Entity<SheetView>) -> impl IntoElement {
    fn over(view: &Entity<SheetView>, window: &Window, cx: &mut App) {
        let id = window.window_handle().window_id();
        view.update(cx, |v, _| v.turn_to(id));
        let view = view.clone();
        cx.defer(move |cx| view.update(cx, |v, _| v.back_to_front()));
    }
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let v = view.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    let id = window.window_handle().window_id();
                    v.update(cx, |v, cx| v.enter_window(id, cx));
                }
            });
            let v = view.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase.capture() {
                    over(&v, window, cx);
                }
            });
            let v = view.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    over(&v, window, cx);
                }
            });
            window.on_mouse_event(move |_: &ScrollWheelEvent, phase, window, cx| {
                if phase.capture() {
                    over(&view, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}
