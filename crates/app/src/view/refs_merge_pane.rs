//! The people of a mail merge beside the page: who gets a letter, in which
//! order, and whose letter is shown.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use ed_model::doc::{MailMerge, MergeFilter, MergeTest, Recipients};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::Prompt;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, MouseButton,
    ScrollStrategy, SharedString, Stateful, Subscription, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use super::DocumentView;
use super::bar::{button, grouped};
use super::refs_merge_dialogs::TESTS;

pub(super) const ID: &str = "recipients";
const ROW: f32 = 44.0;
/// Conditions and levels of sorting that are asked.
const CONDITIONS: usize = 4;
const LEVELS: usize = 3;

/// What the rows were made from.
type Made = (Option<Arc<MailMerge>>, Arc<Recipients>, String);

pub(super) struct PeoplePane {
    document: Entity<DocumentView>,
    search: Entity<Prompt>,
    /// The rows of the list that show, in their order.
    rows: Rc<Vec<usize>>,
    made: Option<Made>,
    scroll: UniformListScrollHandle,
    _watch: [Subscription; 2],
}

/// First and last name, or what is in the first column.
pub(super) fn name_of(data: &Recipients, row: usize) -> String {
    let none = MailMerge::default();
    let part = |i| {
        let column = none.part_column(data, i)?;
        Some(data.value(row, column).trim()).filter(|v| !v.is_empty())
    };
    let name: Vec<&str> = [part(2), part(4)].into_iter().flatten().collect();
    if !name.is_empty() {
        return name.join(" ");
    }
    let mut cells = data.row(row).iter().map(|c| c.trim());
    cells
        .find(|c| !c.is_empty())
        .unwrap_or("No name")
        .to_string()
}

/// What else is known, on one line.
fn rest_of(data: &Recipients, row: usize, name: &str) -> String {
    let cells = data.row(row).iter().map(|c| c.trim());
    let new = |c: &&str| !c.is_empty() && !name.split(' ').any(|w| w == *c) && *c != name;
    let cells: Vec<&str> = cells.filter(new).collect();
    cells.join(" \u{B7} ")
}

pub(super) fn show(view: &mut DocumentView, window: &mut Window, cx: &mut Context<DocumentView>) {
    let document = cx.entity();
    let own = document.downgrade();
    let people = cx.new(|cx| PeoplePane::new(document, cx));
    view.mail.pane = people.downgrade();
    let pane = Pane::new(ID, "Recipients", "users", people, cx).on_close(move |_, cx| {
        // The button in the ribbon is no longer pressed.
        let _ = own.update(cx, |_, cx| cx.notify());
    });
    pane::show(pane, window, cx);
    cx.notify();
}

impl PeoplePane {
    fn new(document: Entity<DocumentView>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| Prompt::search("Search the list", cx));
        let watch = [
            cx.observe(&document, |_, _, cx| cx.notify()),
            cx.observe(&search, |_, _, cx| cx.notify()),
        ];
        PeoplePane {
            document,
            search,
            rows: Rc::default(),
            made: None,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    fn data(&self, cx: &App) -> Option<(Arc<MailMerge>, Arc<Recipients>)> {
        let v = self.document.read(cx);
        Some((v.word()?.mail_merge()?.clone(), v.people()?.clone()))
    }

    /// Works out the rows again, when the list, the order or the words
    /// looked for are others.
    fn refresh(&mut self, merge: &Arc<MailMerge>, data: &Arc<Recipients>, cx: &App) {
        let words = self.search.read(cx).text().trim().to_lowercase();
        if let Some((m, d, w)) = &self.made
            && m.as_ref().is_some_and(|m| Arc::ptr_eq(m, merge))
            && Arc::ptr_eq(d, data)
            && *w == words
        {
            return;
        }
        let mut rows = merge.listed(data);
        if !words.is_empty() {
            rows.retain(|r| {
                let mut cells = data.row(*r).iter();
                cells.any(|c| c.to_lowercase().contains(&words))
            });
        }
        self.rows = Rc::new(rows);
        self.made = Some((Some(merge.clone()), data.clone(), words));
    }

    /// Brings the person who is shown into sight.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        let Some((merge, data)) = self.data(cx) else {
            return;
        };
        self.refresh(&merge, &data, cx);
        let shown = self
            .document
            .read(cx)
            .chosen_people()
            .get(merge.at)
            .copied();
        if let Some(at) = self.rows.iter().position(|r| Some(*r) == shown) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn go_to(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.document.update(cx, |v, cx| {
            let at = v.chosen_people().iter().position(|r| *r == row);
            if let Some(at) = at {
                v.show_person(at, window, cx);
            }
        });
    }

