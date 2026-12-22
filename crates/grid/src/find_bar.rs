//! The find and replace bar over the sheet.

use ed_model::sheet::CellRef;
use gpui::{
    Context, Div, Entity, Focusable, IntoElement, SharedString, Stateful, Subscription, div,
    prelude::*, px, rgb,
};

use crate::field::{Field, FieldEvent};
use crate::find::{Finder, Query};
use crate::form::button;
use crate::nav::Rect;
use crate::view::{SheetView, short_message, theme};

pub(crate) struct FindBar {
    find: Entity<Field>,
    with: Entity<Field>,
    replacing: bool,
    query: Query,
    /// Only the cells that were selected when this was turned on.
    within: Option<Rect>,
    /// What the visible cells are asked while painting.
    pub finder: Option<Finder>,
    /// The matches, for the sheet and version of the book they are from.
    found: (usize, u64, Vec<CellRef>),
    note: Option<String>,
    _watch: [Subscription; 2],
}

impl SheetView {
    /// Opens the find bar, or gives it the caret.
    pub fn open_find(&mut self, replacing: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        self.close_panels();
        if let Some(bar) = &mut self.find {
            bar.replacing |= replacing;
        } else {
            let find = cx.new(|cx| Field::new("", "Find", cx));
            let with = cx.new(|cx| Field::new("", "Replace with", cx));
            let watch = [
                cx.subscribe(&find, |v: &mut Self, _, e, cx| v.find_event(false, *e, cx)),
                cx.subscribe(&with, |v: &mut Self, _, e, cx| v.find_event(true, *e, cx)),
            ];
            // Several cells selected: look among those, as Excel does.
            let within = (!self.is_single()).then(|| self.rect());
            self.find = Some(FindBar {
                find,
                with,
                replacing,
                query: Query::default(),
                within,
                finder: None,
                found: (usize::MAX, 0, Vec::new()),
                note: None,
                _watch: watch,
            });
        }
        if let Some(bar) = &self.find {
            bar.find.update(cx, |f, cx| f.select_all(cx));
            self.focus_next = Some(bar.find.focus_handle(cx));
        }
        self.done(cx);
    }

    pub(crate) fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    fn find_event(&mut self, in_with: bool, e: FieldEvent, cx: &mut Context<Self>) {
        match e {
            FieldEvent::Changed if !in_with => self.query_changed(cx),
            FieldEvent::Enter { .. } if in_with => self.replace_one(cx),
            FieldEvent::Enter { shift } => self.find_next(shift, cx),
            FieldEvent::Arrow { down } => self.find_next(!down, cx),
            FieldEvent::Escape => self.close_find(cx),
            FieldEvent::Tab { .. } => {
                if let Some(bar) = self.find.as_ref().filter(|b| b.replacing) {
                    let to = if in_with { &bar.find } else { &bar.with };
                    to.update(cx, |f, cx| f.select_all(cx));
                    self.focus_next = Some(to.focus_handle(cx));
                    cx.notify();
                }
            }
            FieldEvent::Changed => {}
        }
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(bar) = &mut self.find {
            bar.query.text = bar.find.read(cx).text().to_owned();
            bar.finder = Finder::new(&bar.query);
            bar.found.0 = usize::MAX;
            bar.note = None;
        }
        cx.notify();
    }

