//! The list that opens from a filtered table's header, and the dialog for
//! conditions.

use std::collections::HashSet;

use ed_formula::parse_number;
use ed_model::sheet::{Compare, Condition, Criteria, DateGroup};
use gpui::{
    Context, Entity, Focusable, IntoElement, Pixels, Point, SharedString, Subscription, anchored,
    deferred, div, prelude::*, px, rgb, uniform_list,
};

use crate::dates::western_digits;
use crate::entry::number_edit_text;
use crate::field::{Field, FieldEvent};
use crate::filter::{Choice, FilterColumn, FilterOf};
use crate::form::{Control, Dialog, Row, button, check_box, choice, chosen, text};
use crate::menu::popup;
use crate::names::Named;
use crate::nav::{Dir, Rect};
use crate::sort::SortKey;
use crate::view::{SheetView, short_message, theme};

const ROW: f32 = 24.0;

/// What a column mostly holds, which decides the conditions offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Texts,
    Numbers,
    Dates,
}

impl Holds {
    fn of(choices: &[Choice]) -> Holds {
        let (mut texts, mut numbers, mut dates) = (0, 0, 0);
        for c in choices.iter().filter(|c| !c.shown.is_empty()) {
            match c {
                Choice { date: Some(_), .. } => dates += c.count,
                Choice { number: true, .. } => numbers += c.count,
                _ => texts += c.count,
            }
        }
        match () {
            _ if dates > numbers && dates > texts => Holds::Dates,
            _ if numbers > texts => Holds::Numbers,
            _ => Holds::Texts,
        }
    }
}

