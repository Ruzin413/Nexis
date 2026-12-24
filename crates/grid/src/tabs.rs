//! The tabs of the sheets: colors, hiding, moving, copying, and the bar
//! that shows them.

use ed_model::sheet::{SheetPart, SheetState, SheetTab};
use ed_model::sheet_ops::{self, SheetError, SheetOp};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, ScrollHandle,
    Window, div, prelude::*, px, rgb,
};

use crate::book::{Book, SheetMove, rewrite_formula, sheet_index};
use crate::menu::{ContextMenu, Item};
use crate::names::Named;
use crate::paint::TabEditElement;
use crate::view::{Place, SheetEvent, SheetView, TABS_H, Target, theme};

/// The colors offered for a tab, by name.
pub const TAB_COLORS: [(u32, &str); 10] = [
    (0xC00000, "Dark Red"),
    (0xFF0000, "Red"),
    (0xFFC000, "Orange"),
    (0xFFFF00, "Yellow"),
    (0x92D050, "Light Green"),
    (0x00B050, "Green"),
    (0x00B0F0, "Light Blue"),
    (0x0070C0, "Blue"),
    (0x002060, "Dark Blue"),
    (0x7030A0, "Purple"),
];

impl Book {
    pub fn tab(&self, sheet: usize) -> SheetTab {
        self.sheet(sheet).map(|s| s.tab).unwrap_or_default()
    }

    /// The nearest sheet that shows: `sheet`, else one after it, else one
    /// before.
    pub fn shown_sheet(&self, sheet: usize) -> usize {
        let shown = |i: &usize| self.tab(*i).is_shown();
        let after = (sheet..self.sheet_count()).find(shown);
        after
            .or_else(|| (0..sheet.min(self.sheet_count())).rev().find(shown))
            .unwrap_or(0)
    }

    /// The sheets that can be shown again.
    pub fn hidden_sheets(&self) -> Vec<usize> {
        let hidden = |i: &usize| self.tab(*i).state == SheetState::Hidden;
        (0..self.sheet_count()).filter(hidden).collect()
    }

    fn put_tab(&mut self, label: &str, sheet: usize, tab: SheetTab) -> Result<(), SheetError> {
        let part = SheetPart::Tab(tab);
        self.apply(label, &[SheetOp::SetPart { sheet, part }])
    }

    /// `None` for no color.
    pub fn set_tab_color(&mut self, sheet: usize, color: Option<u32>) -> Result<(), SheetError> {
        let tab = SheetTab {
            color,
            ..self.tab(sheet)
        };
        self.put_tab("Tab color", sheet, tab)
    }

    /// Fails for the last sheet that shows.
    pub fn hide_sheet(&mut self, sheet: usize) -> Result<(), SheetError> {
        let tab = SheetTab {
            state: SheetState::Hidden,
            ..self.tab(sheet)
        };
        self.put_tab("Hide sheet", sheet, tab)
    }

    pub fn show_sheets(&mut self, sheets: &[usize]) -> Result<(), SheetError> {
        let show = |&sheet: &usize| SheetOp::SetPart {
            sheet,
            part: SheetPart::Tab(SheetTab {
                state: SheetState::Shown,
                ..self.tab(sheet)
            }),
        };
        let ops: Vec<SheetOp> = sheets.iter().map(show).collect();
        self.apply("Unhide sheets", &ops)
    }

    /// Takes the sheet out at `from` and puts it in at `to`.
    pub fn move_sheet(&mut self, from: usize, to: usize) -> Result<(), SheetError> {
        if from == to {
            return Ok(());
        }
        self.apply("Move sheet", &[SheetOp::MoveSheet { from, to }])
    }

    /// Puts a copy of `sheet` at `to`.
    pub fn copy_sheet(&mut self, sheet: usize, to: usize) -> Result<(), SheetError> {
        let ops = sheet_ops::copy_sheet(self.workbook(), sheet, to, rewrite_formula)?;
        self.apply("Copy sheet", &ops)
    }

    /// Adds an empty sheet with the first free name `SheetN` at `index`.
    pub fn add_sheet_at(&mut self, index: usize) -> Result<(), SheetError> {
        let taken = |n: &str| sheet_index(self.workbook(), n).is_some();
        let mut names = (1..).map(|i| format!("Sheet{i}"));
        let name = names.find(|n| !taken(n)).unwrap_or_default();
        self.apply("Add sheet", &[SheetOp::add_sheet(index, name)])
    }
}

/// What the bar of tabs keeps between frames.
#[derive(Default)]
pub(crate) struct TabBar {
    /// How many of [`Book::sheet_moves`] the view has followed.
    pub seen: usize,
    scroll: ScrollHandle,
    /// The sheet the bar was scrolled to, and how many there were.
    shown: Option<(usize, usize)>,
}

