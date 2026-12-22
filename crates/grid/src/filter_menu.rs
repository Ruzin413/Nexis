//! The list that opens from a filtered table's header, and the dialog for
//! conditions.

use std::collections::HashSet;

use ed_model::sheet::{Compare, Condition, Criteria};
use gpui::{
    Context, Entity, Focusable, IntoElement, Pixels, Point, SharedString, Subscription, anchored,
    deferred, div, prelude::*, px, rgb, uniform_list,
};

use crate::field::{Field, FieldEvent};
use crate::filter::Choice;
use crate::form::{Control, Dialog, Row, button, check_box, choice, chosen, text};
use crate::menu::popup;
use crate::nav::{Dir, Rect};
use crate::sort::SortKey;
use crate::view::{SheetView, short_message, theme};

const ROW: f32 = 24.0;

pub(crate) struct FilterMenu {
    /// Counted from the left of the filter.
    column: u32,
    pos: Point<Pixels>,
    search: Entity<Field>,
    choices: Vec<Choice>,
    /// Which of `choices` stay.
    on: Vec<bool>,
    /// The places in `choices` that the search leaves.
    listed: Vec<usize>,
    /// The column has a condition.
    active: bool,
    _watch: Subscription,
}

impl FilterMenu {
    fn list(&mut self, search: &str) {
        let wanted = search.trim().to_lowercase();
        self.listed = (0..self.choices.len())
            .filter(|&i| self.choices[i].shown.to_lowercase().contains(&wanted))
            .collect();
    }

    fn all_on(&self) -> bool {
        self.listed.iter().all(|&i| self.on[i])
    }
}

impl SheetView {
    /// Opens the list of a column of the filter, counted from its left.
    pub(crate) fn open_filter(&mut self, column: u32, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some(filter) = self.book.filter(self.sheet) else {
            return;
        };
        let criteria = filter.columns.get(&column);
        let choices = self.book.filter_choices(self.sheet, column);
        let on = match criteria {
            Some(Criteria::Values { shown, blanks }) => {
                let kept: HashSet<String> = shown.iter().map(|s| s.to_lowercase()).collect();
                let keeps = |c: &Choice| match c.shown.is_empty() {
                    true => *blanks,
                    false => kept.contains(&c.shown.to_lowercase()),
                };
                choices.iter().map(keeps).collect()
            }
            _ => vec![true; choices.len()],
        };
        let active = criteria.is_some();
        self.close_panels();
        let search = cx.new(|cx| Field::new("", "Search", cx));
        let watch = cx.subscribe(&search, |v: &mut SheetView, f, e, cx| match e {
            FieldEvent::Changed => {
                let text = f.read(cx).text().to_owned();
                if let Some(m) = &mut v.filter_menu {
                    m.list(&text);
                }
                cx.notify();
            }
            FieldEvent::Enter { .. } => v.apply_filter_list(cx),
            FieldEvent::Escape => v.close_filter(cx),
            _ => {}
        });
        self.focus_next = Some(search.focus_handle(cx));
        self.filter_menu = Some(FilterMenu {
            column,
            pos,
            search,
            listed: (0..choices.len()).collect(),
            choices,
            on,
            active,
            _watch: watch,
        });
        self.done(cx);
    }

    fn close_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_menu = None;
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    /// Filters by the checked values: those the search found, if there is
    /// one.
    fn apply_filter_list(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.filter_menu.take() else {
            return;
        };
        let searched = m.listed.len() < m.choices.len();
        let keep: Vec<&Choice> = m
            .listed
            .iter()
            .filter(|&&i| m.on[i])
            .map(|&i| &m.choices[i])
            .collect();
        if keep.is_empty() {
            self.message = Some("Check at least one value to show".into());
        } else if searched || keep.len() < m.choices.len() {
            let blanks = keep.iter().any(|c| c.shown.is_empty());
            let shown = keep.iter().filter(|c| !c.shown.is_empty());
            let shown = shown.map(|c| c.shown.clone()).collect();
            self.set_criteria(m.column, Some(Criteria::Values { shown, blanks }), cx);
        } else {
            self.set_criteria(m.column, None, cx);
        }
        self.close_filter(cx);
    }

    fn set_criteria(&mut self, column: u32, to: Option<Criteria>, cx: &mut Context<Self>) {
        let result = self.book.filter_column(self.sheet, column, to);
        self.message = result.err().map(|e| short_message(&e));
        self.show_selection();
        self.after_book_change(cx);
    }