    /// Lets people in or leaves them out.
    fn choose(&mut self, rows: &[usize], on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, data)) = self.data(cx) else {
            return;
        };
        self.document.update(cx, |v, cx| {
            // The person shown stays the one shown.
            let shown = v.word().and_then(|e| e.mail_merge()).map_or(0, |m| m.at);
            let shown = v.chosen_people().get(shown).copied();
            v.set_mail("Choose recipients", window, cx, |m| {
                for r in rows {
                    let tag = data.tag(*r);
                    match on {
                        true => m.left_out.remove(&tag),
                        false => m.left_out.insert(tag),
                    };
                }
                let now = m.chosen(&data);
                m.at = now.iter().position(|r| Some(*r) == shown).unwrap_or(0);
            });
        });
    }

    fn list_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some((merge, data)) = self.data(cx) else {
            return Vec::new();
        };
        let _ = window;
        let v = self.document.read(cx);
        let shown = v.chosen_people().get(merge.at).copied();
        let typed = v.people_typed();
        let rows = self.rows.clone();
        let one = |i: usize| {
            let row = *rows.get(i)?;
            let on = !merge.left_out.contains(&data.tag(row));
            let here = merge.preview && shown == Some(row);
            Some(person_row(&data, row, (on, here, typed), cx).into_any_element())
        };
        range.filter_map(one).collect()
    }
}

/// `state`: gets a letter, is the one shown, can be changed here.
fn person_row(
    data: &Recipients,
    row: usize,
    (on, here, typed): (bool, bool, bool),
    cx: &mut Context<PeoplePane>,
) -> Stateful<Div> {
    let name = name_of(data, row);
    let rest = rest_of(data, row, &name);
    let group = SharedString::from(format!("person-{row}"));
    let mark = div()
        .id(("person-mark", row))
        .named(format!("Include {name}"))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(rgb(theme::WORD))
                .child(icon("check", 12., theme::ON_ACCENT))
        })
        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        .on_click(cx.listener(move |v, _, w, cx| {
            cx.stop_propagation();
            v.choose(&[row], !on, w, cx);
        }));
    let act =
        |id: &'static str,
         label: &'static str,
         f: fn(&mut DocumentView, usize, &mut Window, &mut Context<DocumentView>)| {
            button((id, row), label, false)
                .flex_none()
                .text_size(px(11.))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.document.update(cx, |d, cx| f(d, row, w, cx));
                }))
        };
    let acts = typed.then(|| {
        div()
            .flex()
            .flex_none()
            .gap_1()
            .invisible()
            .group_hover(group.clone(), |d| d.visible())
            .child(act("person-change", "Change", |d, r, w, cx| {
                d.ask_typed(Some(r), w, cx)
            }))
            .child(act("person-delete", "Delete", |d, r, w, cx| {
                d.delete_typed(r, w, cx)
            }))
    });
    div()
        .id(("person-row", row))
        .named(name.clone())
        .group(group)
        .w_full()
        .h(px(ROW))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .cursor_pointer()
        .map(|d| match here {
            true => d.bg(rgb(theme::SELECTED)),
            false => d.hover(|d| d.bg(rgb(theme::HOVER))),
        })
        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        .on_click(cx.listener(move |v, _, w, cx| v.go_to(row, w, cx)))
        .child(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .when(!on, |d| d.opacity(0.5))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(rest),
                ),
        )
        .children(acts)
}