impl TabBar {
    /// For a book that is shown for the first time.
    pub fn of(book: &Book) -> Self {
        TabBar {
            seen: book.sheet_moves().len(),
            ..TabBar::default()
        }
    }
}

/// A tab being dragged.
#[derive(Clone, Copy)]
struct Dragged(usize);

/// What follows the mouse while a tab is dragged.
struct Ghost(String);

impl gpui::Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

pub(crate) fn menu_items(others_shown: bool, hidden: bool) -> Vec<Item> {
    let mut out: Vec<Item> = vec![
        Some(("Insert Sheet", |v, cx| v.insert_sheet(cx))),
        Some(("Rename…", |v, cx| v.rename_sheet(v.sheet, cx))),
        Some(("Duplicate", |v, cx| v.duplicate_sheet(cx))),
        Some(("Move or Copy…", |v, cx| v.ask_to_move_sheet(cx))),
    ];
    if others_shown {
        out.push(Some(("Delete", |v, cx| v.delete_sheet(cx))));
    }
    if others_shown || hidden {
        out.push(None);
    }
    if others_shown {
        out.push(Some(("Hide", |v, cx| v.hide_sheet(cx))));
    }
    if hidden {
        out.push(Some(("Unhide…", |v, cx| v.ask_to_show_sheets(cx))));
    }
    out.push(None);
    out
}

impl SheetView {
    /// Keeps the sheet shown, and the place in each, when sheets came, went
    /// or moved; and leaves a sheet that was hidden.
    pub(crate) fn follow_sheets(&mut self) {
        let moves = self.book.sheet_moves();
        let new = moves.get(self.tabs.seen.min(moves.len())..).unwrap_or(&[]);
        let mut here = Some(self.sheet);
        let mut near = self.sheet;
        for m in new {
            let to = |i: usize| match *m {
                SheetMove::Added(at) => Some(i + usize::from(i >= at)),
                SheetMove::Removed(at) if i == at => None,
                SheetMove::Removed(at) => Some(i - usize::from(i > at)),
                SheetMove::Moved { from, to } => Some(match i {
                    i if i == from => to,
                    i if from < i && i <= to => i - 1,
                    i if to <= i && i < from => i + 1,
                    i => i,
                }),
            };
            here = here.and_then(to);
            near = to(near).unwrap_or(near);
            match *m {
                SheetMove::Added(at) if at <= self.places.len() => {
                    self.places.insert(at, Place::default());
                }
                SheetMove::Removed(at) if at < self.places.len() => {
                    self.places.remove(at);
                }
                SheetMove::Moved { from, to }
                    if from < self.places.len() && to < self.places.len() =>
                {
                    let place = self.places.remove(from);
                    self.places.insert(to, place);
                }
                _ => {}
            }
        }
        let changed = !new.is_empty();
        self.tabs.seen = moves.len();
        let count = self.book.sheet_count();
        self.places.resize(count, Place::default());
        if changed {
            // These know sheets by their numbers.
            self.clip = None;
            self.forget_painter();
            self.reveal = None;
        }
        let kept = here.filter(|i| *i < count && self.book.tab(*i).is_shown());
        match kept {
            Some(sheet) => self.sheet = sheet,
            None => {
                if let Some(here) = here {
                    self.save_place_as(here);
                }
                self.sheet = self.book.shown_sheet(near.min(count.saturating_sub(1)));
                self.load_place();
            }
        }
    }