    /// Moves off a row that no longer shows.
    fn show_selection(&mut self) {
        let at = self.book.visible(self.sheet, self.sel.active, Dir::Down);
        if at != self.sel.active {
            self.go(at, false);
        }
    }

    /// Puts filter buttons on the table around the selection, or takes the
    /// filter away.
    pub fn toggle_filter(&mut self, cx: &mut Context<Self>) {
        self.formatting(cx, |book, sheet, r| {
            if book.filter(sheet).is_some() {
                return book.set_filter(sheet, None);
            }
            let (table, _) = book.table_at(sheet, r);
            if book.is_blank(sheet, table) {
                return Err(crate::BookError::Refused(
                    "There is nothing to filter here. Select a cell in a table",
                ));
            }
            book.set_filter(sheet, Some(table))
        });
    }

    fn sort_by_filter(&mut self, descending: bool, cx: &mut Context<Self>) {
        let Some(m) = self.filter_menu.take() else {
            return;
        };
        self.formatting(cx, |book, sheet, _| {
            let Some(range) = book.filter(sheet).map(|f| Rect::from(f.range)) else {
                return Ok(());
            };
            let (table, _) = book.table_at(sheet, range);
            let col = range.left + m.column;
            book.sort(sheet, table, &[SortKey { col, descending }], true)
        });
        self.close_filter(cx);
    }

    fn open_condition(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.filter_menu.take() else {
            return;
        };
        let criteria = self
            .book
            .filter(self.sheet)
            .and_then(|f| f.columns.get(&m.column))
            .cloned();
        let (first, second, both) = match criteria {
            Some(Criteria::Custom {
                first,
                second,
                both,
            }) => (Some(first), second, both),
            _ => (None, None, true),
        };
        let read = |c: Option<Condition>, none: usize| c.map_or((none, String::new()), read_test);
        let (op1, text1) = read(first, 0);
        let (op2, text2) = read(second, 0);
        let controls = vec![
            choice(&TESTS[1..], op1.saturating_sub(1)),
            self.new_field(&text1, "Value", cx),
            choice(&["And", "Or"], usize::from(!both)),
            choice(&TESTS, op2),
            self.new_field(&text2, "Value", cx),
        ];
        let column = m.column;
        self.open_form(FilterBy { column }, controls, cx);
    }

    pub(crate) fn render_filter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let m = self.filter_menu.as_ref()?;
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                .child(label)
        };
        let all = m.all_on();
        let view = cx.entity();
        let list = uniform_list("filter-values", m.listed.len(), move |range, _, cx| {
            let v = view.read(cx);
            let Some(m) = &v.filter_menu else {
                return Vec::new();
            };
            let rows = range.filter_map(|n| {
                let i = *m.listed.get(n)?;
                Some((i, m.on[i], m.choices[i].clone()))
            });
            let rows: Vec<_> = rows.collect();
            rows.into_iter()
                .map(|(i, on, c)| {
                    let view = view.clone();
                    let name = match c.shown.is_empty() {
                        true => "(Blanks)".to_owned(),
                        false => c.shown.replace(['\r', '\n'], " "),
                    };
                    div()
                        .id(("filter-value", i))
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(ROW))
                        .px_2()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::RIBBON)))
                        .child(check_box(on))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(name)),
                        )
                        .child(
                            div()
                                .text_color(rgb(theme::MUTED))
                                .child(SharedString::from(c.count.to_string())),
                        )
                        .on_click(move |_, _, cx| {
                            view.update(cx, |v, cx| {
                                if let Some(m) = &mut v.filter_menu {
                                    m.on[i] = !m.on[i];
                                }
                                cx.notify();
                            })
                        })
                })
                .collect()
        })
        .h(px((m.listed.len() as f32 * ROW).clamp(ROW, 240.0)));
        let body = popup()
            .w(px(270.))
            .child(
                item("filter-up", "Sort A to Z, smallest first")
                    .on_click(cx.listener(|v, _, _, cx| v.sort_by_filter(false, cx))),
            )
            .child(
                item("filter-down", "Sort Z to A, largest first")
                    .on_click(cx.listener(|v, _, _, cx| v.sort_by_filter(true, cx))),
            )
            .child(
                item("filter-by", "Filter by a condition…")
                    .on_click(cx.listener(|v, _, _, cx| v.open_condition(cx))),
            )
            .when(m.active, |d| {
                d.child(
                    item("filter-clear", "Show all of this column").on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(m) = &v.filter_menu {
                                v.set_criteria(m.column, None, cx);
                            }
                            v.close_filter(cx);
                        },
                    )),
                )
            })
            .child(div().p_1().child(m.search.clone()))
            .child(
                div()
                    .id("filter-all")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(ROW))
                    .px_2()
                    .cursor_pointer()
                    .child(check_box(all))
                    .child(match m.listed.len() < m.choices.len() {
                        true => "All that match the search",
                        false => "All",
                    })
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(m) = &mut v.filter_menu {
                            for &i in &m.listed {
                                m.on[i] = !all;
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .p_1()
                    .child(
                        button("filter-cancel", "Cancel", false)
                            .on_click(cx.listener(|v, _, _, cx| v.close_filter(cx))),
                    )
                    .child(
                        button("filter-ok", "OK", true)
                            .on_click(cx.listener(|v, _, _, cx| v.apply_filter_list(cx))),
                    ),
            )
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.filter_menu = None;
                cx.notify();
            }));
        Some(deferred(anchored().position(m.pos).snap_to_window().child(body)).with_priority(1))
    }
}