impl Focusable for PeoplePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Render for PeoplePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let word = self.document.read(cx).word();
        if word.is_none_or(|e| e.mail_merge().is_none()) {
            // Another document, which has no list.
            window.defer(cx, |window, cx| pane::hide(ID, window, cx));
        }
        let frame = div()
            .flex()
            .flex_col()
            .size_full()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT));
        let muted = |text: String| {
            div()
                .flex_none()
                .px_2()
                .py_1()
                .text_color(rgb(theme::MUTED))
                .child(text)
        };
        let Some((merge, data)) = self.data(cx) else {
            let text = "No list of people is open. Press Select Recipients on the Mailings tab.";
            return frame.child(muted(text.into()));
        };
        self.refresh(&merge, &data, cx);
        let v = self.document.read(cx);
        let typed = v.people_typed();
        let file = v.people_file().and_then(|p| p.file_name());
        let file = file.map_or(String::new(), |f| f.to_string_lossy().into_owned());
        let count = v.chosen_people().len();
        let run =
            |id: &'static str,
             label: &'static str,
             f: fn(&mut DocumentView, &mut Window, &mut Context<DocumentView>)| {
                button(id, label, false).on_click(cx.listener(move |v, _, w, cx| {
                    v.document.update(cx, |d, cx| f(d, w, cx));
                }))
            };
        let sorted = !merge.sort.is_empty() || !merge.filters.is_empty();
        let edits = typed.then(|| {
            [
                run("add-person", "Add Person...", |d, w, cx| {
                    d.ask_typed(None, w, cx)
                }),
                run("list-columns", "Columns...", |d, w, cx| {
                    d.ask_columns(w, cx)
                }),
            ]
        });
        let again = (!typed).then(|| {
            run("read-again", "Read Again", |d, w, cx| {
                d.reload_people(w, cx)
            })
        });
        let sort = run("sort-filter", "Sort and Filter...", |d, w, cx| {
            d.ask_sort(w, cx)
        });
        let sort = sort.when(sorted, |d| d.bg(rgb(theme::PRESSED)));
        let buttons = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_1()
            .px_2()
            .py_1()
            .children(edits.into_iter().flatten())
            .child(sort)
            .children(again);
        let shown = self.rows.clone();
        let (all, none) = (shown.clone(), shown.clone());
        let marks = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(theme::MUTED))
                    .child(match (count, data.len()) {
                        (_, 0) => "Nobody in the list yet".to_string(),
                        (a, b) if a == b => format!("All {} get it", grouped(b)),
                        (a, b) => format!("{} of {} get it", grouped(a), grouped(b)),
                    }),
            )
            .child(
                button("mark-all", "All", false)
                    .on_click(cx.listener(move |v, _, w, cx| v.choose(&all, true, w, cx))),
            )
            .child(
                button("mark-none", "None", false)
                    .on_click(cx.listener(move |v, _, w, cx| v.choose(&none, false, w, cx))),
            );
        let rows = uniform_list(
            "people-rows",
            shown.len(),
            cx.processor(|v, range, window, cx| v.list_rows(range, window, cx)),
        )
        .track_scroll(&self.scroll);
        let search = div()
            .flex_none()
            .mx_2()
            .my_1()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .child(self.search.clone());
        frame
            .child(muted(file))
            .child(buttons)
            .child(search)
            .child(marks)
            .child(div().flex_1().min_h_0().child(rows.size_full()))
    }
}

// ---- Sort and filter ----

const SORT: [&str; LEVELS] = ["s0", "s1", "s2"];
const DOWN: [&str; LEVELS] = ["d0", "d1", "d2"];
const JOIN: [&str; CONDITIONS] = ["j0", "j1", "j2", "j3"];
const COLUMN: [&str; CONDITIONS] = ["c0", "c1", "c2", "c3"];
const TEST: [&str; CONDITIONS] = ["t0", "t1", "t2", "t3"];
const VALUE: [&str; CONDITIONS] = ["v0", "v1", "v2", "v3"];

fn asked(
    form: &Form,
    data: &Recipients,
) -> Result<(Vec<(String, bool)>, Vec<MergeFilter>), String> {
    // The first entry is none.
    let column = |id: &str| {
        let i = form.chosen(id)?.checked_sub(1)?;
        Some((i, data.columns().get(i)?.clone()))
    };
    let level = |i: usize| Some((column(SORT[i])?.1, form.chosen(DOWN[i]) == Some(1)));
    let sort = (0..LEVELS).filter_map(level).collect();
    let mut filters = Vec::new();
    for i in 0..CONDITIONS {
        let Some((at, name)) = column(COLUMN[i]) else {
            continue;
        };
        let test = form.chosen(TEST[i]).and_then(|t| TESTS.get(t));
        let test = test.map_or(MergeTest::Is, |t| t.0);
        let value = form.text(VALUE[i]).trim().to_string();
        if test.takes_value() && value.is_empty() {
            return Err(format!(
                "Write what \u{201C}{name}\u{201D} is compared with."
            ));
        }
        filters.push(MergeFilter {
            column: name,
            test,
            value,
            number: data.is_number(at),
            or: form.chosen(JOIN[i]) == Some(1),
        });
    }
    Ok((sort, filters))
}