/// What a line of the conditions list does.
#[derive(Clone, Copy)]
enum Preset {
    /// Opens the dialog with these places in [`TESTS`] chosen.
    Ask(usize, usize),
    Top,
    Dynamic(&'static str),
}

fn presets(holds: Holds) -> Vec<(&'static str, Preset)> {
    use Preset::{Ask, Dynamic, Top};
    match holds {
        Holds::Texts => vec![
            ("Equals…", Ask(1, 0)),
            ("Does not equal…", Ask(2, 0)),
            ("Begins with…", Ask(7, 0)),
            ("Ends with…", Ask(9, 0)),
            ("Contains…", Ask(11, 0)),
            ("Does not contain…", Ask(12, 0)),
        ],
        Holds::Numbers => vec![
            ("Equals…", Ask(1, 0)),
            ("Does not equal…", Ask(2, 0)),
            ("Greater than…", Ask(3, 0)),
            ("Greater than or equal to…", Ask(4, 0)),
            ("Less than…", Ask(5, 0)),
            ("Less than or equal to…", Ask(6, 0)),
            ("Between…", Ask(4, 6)),
            ("Top 10…", Top),
            ("Above average", Dynamic("aboveAverage")),
            ("Below average", Dynamic("belowAverage")),
        ],
        Holds::Dates => vec![
            ("On…", Ask(1, 0)),
            ("Before…", Ask(5, 0)),
            ("After…", Ask(3, 0)),
            ("Between…", Ask(4, 6)),
            ("Tomorrow", Dynamic("tomorrow")),
            ("Today", Dynamic("today")),
            ("Yesterday", Dynamic("yesterday")),
            ("Next week", Dynamic("nextWeek")),
            ("This week", Dynamic("thisWeek")),
            ("Last week", Dynamic("lastWeek")),
            ("Next month", Dynamic("nextMonth")),
            ("This month", Dynamic("thisMonth")),
            ("Last month", Dynamic("lastMonth")),
            ("Next quarter", Dynamic("nextQuarter")),
            ("This quarter", Dynamic("thisQuarter")),
            ("Last quarter", Dynamic("lastQuarter")),
            ("Next year", Dynamic("nextYear")),
            ("This year", Dynamic("thisYear")),
            ("Last year", Dynamic("lastYear")),
            ("Year to date", Dynamic("yearToDate")),
        ],
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A line of the list of values.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// A place in the choices.
    Value(usize),
    /// A year or month and the places of its days, which show when it is
    /// open.
    Group(DateGroup, Vec<usize>),
}

/// The lines for the choices at `listed`. Dates stand under their year and
/// month, closed unless in `open`.
fn lines(choices: &[Choice], listed: &[usize], open: &HashSet<DateGroup>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    // The places in `out` of the year and the month being added to. A closed
    // month of a closed year has none.
    let mut year: Option<(DateGroup, usize)> = None;
    let mut month: Option<(DateGroup, usize)> = None;
    for &i in listed {
        let Some(day) = choices[i].date else {
            out.push(Line::Value(i));
            continue;
        };
        let m = DateGroup { day: None, ..day };
        let y = DateGroup { month: None, ..m };
        if year.is_none_or(|(g, _)| g != y) {
            year = Some((y, out.len()));
            month = None;
            out.push(Line::Group(y, Vec::new()));
        }
        if open.contains(&y) && month.is_none_or(|(g, _)| g != m) {
            month = Some((m, out.len()));
            out.push(Line::Group(m, Vec::new()));
        }
        for (_, at) in [year, month].into_iter().flatten() {
            if let Line::Group(_, days) = &mut out[at] {
                days.push(i);
            }
        }
        if month.is_some() && open.contains(&m) {
            out.push(Line::Value(i));
        }
    }
    out
}

/// The largest groups that name exactly the days at `keep`.
fn date_groups(choices: &[Choice], on: &[bool], keep: &[usize]) -> Vec<DateGroup> {
    let month = |d: DateGroup| DateGroup { day: None, ..d };
    let year = |d: DateGroup| DateGroup {
        day: None,
        month: None,
        ..d
    };
    // Groups with a day that is not kept.
    let mut partial = HashSet::new();
    let kept: HashSet<usize> = keep.iter().copied().collect();
    for (i, c) in choices.iter().enumerate() {
        if let Some(d) = c.date
            && !(on[i] && kept.contains(&i))
        {
            partial.insert(month(d));
            partial.insert(year(d));
        }
    }
    let mut out = Vec::new();
    for d in keep.iter().filter_map(|&i| choices[i].date) {
        let whole = [year(d), month(d)]
            .into_iter()
            .find(|g| !partial.contains(g));
        let group = whole.unwrap_or(d);
        if out.last() != Some(&group) {
            out.push(group);
        }
    }
    out
}

pub(crate) struct FilterMenu {
    column: FilterColumn,
    pos: Point<Pixels>,
    search: Entity<Field>,
    choices: Vec<Choice>,
    /// Which of `choices` stay.
    on: Vec<bool>,
    /// The places in `choices` that the search leaves.
    listed: Vec<usize>,
    /// Years and months whose days show.
    open: HashSet<DateGroup>,
    lines: Vec<Line>,
    holds: Holds,
    /// The conditions show in place of the values.
    conditions: bool,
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
        self.lines = lines(&self.choices, &self.listed, &self.open);
    }

    fn toggle_open(&mut self, group: DateGroup) {
        if !self.open.remove(&group) {
            self.open.insert(group);
        }
        self.lines = lines(&self.choices, &self.listed, &self.open);
    }

    fn all_on(&self) -> bool {
        self.listed.iter().all(|&i| self.on[i])
    }
}

impl SheetView {
    /// Opens the list of a column of a filter.
    pub(crate) fn open_filter(
        &mut self,
        column: FilterColumn,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some(filter) = self.book.filter_of(self.sheet, column.of) else {
            return;
        };
        let criteria = filter.columns.get(&column.column);
        let choices = self.book.filter_choices(self.sheet, column);
        let on = match criteria {
            Some(Criteria::Values {
                shown,
                blanks,
                dates,
            }) => {
                let kept: HashSet<String> = shown.iter().map(|s| s.to_lowercase()).collect();
                let covers = |g: &DateGroup, d: DateGroup| {
                    g.year == d.year
                        && g.month.is_none_or(|m| d.month == Some(m))
                        && g.day.is_none_or(|day| d.day == Some(day))
                };
                let keeps = |c: &Choice| match c.shown.is_empty() {
                    true => *blanks,
                    false => {
                        kept.contains(&c.shown.to_lowercase())
                            || c.date.is_some_and(|d| dates.iter().any(|g| covers(g, d)))
                    }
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
        let listed: Vec<usize> = (0..choices.len()).collect();
        // One year needs no opening.
        let years: HashSet<i32> = choices.iter().filter_map(|c| Some(c.date?.year)).collect();
        let single = years.iter().filter(|_| years.len() == 1);
        let open = single.map(|&year| DateGroup {
            year,
            month: None,
            day: None,
        });
        let open = open.collect();
        self.filter_menu = Some(FilterMenu {
            column,
            pos,
            search,
            lines: lines(&choices, &listed, &open),
            listed,
            open,
            holds: Holds::of(&choices),
            conditions: false,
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
        let keep: Vec<usize> = m.listed.iter().copied().filter(|&i| m.on[i]).collect();
        if keep.is_empty() {
            self.message = Some("Check at least one value to show".into());
        } else if searched || keep.len() < m.choices.len() {
            let kept = keep.iter().map(|&i| &m.choices[i]);
            let blanks = kept.clone().any(|c| c.shown.is_empty());
            let shown = kept.filter(|c| !c.shown.is_empty() && c.date.is_none());
            let shown = shown.map(|c| c.shown.clone()).collect();
            let criteria = Criteria::Values {
                shown,
                blanks,
                dates: date_groups(&m.choices, &m.on, &keep),
            };
            self.set_criteria(m.column, Some(criteria), cx);
        } else {
            self.set_criteria(m.column, None, cx);
        }
        self.close_filter(cx);
    }

    fn set_criteria(&mut self, column: FilterColumn, to: Option<Criteria>, cx: &mut Context<Self>) {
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
        let at = self.sel.active;
        self.formatting(cx, |book, sheet, r| {
            if let FilterOf::Table(id) = book.filter_for(sheet, at) {
                let on = book.filter_of(sheet, FilterOf::Table(id)).is_some();
                return book.set_table_filter(sheet, id, !on);
            }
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
            let filter = book.filter_of(sheet, m.column.of);
            let Some(range) = filter.map(|f| Rect::from(f.range)) else {
                return Ok(());
            };
            let (table, _) = book.table_at(sheet, range);
            let col = range.left + m.column.column;
            book.sort(sheet, table, &[SortKey { col, descending }], true)
        });
        self.close_filter(cx);
    }

    /// Opens the dialog for two conditions, with these places in [`TESTS`]
    /// chosen, or with those of the column.
    fn open_condition(&mut self, ask: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let Some(m) = self.filter_menu.take() else {
            return;
        };
        let criteria = self
            .book
            .filter_of(self.sheet, m.column.of)
            .and_then(|f| f.columns.get(&m.column.column))
            .cloned();
        let (first, second, both) = match criteria {
            Some(Criteria::Custom {
                first,
                second,
                both,
            }) => (Some(first), second, both),
            _ => (None, None, true),
        };
        let dates = m.holds == Holds::Dates;
        let date1904 = self.book.workbook().date1904;
        let read = |c: Option<Condition>, none: usize| {
            let (test, value) = c.map_or((none, String::new()), read_test);
            // A day is stored as its number.
            let day = value.parse().ok().filter(|_| dates);
            let day = day.map(|n| number_edit_text(n, "m/d/yyyy", date1904));
            (test, day.unwrap_or(value))
        };
        let (mut op1, mut text1) = read(first, 0);
        let (mut op2, mut text2) = read(second, 0);
        if let Some((a, b)) = ask {
            if (op1, op2) != (a, b) {
                (text1, text2) = (String::new(), String::new());
            }
            (op1, op2) = (a, b);
        }
        let hint = if dates { "Date" } else { "Value" };
        let controls = vec![
            choice(&TESTS[1..], op1.saturating_sub(1)),
            self.new_field(&text1, hint, cx),
            choice(&["And", "Or"], usize::from(!both)),
            choice(&TESTS, op2),
            self.new_field(&text2, hint, cx),
        ];
        let column = m.column;
        self.open_form(FilterBy { column, dates }, controls, cx);
    }

    fn use_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        match preset {
            Preset::Ask(a, b) => self.open_condition(Some((a, b)), cx),
            Preset::Dynamic(name) => {
                if let Some(m) = self.filter_menu.take() {
                    self.set_criteria(m.column, Some(Criteria::Dynamic(name.into())), cx);
                }
                self.close_filter(cx);
            }
            Preset::Top => {
                let Some(m) = self.filter_menu.take() else {
                    return;
                };
                let FilterColumn { of, column } = m.column;
                let filter = self.book.filter_of(self.sheet, of);
                let (count, percent, bottom) = match filter.and_then(|f| f.columns.get(&column)) {
                    Some(Criteria::Top {
                        count,
                        percent,
                        bottom,
                    }) => (*count, *percent, *bottom),
                    _ => (10.0, false, false),
                };
                let controls = vec![
                    choice(&["Largest", "Smallest"], usize::from(bottom)),
                    self.new_field(&count.to_string(), "How many", cx),
                    choice(&["Items", "Percent"], usize::from(percent)),
                ];
                self.open_form(TopTen { column: m.column }, controls, cx);
            }
        }
    }

    /// Checks these values, or takes the checks away when all have one.
    fn toggle_values(&mut self, places: &[usize], cx: &mut Context<Self>) {
        if let Some(m) = &mut self.filter_menu {
            let on = !places.iter().all(|&i| m.on[i]);
            for &i in places {
                m.on[i] = on;
            }
        }
        cx.notify();
    }

    fn filter_line(
        m: &FilterMenu,
        n: usize,
        view: &Entity<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let line = m.lines.get(n)?.clone();
        let (places, group) = match line {
            Line::Value(i) => (vec![i], None),
            Line::Group(g, days) => (days, Some(g)),
        };
        let first = &m.choices[*places.first()?];
        let count: usize = places.iter().map(|&i| m.choices[i].count).sum();
        let name = match (group, first.date) {
            (
                Some(DateGroup {
                    month: None, year, ..
                }),
                _,
            ) => year.to_string(),
            (Some(DateGroup { month: Some(k), .. }), _) => MONTHS
                .get(usize::from(k).wrapping_sub(1))
                .copied()
                .unwrap_or_default()
                .to_owned(),
            (None, Some(d)) => d.day.unwrap_or_default().to_string(),
            _ if first.shown.is_empty() => "(Blanks)".to_owned(),
            _ => first.shown.replace(['\r', '\n'], " "),
        };
        let depth = match (group, first.date) {
            (Some(g), _) => u8::from(g.month.is_some()),
            (None, Some(_)) => 2,
            _ => 0,
        };
        let all = places.iter().all(|&i| m.on[i]);
        let some = places.iter().any(|&i| m.on[i]);
        let arrow = group.map(|g| {
            let view = view.clone();
            div()
                .id(("filter-open", n))
                .w(px(14.))
                .flex_none()
                .text_color(rgb(theme::MUTED))
                .child(if m.open.contains(&g) { "▾" } else { "▸" })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    view.update(cx, |v, cx| {
                        if let Some(m) = &mut v.filter_menu {
                            m.toggle_open(g);
                        }
                        cx.notify();
                    })
                })
        });
        let view = view.clone();
        let line = div()
            .id(("filter-value", n))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .h(px(ROW))
            .pl(px(8. + 16. * f32::from(depth)))
            .pr_2()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::RIBBON)))
            .children(arrow)
            .child(match some && !all {
                true => check_box(false).text_color(rgb(theme::EXCEL)).child("–"),
                false => check_box(all),
            })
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
                    .child(SharedString::from(count.to_string())),
            )
            .on_click(move |_, _, cx| view.update(cx, |v, cx| v.toggle_values(&places, cx)));
        Some(line)
    }

    pub(crate) fn render_filter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let m = self.filter_menu.as_ref()?;
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .named_as(gpui::Role::MenuItem, label)
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                .child(label)
        };
        let all = m.all_on();
        let view = cx.entity();
        let list = uniform_list("filter-values", m.lines.len(), move |range, _, cx| {
            let Some(m) = &view.read(cx).filter_menu else {
                return Vec::new();
            };
            range
                .filter_map(|n| Self::filter_line(m, n, &view))
                .collect()
        })
        .h(px((m.lines.len() as f32 * ROW).clamp(ROW, 240.0)));
        let (conditions, up, down) = match m.holds {
            Holds::Texts => ("Text filters  ▸", "Sort A to Z", "Sort Z to A"),
            Holds::Numbers => (
                "Number filters  ▸",
                "Sort smallest to largest",
                "Sort largest to smallest",
            ),
            Holds::Dates => (
                "Date filters  ▸",
                "Sort oldest to newest",
                "Sort newest to oldest",
            ),
        };
        let close = cx.listener(|v: &mut Self, _: &gpui::MouseDownEvent, _, cx| {
            v.filter_menu = None;
            cx.notify();
        });
        let place = |body| deferred(anchored().position(m.pos).snap_to_window().child(body));
        if m.conditions {
            let back = item("filter-back", "◂  Back").on_click(cx.listener(|v, _, _, cx| {
                if let Some(m) = &mut v.filter_menu {
                    m.conditions = false;
                }
                cx.notify();
            }));
            let list = presets(m.holds).into_iter().map(|(name, preset)| {
                item(name, name).on_click(cx.listener(move |v, _, _, cx| v.use_preset(preset, cx)))
            });
            let list: Vec<_> = list.collect();
            let body = popup()
                .w(px(270.))
                .max_h(px(480.))
                .overflow_y_scroll()
                .child(back)
                .children(list)
                .child(
                    item("filter-custom", "Two conditions…")
                        .on_click(cx.listener(|v, _, _, cx| v.open_condition(None, cx))),
                )
                .on_mouse_down_out(close);
            return Some(place(body).with_priority(1));
        }
        let body = popup()
            .w(px(270.))
            .child(
                item("filter-up", up)
                    .on_click(cx.listener(|v, _, _, cx| v.sort_by_filter(false, cx))),
            )
            .child(
                item("filter-down", down)
                    .on_click(cx.listener(|v, _, _, cx| v.sort_by_filter(true, cx))),
            )
            .child(
                item("filter-by", conditions).on_click(cx.listener(|v, _, _, cx| {
                    if let Some(m) = &mut v.filter_menu {
                        m.conditions = true;
                    }
                    cx.notify();
                })),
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
                    .on_click(cx.listener(|v, _, _, cx| {
                        let listed = v.filter_menu.as_ref().map(|m| m.listed.clone());
                        v.toggle_values(&listed.unwrap_or_default(), cx);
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
            .on_mouse_down_out(close);
        Some(place(body).with_priority(1))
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

/// The number of what a date or time typed in a dialog says; other text as
/// it is.
fn as_day(text: String, date1904: bool) -> String {
    match parse_number(&western_digits(&text), date1904) {
        Some(n) => n.to_string(),
        None => text,
    }
}

struct TopTen {
    column: FilterColumn,
}

impl Dialog for TopTen {
    fn title(&self) -> SharedString {
        "Show the largest or smallest".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("", [0, 1, 2])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let percent = chosen(controls, 2) == 1;
        let most = if percent { 100.0 } else { 500.0 };
        let count = parse_number(&western_digits(&text(controls, 1, cx)), false);
        let count = count.filter(|n| (1.0..=most).contains(n) && n.fract() == 0.0);
        let Some(count) = count else {
            return Err(format!("Enter a whole number from 1 to {most}"));
        };
        let criteria = Criteria::Top {
            count,
            percent,
            bottom: chosen(controls, 0) == 1,
        };
        view.set_criteria(self.column, Some(criteria), cx);
        Ok(())
    }
}

struct FilterBy {
    column: FilterColumn,
    /// Values typed are days.
    dates: bool,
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
        let date1904 = view.book.workbook().date1904;
        let value = |i, test: usize, cx: &gpui::App| {
            let text = text(controls, i, cx);
            // Parts of a text are looked for as they are typed.
            match self.dates && test < 7 {
                true => as_day(text, date1904),
                false => text,
            }
        };
        let (op1, op2) = (chosen(controls, 0) + 1, chosen(controls, 3));
        let first = write_test(op1, &value(1, op1, cx));
        let criteria = first.map(|first| Criteria::Custom {
            first,
            second: write_test(op2, &value(4, op2, cx)),
            both: chosen(controls, 2) == 0,
        });
        view.set_criteria(self.column, criteria, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i32, month: u8, day: u8) -> Choice {
        Choice {
            shown: format!("{month}/{day}/{year}"),
            count: 1,
            number: true,
            date: Some(DateGroup {
                year,
                month: Some(month),
                day: Some(day),
            }),
        }
    }

    #[test]
    fn days_stand_under_their_month_and_year() {
        let blank = Choice {
            shown: String::new(),
            count: 1,
            number: false,
            date: None,
        };
        let choices = [
            day(2025, 12, 31),
            day(2026, 1, 1),
            day(2026, 1, 9),
            day(2026, 3, 1),
            blank,
        ];
        let group = |year, month, day| DateGroup { year, month, day };
        let y25 = group(2025, None, None);
        let y26 = group(2026, None, None);
        let january = group(2026, Some(1), None);
        let march = group(2026, Some(3), None);
        let listed = [0, 1, 2, 3, 4];
        let closed = lines(&choices, &listed, &HashSet::new());
        let expected = [
            Line::Group(y25, vec![0]),
            Line::Group(y26, vec![1, 2, 3]),
            Line::Value(4),
        ];
        assert_eq!(closed, expected);
        let open = lines(&choices, &listed, &[y26, january].into());
        let expected = [
            Line::Group(y25, vec![0]),
            Line::Group(y26, vec![1, 2, 3]),
            Line::Group(january, vec![1, 2]),
            Line::Value(1),
            Line::Value(2),
            Line::Group(march, vec![3]),
            Line::Value(4),
        ];
        assert_eq!(open, expected);
        // Whole years and months by name, single days otherwise.
        let on = [true, true, false, true, true];
        let kept = date_groups(&choices, &on, &[0, 1, 3, 4]);
        assert_eq!(kept, [y25, group(2026, Some(1), Some(1)), march]);
        let all = date_groups(&choices, &[true; 5], &listed);
        assert_eq!(all, [y25, y26]);
    }

    #[test]
    fn a_typed_day_is_compared_by_its_number() {
        assert_eq!(as_day("12/22/2026".into(), false), "46378");
        assert_eq!(as_day("१".into(), false), "1");
        assert_eq!(as_day("soon".into(), false), "soon");
    }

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