    /// Runs `f` on the book and shows the sheet it gives, if any.
    fn change_sheets(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize) -> Result<Option<usize>, SheetError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        self.save_place();
        match f(&mut self.book, self.sheet) {
            Ok(to) => {
                self.after_book_change(cx);
                if let Some(to) = to {
                    self.set_sheet(to, cx);
                }
            }
            Err(e) => self.message = Some(first_upper(&e.to_string())),
        }
        self.done(cx);
    }

    /// The number of the sheet shown.
    pub fn shown_sheet(&self) -> usize {
        self.sheet
    }

    /// Adds an empty sheet before the one shown, as Shift+F11 does.
    pub fn insert_sheet(&mut self, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            book.add_sheet_at(sheet)?;
            Ok(Some(sheet))
        });
    }

    /// Adds an empty sheet after the one shown, as the plus sign does.
    pub fn add_sheet(&mut self, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            book.add_sheet_at(sheet + 1)?;
            Ok(Some(sheet + 1))
        });
    }

    /// Deletes the sheet shown. Undo brings it back.
    pub fn delete_sheet(&mut self, cx: &mut Context<Self>) {
        let name = self.book.sheet(self.sheet).map(|s| s.name.clone());
        let used = self.book.sheet(self.sheet);
        let used = used.is_some_and(|s| !s.cells.is_empty() || !s.drawings.is_empty());
        let before = self.book.sheet_count();
        self.change_sheets(cx, |book, sheet| {
            book.remove_sheet(sheet)?;
            Ok(None)
        });
        if used && self.book.sheet_count() < before {
            let name = name.unwrap_or_default();
            self.message = Some(format!("{name} is deleted. Ctrl+Z brings it back."));
        }
    }

    /// Puts a copy right behind the sheet shown.
    pub fn duplicate_sheet(&mut self, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            book.copy_sheet(sheet, sheet + 1)?;
            Ok(Some(sheet + 1))
        });
    }

    /// Moves the sheet shown, or a copy of it, before the one that has the
    /// number `before` now, and shows it.
    pub fn place_sheet(&mut self, before: usize, copy: bool, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            let before = before.min(book.sheet_count());
            if copy {
                book.copy_sheet(sheet, before)?;
                return Ok(Some(before));
            }
            let to = before - usize::from(before > sheet);
            book.move_sheet(sheet, to)?;
            Ok(Some(to))
        });
    }

    pub fn hide_sheet(&mut self, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            book.hide_sheet(sheet)?;
            Ok(None)
        });
    }

    /// Shows hidden sheets again, and goes to the first of them.
    pub fn show_sheets(&mut self, sheets: &[usize], cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, _| {
            book.show_sheets(sheets)?;
            Ok(sheets.first().copied())
        });
    }

    pub fn set_tab_color(&mut self, color: Option<u32>, cx: &mut Context<Self>) {
        self.change_sheets(cx, |book, sheet| {
            if book.tab(sheet).color != color {
                book.set_tab_color(sheet, color)?;
            }
            Ok(None)
        });
    }

    /// Asks the window for the dialog that moves or copies the sheet.
    pub fn ask_to_move_sheet(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            cx.emit(SheetEvent::PlaceSheet);
        }
    }

    /// Asks the window for the list of hidden sheets.
    pub fn ask_to_show_sheets(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            cx.emit(SheetEvent::HiddenSheets);
        }
    }

    /// Goes to the next sheet that shows, or the one before.
    pub fn step_sheet(&mut self, forward: bool, cx: &mut Context<Self>) {
        let shown = |i: &usize| self.book.tab(*i).is_shown();
        let to = match forward {
            true => (self.sheet + 1..self.book.sheet_count()).find(shown),
            false => (0..self.sheet).rev().find(shown),
        };
        if let Some(to) = to {
            self.set_sheet(to, cx);
        }
    }

    fn tab_mouse_down(
        &mut self,
        sheet: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.leave_proposed();
        let renaming = |v: &Self| {
            let target = v.edit.as_ref().map(|ed| ed.target);
            target == Some(Target::SheetName(sheet))
        };
        if renaming(self) {
            return;
        }
        self.set_sheet(sheet, cx);
        if self.sheet != sheet {
            return;
        }
        if e.button == MouseButton::Right {
            if self.finish_edit(cx) {
                self.close_panels();
                self.menu = Some((ContextMenu::Tab, e.position));
            }
        } else if e.click_count == 2 {
            self.rename_sheet(sheet, cx);
        }
        self.done(cx);
    }

    fn drop_tab(&mut self, from: usize, on: usize, copy: bool, cx: &mut Context<Self>) {
        self.set_sheet(from, cx);
        if self.sheet == from && (copy || from != on) {
            self.place_sheet(on + usize::from(on >= from), copy, cx);
        }
    }

    /// The row of colors at the end of the menu of a tab.
    pub(crate) fn render_tab_colors(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.book.tab(self.sheet).color;
        let swatch = |i: usize, color: Option<u32>, name: &'static str| {
            let c = color.unwrap_or(theme::SURFACE);
            div()
                .id(("tab-color", i))
                .size(px(18.))
                .rounded_sm()
                .border_1()
                .border_color(rgb(match now == color {
                    true => theme::TEXT,
                    false => theme::BORDER,
                }))
                .bg(rgb(c))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .when(color.is_none(), |d| d.child("×"))
                .tooltip(move |_, cx| cx.new(|_| Ghost(name.to_owned())).into())
                .on_click(cx.listener(move |v, _, window, cx| {
                    v.menu = None;
                    window.focus(&v.focus, cx);
                    v.set_tab_color(color, cx);
                }))
        };
        let all = TAB_COLORS.iter().enumerate();
        let colors: Vec<_> = std::iter::once(swatch(0, None, "No Color"))
            .chain(all.map(|(i, (c, name))| swatch(i + 1, Some(*c), name)))
            .collect();
        div()
            .px_3()
            .py_1()
            .flex()
            .flex_col()
            .gap_1()
            .child("Tab Color")
            .child(div().flex().gap_1().children(colors))
            .into_any_element()
    }

    pub(crate) fn render_tabs(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.book.sheet_count();
        let shown: Vec<usize> = (0..count)
            .filter(|i| self.book.tab(*i).is_shown())
            .collect();
        if self.tabs.shown != Some((self.sheet, count)) {
            self.tabs.shown = Some((self.sheet, count));
            if let Some(i) = shown.iter().position(|i| *i == self.sheet) {
                self.tabs.scroll.scroll_to_item(i);
            }
        }
        let tabs: Vec<_> = shown.iter().map(|i| self.render_tab(*i, cx)).collect();
        let step = |id: &'static str, sign: &'static str, forward: bool| {
            div()
                .id(id)
                .flex_none()
                .px_1()
                .text_color(rgb(theme::MUTED))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(theme::EXCEL)))
                .child(sign)
                .on_click(cx.listener(move |v, _, window, cx| {
                    window.focus(&v.focus, cx);
                    v.step_sheet(forward, cx);
                }))
        };
        // There are arrows once the tabs do not fit.
        let long = self.tabs.scroll.max_offset().x > px(0.);
        let arrows = long.then(|| [step("tab-before", "◂", false), step("tab-after", "▸", true)]);
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TABS_H))
            .px_2()
            .gap_1()
            .bg(rgb(theme::RIBBON))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .children(arrows.into_iter().flatten())
            .child(
                div()
                    .id("sheet-tabs")
                    .flex()
                    .h_full()
                    .min_w_0()
                    .gap_1()
                    .overflow_x_scroll()
                    .track_scroll(&self.tabs.scroll)
                    .children(tabs)
                    .children(self.render_proposed_tabs(cx)),
            )
            .child(
                div()
                    .id("add-sheet")
                    .named_as(gpui::Role::Button, "New Sheet")
                    .flex_none()
                    .px_2()
                    .text_size(px(16.))
                    .text_color(rgb(theme::MUTED))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::EXCEL)))
                    .child("+")
                    .tooltip(|_, cx| cx.new(|_| Ghost("New Sheet (Shift+F11)".into())).into())
                    .on_click(cx.listener(|this, _, _, cx| this.add_sheet(cx))),
            )
    }

    fn render_tab(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let name = self.book.sheet(i).map(|s| s.name.clone());
        let name = name.unwrap_or_default();
        let active = i == self.sheet && !self.is_viewing_proposed();
        let color = self.book.tab(i).color;
        let target = self.edit.as_ref().map(|e| e.target);
        let renaming = target == Some(Target::SheetName(i));
        let line = match (color, active) {
            (Some(c), _) => c,
            (None, true) => theme::EXCEL,
            (None, false) => theme::RIBBON,
        };
        let ghost = name.clone();
        let tab = div()
            .id(("sheet-tab", i))
            // "Data" alone is a tab of the ribbon as well.
            .named_as(gpui::Role::Tab, format!("Sheet {name}"))
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .px_3()
            .border_color(rgb(line))
            .map(|d| match color {
                Some(_) if !active => d.border_b_4(),
                _ => d.border_b_2(),
            })
            .when(active, |d| {
                d.bg(rgb(theme::SURFACE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::EXCEL))
            })
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                    v.tab_mouse_down(i, e, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, window, cx| {
                    v.tab_mouse_down(i, e, window, cx)
                }),
            );
        if renaming {
            let edit = TabEditElement { view: cx.entity() };
            return tab
                .child(div().w(px(120.)).h(px(20.)).child(edit))
                .into_any_element();
        }
        tab.on_drag(Dragged(i), move |_, _, _, cx| {
            cx.new(|_| Ghost(ghost.clone()))
        })
        .drag_over::<Dragged>(move |style, dragged, _, _| {
            let style = style.border_color(rgb(theme::EXCEL));
            match dragged.0 {
                from if from < i => style.border_r_2(),
                from if from > i => style.border_l_2(),
                _ => style,
            }
        })
        .on_drop(cx.listener(move |v, dragged: &Dragged, window, cx| {
            let copy = window.modifiers().control;
            v.drop_tab(dragged.0, i, copy, cx);
        }))
        .map(|d| match self.proposed_fate(i) {
            None => d.child(name),
            // A proposal would take it out, or call it something else.
            Some(None) => d
                .text_color(rgb(theme::GONE_LINE))
                .child(div().line_through().child(name)),
            Some(Some(new)) => d
                .text_color(rgb(theme::PENDING_TEXT))
                .child(format!("{name} \u{2192} {new}")),
        })
        .into_any_element()
    }
}

fn first_upper(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}