const TESTS: [&str; 13] = [
    "(none)",
    "equals",
    "does not equal",
    "is greater than",
    "is greater than or equal to",
    "is less than",
    "is less than or equal to",
    "begins with",
    "does not begin with",
    "ends with",
    "does not end with",
    "contains",
    "does not contain",
];

/// `~` in front of what a condition would read as a wildcard.
fn literal(text: &str) -> String {
    text.replace('~', "~~")
        .replace('*', "~*")
        .replace('?', "~?")
}

/// The condition for a place in [`TESTS`]; `None` for no condition.
fn write_test(test: usize, value: &str) -> Option<Condition> {
    use Compare as C;
    let (op, value) = match test {
        1 => (C::Equal, value.to_owned()),
        2 => (C::NotEqual, value.to_owned()),
        3 => (C::Greater, value.to_owned()),
        4 => (C::GreaterOrEqual, value.to_owned()),
        5 => (C::Less, value.to_owned()),
        6 => (C::LessOrEqual, value.to_owned()),
        7 | 8 => (C::Equal, format!("{}*", literal(value))),
        9 | 10 => (C::Equal, format!("*{}", literal(value))),
        11 | 12 => (C::Equal, format!("*{}*", literal(value))),
        _ => return None,
    };
    let op = match test {
        8 | 10 | 12 => C::NotEqual,
        _ => op,
    };
    Some(Condition { op, value })
}

/// The place in [`TESTS`] of a condition, and its value.
fn read_test(c: Condition) -> (usize, String) {
    let inner = c.value.trim_matches('*');
    let not = usize::from(c.op == Compare::NotEqual);
    let plain = inner
        .replace("~*", "*")
        .replace("~?", "?")
        .replace("~~", "~");
    if matches!(c.op, Compare::Equal | Compare::NotEqual) && literal(&plain) == inner {
        for (test, form) in [
            (7, format!("{inner}*")),
            (9, format!("*{inner}")),
            (11, format!("*{inner}*")),
        ] {
            if !inner.is_empty() && form == c.value {
                return (test + not, plain);
            }
        }
    }
    let test = match c.op {
        Compare::Equal => 1,
        Compare::NotEqual => 2,
        Compare::Greater => 3,
        Compare::GreaterOrEqual => 4,
        Compare::Less => 5,
        Compare::LessOrEqual => 6,
    };
    (test, c.value)
}

struct FilterBy {
    column: u32,
}

impl Dialog for FilterBy {
    fn title(&self) -> SharedString {
        "Show rows where the value".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("", [0, 1]), Row::new("", [2])];
        rows.push(match chosen(controls, 3) {
            0 => Row::new("", [3]),
            _ => Row::new("", [3, 4]),
        });
        rows
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let first = write_test(chosen(controls, 0) + 1, &text(controls, 1, cx));
        let criteria = first.map(|first| Criteria::Custom {
            first,
            second: write_test(chosen(controls, 3), &text(controls, 4, cx)),
            both: chosen(controls, 2) == 0,
        });
        view.set_criteria(self.column, criteria, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_read_back_as_they_were_chosen() {
        for value in ["10", "काठ", "a*b", "50%?", "~x"] {
            for test in 1..TESTS.len() {
                let c = write_test(test, value).unwrap();
                assert_eq!(read_test(c), (test, value.to_owned()), "{test}");
            }
        }
        // As the filter reads it: a star stands for any text.
        let c = write_test(11, "5*").unwrap();
        assert_eq!((c.op, c.value.as_str()), (Compare::Equal, "*5~**"));
        assert_eq!(write_test(0, "x"), None);
    }
}