    fn change_query(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut FindBar, Rect)) {
        let r = self.rect();
        if let Some(bar) = &mut self.find {
            f(bar, r);
        }
        self.query_changed(cx);
    }

    /// Looks for the matches again if the sheet changed.
    fn update_found(&mut self) {
        let Some(bar) = &mut self.find else { return };
        let now = (self.sheet, self.book.version());
        if (bar.found.0, bar.found.1) != now {
            let found = self.book.matches_shown(self.sheet, &bar.query, bar.within);
            bar.found = (now.0, now.1, found);
        }
    }

    /// Goes to the next match, or the one before.
    pub fn find_next(&mut self, back: bool, cx: &mut Context<Self>) {
        self.update_found();
        let Some(bar) = &mut self.find else {
            return self.open_find(false, cx);
        };
        let (at, found) = (self.sel.active, &bar.found.2);
        let next = if back {
            let i = found.partition_point(|p| *p < at);
            i.checked_sub(1).map_or(found.last(), |i| found.get(i))
        } else {
            found
                .get(found.partition_point(|p| *p <= at))
                .or(found.first())
        };
        bar.note = None;
        if let Some(&to) = next {
            self.show_cell(to, cx);
        }
        cx.notify();
    }

    /// Replaces in the active cell if it matches, and goes to the next one.
    fn replace_one(&mut self, cx: &mut Context<Self>) {
        self.update_found();
        let Some(bar) = &self.find else { return };
        let at = self.sel.active;
        if bar.found.2.binary_search(&at).is_ok() {
            let (query, with) = (bar.query.clone(), bar.with.read(cx).text().to_owned());
            let area = Some(Rect::cell(at));
            let result = self.book.replace_all(self.sheet, &query, &with, area);
            let failed = match &result {
                Ok(r) if r.refused > 0 => Some("That would break the formula".to_owned()),
                Ok(_) => None,
                Err(e) => Some(short_message(e)),
            };
            self.after_book_change(cx);
            if failed.is_some() {
                self.message = failed;
                return cx.notify();
            }
        }
        self.find_next(false, cx);
    }

    fn replace_every(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &self.find else { return };
        let (query, with) = (bar.query.clone(), bar.with.read(cx).text().to_owned());
        let result = self.book.replace_all(self.sheet, &query, &with, bar.within);
        self.after_book_change(cx);
        let note = match result {
            Ok(r) => {
                let cells = |n: usize| {
                    if n == 1 {
                        "1 cell".into()
                    } else {
                        format!("{n} cells")
                    }
                };
                let mut note = format!("Replaced in {}", cells(r.cells));
                if r.refused > 0 {
                    note += &format!("; {} left, the formula would break", cells(r.refused));
                }
                note
            }
            Err(e) => short_message(&e),
        };
        if let Some(bar) = &mut self.find {
            bar.note = Some(note);
        }
        cx.notify();
    }

    pub(crate) fn render_find(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.update_found();
        let bar = self.find.as_ref()?;
        let found = &bar.found.2;
        let status = match (&bar.note, bar.query.text.is_empty()) {
            (Some(note), _) => note.clone(),
            (None, true) => String::new(),
            (None, false) if found.is_empty() => "No matches".into(),
            (None, false) => match found.binary_search(&self.sel.active) {
                Ok(i) => format!("{} of {}", i + 1, found.len()),
                Err(_) => format!("{} found", found.len()),
            },
        };
        let small =
            |id: &'static str, label: &'static str| button(id, label, false).px_2().py_0p5();
        let toggle = |id: &'static str, label: &'static str, on: bool| -> Stateful<Div> {
            small(id, label).when(on, |d| {
                d.bg(rgb(theme::HEADER_ACTIVE))
                    .border_color(rgb(theme::EXCEL))
            })
        };
        let query = &bar.query;
        let line = || div().flex().items_center().gap_1();
        let first = line()
            .child(div().flex_1().min_w_0().child(bar.find.clone()))
            .child(
                small("find-back", "↑").on_click(cx.listener(|v, _, _, cx| v.find_next(true, cx))),
            )
            .child(
                small("find-next", "↓").on_click(cx.listener(|v, _, _, cx| v.find_next(false, cx))),
            )
            .child(small("find-close", "✕").on_click(cx.listener(|v, _, _, cx| v.close_find(cx))));
        let second = bar.replacing.then(|| {
            line()
                .child(div().flex_1().min_w_0().child(bar.with.clone()))
                .child(
                    small("replace-one", "Replace")
                        .on_click(cx.listener(|v, _, _, cx| v.replace_one(cx))),
                )
                .child(
                    small("replace-all", "All")
                        .on_click(cx.listener(|v, _, _, cx| v.replace_every(cx))),
                )
        });
        let options = line()
            .text_size(px(12.))
            .child(
                toggle("find-case", "Match case", query.match_case).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.change_query(cx, |b, _| b.query.match_case = !b.query.match_case)
                    },
                )),
            )
            .child(
                toggle("find-whole", "Whole cell", query.whole_cell).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.change_query(cx, |b, _| b.query.whole_cell = !b.query.whole_cell)
                    },
                )),
            )
            .child(
                toggle("find-within", "In selection", bar.within.is_some()).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.change_query(cx, |b, r| b.within = b.within.is_none().then_some(r))
                    },
                )),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .child(SharedString::from(status)),
            );
        Some(
            div()
                .id("find-bar")
                .occlude()
                .absolute()
                .top(px(34.))
                .right(px(16.))
                .w(px(400.))
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .shadow_md()
                .child(first)
                .children(second)
                .child(options),
        )
    }
}