impl DocumentView {
    /// In which order the letters are, and conditions for getting one.
    pub(super) fn ask_sort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let merge = self.word().and_then(|e| e.mail_merge()).cloned();
        let Some((merge, data)) = merge.zip(self.people().cloned()) else {
            return;
        };
        let mut options: Vec<SharedString> = vec!["(none)".into()];
        options.extend(data.columns().iter().map(|c| c.clone().into()));
        let place = |name: &str| data.column(name).map_or(0, |c| c + 1);
        let levels = (0..LEVELS).map(|i| {
            let old = merge.sort.get(i);
            Row::of(
                if i == 0 { "Sort by" } else { "then by" },
                [
                    Input::pick(SORT[i], options.clone(), old.map_or(0, |s| place(&s.0)))
                        .width(200.),
                    Input::pick(
                        DOWN[i],
                        ["A to Z", "Z to A"],
                        usize::from(old.is_some_and(|s| s.1)),
                    )
                    .width(100.),
                ],
            )
        });
        let levels: Vec<Row> = levels.collect();
        let mut conditions = vec![Row::note("Only people of whom this is so get it:")];
        for i in 0..CONDITIONS {
            let old = merge.filters.get(i).cloned().unwrap_or_default();
            let test = TESTS.iter().position(|t| t.0 == old.test).unwrap_or(0);
            let takes = move |f: &Form| {
                let t = f.chosen(TEST[i]).and_then(|t| TESTS.get(t));
                t.is_some_and(|t| t.0.takes_value()) && f.chosen(COLUMN[i]) != Some(0)
            };
            let mut inputs = vec![
                Input::pick(COLUMN[i], options.clone(), place(&old.column)).width(140.),
                Input::pick(TEST[i], TESTS.map(|t| t.1), test).width(130.),
                Input::text(VALUE[i], old.value).width(130.).enabled(takes),
            ];
            if i > 0 {
                let or = usize::from(old.or);
                inputs.insert(0, Input::pick(JOIN[i], ["and", "or"], or).width(64.));
            }
            let row = Row::wides(inputs);
            // One more line shows when the one before it is used.
            conditions.push(match i {
                0 => row,
                _ => row.when(move |f| f.chosen(COLUMN[i - 1]).is_some_and(|c| c > 0)),
            });
        }
        let more = merge.filters.len() > CONDITIONS || merge.other_query.is_some();
        if more {
            conditions.push(Row::note(
                "The file has more conditions than are shown here. They go when you press OK.",
            ));
        }
        let first = usize::from(merge.sort.is_empty() && !merge.filters.is_empty());
        let view = cx.entity();
        Dialog::new("Sort and Filter")
            .width(540.)
            .page("Sort", levels)
            .page("Filter", conditions)
            .first_page(first)
            .on_ok(move |form, window, cx| {
                let (sort, filters) = asked(form, &data)?;
                let left = MailMerge {
                    sort: sort.clone(),
                    filters: filters.clone(),
                    ..MailMerge::default()
                };
                if !data.is_empty() && left.listed(&data).is_empty() {
                    return Err("Nobody in the list is like this.".into());
                }
                view.update(cx, |v, cx| {
                    v.set_mail("Sort and filter", window, cx, |m| {
                        m.sort = sort;
                        m.filters = filters;
                        m.other_query = None;
                        m.at = 0;
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_names_the_person_first() {
        let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let data = Recipients::new(
            own(&["Number", "First Name", "Last Name", "City"]),
            vec![
                own(&["7", "आशा", "Rai", "Pokhara"]),
                own(&["8", "", "", ""]),
            ],
        );
        assert_eq!(name_of(&data, 0), "आशा Rai");
        assert_eq!(rest_of(&data, 0, "आशा Rai"), "7 \u{B7} Pokhara");
        assert_eq!(name_of(&data, 1), "8");
        assert_eq!(rest_of(&data, 1, "8"), "");
    }
}
