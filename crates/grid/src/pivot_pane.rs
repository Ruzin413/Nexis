//! The pane beside the sheet with the fields of a pivot table: tick one and
//! it goes where it most likely belongs, or drag it into one of four areas.

use ed_model::sheet::{Pivot, PivotAxis, PivotSort, ShowAs, Summary};
use ed_model::sheet_ops::PivotArea;
use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, MouseButton, Pixels, Point, Render,
    SharedString, Stateful, Window, anchored, deferred, div, prelude::*, px, rgb,
};

use crate::field::{Field, FieldEvent};
use crate::form::check_box;
use crate::menu::popup;
use crate::pivot_view::set_summary;
use crate::view::{SheetView, theme};

const WIDTH: f32 = 268.0;
/// With more fields than this there is a box to search them.
const MANY: usize = 12;

const AREAS: [(PivotArea, &str); 4] = [
    (PivotArea::Filters, "Filters"),
    (PivotArea::Columns, "Columns"),
    (PivotArea::Rows, "Rows"),
    (PivotArea::Values, "Values"),
];

/// What is dragged: a field of the list, or one in an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dragged {
    Field(usize),
    Chip(PivotArea, usize),
}

/// What is under the pointer meanwhile.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .border_1()
            .border_color(rgb(theme::EXCEL))
            .bg(rgb(theme::SURFACE))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .shadow_md()
            .child(self.0.clone())
    }
}

/// What is in an area, by name.
fn chips(p: &Pivot, area: PivotArea) -> Vec<String> {
    let axis = |axis: &[PivotAxis]| -> Vec<String> {
        axis.iter()
            .map(|a| match a {
                PivotAxis::Field(f) => p.fields[*f].shown_name().to_owned(),
                PivotAxis::Values => "Σ Values".to_owned(),
            })
            .collect()
    };
    match area {
        PivotArea::Rows => axis(&p.rows),
        PivotArea::Columns => axis(&p.cols),
        PivotArea::Filters => {
            let fields = p.filters.iter();
            fields
                .map(|f| p.fields[*f].shown_name().to_owned())
                .collect()
        }
        PivotArea::Values => p.values.iter().map(|v| v.name.clone()).collect(),
    }
}

/// The field at a place of an area; `None` for the names of the values.
fn field_at(p: &Pivot, area: PivotArea, i: usize) -> Option<usize> {
    let axis = |axis: &[PivotAxis]| match axis.get(i) {
        Some(PivotAxis::Field(f)) => Some(*f),
        _ => None,
    };
    match area {
        PivotArea::Rows => axis(&p.rows),
        PivotArea::Columns => axis(&p.cols),
        PivotArea::Filters => p.filters.get(i).copied(),
        PivotArea::Values => p.values.get(i).map(|v| v.field),
    }
}

/// Moves what was dragged before the place `index` of an area.
fn move_to(p: &mut Pivot, from: Dragged, to: PivotArea, index: usize, date1904: bool) {
    match from {
        Dragged::Field(f) => p.put_field(f, to, index, date1904),
        Dragged::Chip(PivotArea::Values, i) if to == PivotArea::Values => p.move_value(i, index),
        Dragged::Chip(area, i) => match field_at(p, area, i) {
            Some(f) => {
                if area == PivotArea::Values || to == PivotArea::Values {
                    p.remove_at(area, i);
                }
                p.put_field(f, to, index, date1904);
            }
            None if matches!(to, PivotArea::Rows | PivotArea::Columns) => {
                p.put_values(to == PivotArea::Rows, index);
            }
            None => {}
        },
    }
}

/// A line of the menu of a field in an area.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Line,
    Up,
    Down,
    To(PivotArea),
    Items,
    Sort(bool),
    Subtotal,
    Group,
    Summary(Summary),
    Show(ShowAs),
    Settings,
    Remove,
}

fn steps(p: &Pivot, area: PivotArea, i: usize) -> Vec<(&'static str, Step, bool)> {
    let count = chips(p, area).len();
    let mut out = Vec::new();
    let mut add = |name, step, on| out.push((name, step, on));
    if area == PivotArea::Values {
        let Some(v) = p.values.get(i) else {
            return Vec::new();
        };
        for (name, summary) in [
            ("Sum", Summary::Sum),
            ("Count", Summary::Count),
            ("Average", Summary::Average),
            ("Largest", Summary::Max),
            ("Smallest", Summary::Min),
        ] {
            add(name, Step::Summary(summary), v.summary == summary);
        }
        add("", Step::Line, false);
        for (name, show) in [
            ("The value itself", ShowAs::Value),
            ("As % of everything", ShowAs::PercentOfTotal),
            ("As % of its row", ShowAs::PercentOfRow),
            ("As % of its column", ShowAs::PercentOfColumn),
        ] {
            add(name, Step::Show(show), v.show == show);
        }
        add("", Step::Line, false);
        add("More settings…", Step::Settings, false);
    } else if let Some(f) = field_at(p, area, i) {
        add("Choose items…", Step::Items, false);
        if area != PivotArea::Filters {
            let sort = p.fields[f].sort;
            let by = |descending| {
                sort == PivotSort {
                    descending,
                    by_value: None,
                }
            };
            add("Sort A to Z, smallest first", Step::Sort(false), by(false));
            add("Sort Z to A, largest first", Step::Sort(true), by(true));
            if i + 1 < count {
                add("Subtotals", Step::Subtotal, p.fields[f].subtotal);
            }
            add("Group…", Step::Group, false);
        }
    }
    if !out.is_empty() {
        out.push(("", Step::Line, false));
    }
    let mut add = |name, step| out.push((name, step, false));
    if i > 0 {
        add("Move up", Step::Up);
    }
    if i + 1 < count {
        add("Move down", Step::Down);
    }
    let values = field_at(p, area, i).is_none();
    for (to, name) in [
        (PivotArea::Filters, "Move to the filters"),
        (PivotArea::Columns, "Move to the columns"),
        (PivotArea::Rows, "Move to the rows"),
        (PivotArea::Values, "Move to the values"),
    ] {
        if to != area && (!values || matches!(to, PivotArea::Rows | PivotArea::Columns)) {
            add(name, Step::To(to));
        }
    }
    add("Remove", Step::Remove);
    out
}

impl SheetView {
    /// The pane, while the active cell is in a pivot table.
    pub(crate) fn render_fields(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.pivots.closed {
            return None;
        }
        let many = self.active_pivot()?.fields.len() > MANY;
        if many && self.pivots.search.is_none() {
            let search = cx.new(|cx| Field::new("", "Search the fields", cx));
            let watch = cx.subscribe(&search, |v: &mut SheetView, _, e, cx| {
                if matches!(e, FieldEvent::Escape) {
                    v.focus_next = Some(v.focus.clone());
                }
                cx.notify();
            });
            self.pivots.search = Some((search, watch));
        }
        let p = self.active_pivot()?;
        let head = div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Fields"),
            )
            .child(
                div()
                    .id("pivot-pane-close")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(rgb(theme::MUTED))
                    .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                    .child("✕")
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_pivot_fields(cx))),
            );
        let pane = div()
            .id("pivot-pane")
            .occlude()
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(head);
        if let Some(why) = &p.locked {
            let text = format!(
                "This pivot table is kept as it is, because it uses something that cannot be calculated here. {why}"
            );
            let note = div().text_color(rgb(theme::MUTED)).child(text);
            return Some(pane.child(note).into_any_element());
        }
        let wanted = self.pivots.search.as_ref().filter(|_| many);
        let search = wanted.map(|(f, _)| f.clone());
        let wanted = search
            .as_ref()
            .map(|f| f.read(cx).text().trim().to_lowercase());
        let wanted = wanted.unwrap_or_default();
        // The groups of a date stand below it.
        let mut order: Vec<usize> = Vec::new();
        for (i, _) in p
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| f.base.is_none())
        {
            order.push(i);
            let groups = p.fields.iter().enumerate();
            order.extend(groups.filter(|(_, f)| f.base == Some(i)).map(|(i, _)| i));
        }
        let fits = |i: &usize| p.fields[*i].shown_name().to_lowercase().contains(&wanted);
        let fields: Vec<_> = order
            .into_iter()
            .filter(fits)
            .map(|i| self.field_line(p, i, cx))
            .collect();
        let list = div()
            .id("pivot-fields")
            .flex_1()
            .min_h(px(90.))
            .overflow_y_scroll()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .rounded_sm()
            .drag_over::<Dragged>(|s, _, _, _| s.bg(rgb(theme::RIBBON)))
            // Dropped here, a field leaves its area.
            .on_drop(cx.listener(|v, from: &Dragged, _, cx| {
                if let Dragged::Chip(area, i) = *from {
                    v.edit_pivot("Take a field out", cx, |p, _| p.remove_at(area, i));
                }
            }))
            .children(fields);
        let areas: Vec<_> = AREAS
            .into_iter()
            .map(|(area, name)| self.area(p, area, name, cx))
            .collect();
        let mut areas = areas.into_iter();
        let mut pair = || div().flex().gap_2().children(areas.by_ref().take(2));
        let pane = pane
            .child(
                div()
                    .text_color(rgb(theme::MUTED))
                    .child("Tick the fields you need, or drag them below."),
            )
            .children(search)
            .child(list)
            .child(pair())
            .child(pair())
            .children(self.chip_menu(p, cx));
        Some(pane.into_any_element())
    }

    fn field_line(&self, p: &Pivot, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = SharedString::from(p.fields[i].shown_name().to_owned());
        let on = p.uses(i);
        let ghost = name.clone();
        div()
            .id(("pivot-list", i))
            .flex()
            .items_center()
            .gap_2()
            .h(px(24.))
            .pl(px(if p.fields[i].base.is_some() { 24. } else { 8. }))
            .pr_2()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
            .child(check_box(on))
            .child(ellipsis(name).when(on, |d| d.font_weight(FontWeight::SEMIBOLD)))
            .on_drag(Dragged::Field(i), move |_, _, _, cx| {
                cx.new(|_| Ghost(ghost.clone()))
            })
            .on_click(cx.listener(move |v, _, _, cx| {
                let label = if on {
                    "Take a field out"
                } else {
                    "Add a field"
                };
                v.edit_pivot(label, cx, |p, date1904| match on {
                    true => p.drop_field(i),
                    false => p.place_field(i, date1904),
                });
            }))
    }

    fn area(
        &self,
        p: &Pivot,
        area: PivotArea,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let drop = |index: usize| {
            move |v: &mut Self, from: &Dragged, _: &mut Window, cx: &mut Context<Self>| {
                let from = *from;
                v.edit_pivot("Move a field", cx, |p, date1904| {
                    move_to(p, from, area, index, date1904);
                });
            }
        };
        let marked = |s: gpui::StyleRefinement| s.border_color(rgb(theme::EXCEL));
        let list = chips(p, area);
        let chips = list.into_iter().enumerate().map(|(i, name)| {
            let name = SharedString::from(name);
            let ghost = name.clone();
            div()
                .id((name_of(area), i))
                .flex()
                .items_center()
                .h(px(22.))
                .px_1p5()
                .rounded_sm()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::RIBBON))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                .child(ellipsis(name))
                .child(div().text_color(rgb(theme::MUTED)).child("▾"))
                .on_drag(Dragged::Chip(area, i), move |_, _, _, cx| {
                    cx.new(|_| Ghost(ghost.clone()))
                })
                .drag_over::<Dragged>(move |s, _, _, _| marked(s))
                .on_drop(cx.listener(drop(i)))
                .on_click(cx.listener(move |v, e: &gpui::ClickEvent, _, cx| {
                    v.pivots.chip = Some((area, i, e.position()));
                    cx.notify();
                }))
        });
        let chips: Vec<_> = chips.collect();
        div()
            .id(name_of(area))
            .flex_1()
            .min_w_0()
            .h(px(104.))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::HEADER_TEXT))
                    .child(name),
            )
            .child(
                div()
                    .id((name_of(area), usize::MAX))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .p_1()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded_sm()
                    .drag_over::<Dragged>(move |s, _, _, _| marked(s))
                    .on_drop(cx.listener(drop(usize::MAX)))
                    .children(chips),
            )
    }

    /// The menu of a field in an area.
    fn chip_menu(&self, p: &Pivot, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (area, i, pos) = self.pivots.chip?;
        let lines = steps(p, area, i).into_iter().enumerate();
        let lines = lines.map(|(n, (name, step, on))| {
            if step == Step::Line {
                let line = div().my_1().h(px(1.)).bg(rgb(theme::BORDER));
                return line.into_any_element();
            }
            div()
                .id(("pivot-step", n))
                .flex()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                .child(div().w(px(12.)).child(if on { "✓" } else { "" }))
                .child(name)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |v, _, _, cx| v.do_step(area, i, step, pos, cx)))
                .into_any_element()
        });
        let lines: Vec<_> = lines.collect();
        let body = popup()
            .min_w(px(210.))
            .children(lines)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.pivots.chip = None;
                cx.notify();
            }));
        let body = anchored().position(pos).snap_to_window().child(body);
        Some(deferred(body).with_priority(1))
    }

    fn do_step(
        &mut self,
        area: PivotArea,
        i: usize,
        step: Step,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.pivots.chip = None;
        let field = self.active_pivot().and_then(|p| field_at(p, area, i));
        let chip = Dragged::Chip(area, i);
        match (step, field) {
            (Step::Line, _) => {}
            (Step::Up, _) => self.edit_pivot("Move a field", cx, |p, date1904| {
                move_to(p, chip, area, i.saturating_sub(1), date1904);
            }),
            (Step::Down, _) => self.edit_pivot("Move a field", cx, |p, date1904| {
                move_to(p, chip, area, i + 2, date1904);
            }),
            (Step::To(to), _) => self.edit_pivot("Move a field", cx, |p, date1904| {
                move_to(p, chip, to, usize::MAX, date1904);
            }),
            (Step::Remove, _) => {
                self.edit_pivot("Take a field out", cx, |p, _| p.remove_at(area, i));
            }
            (Step::Summary(summary), _) => self.edit_pivot("Value settings", cx, |p, _| {
                set_summary(p, i, summary);
            }),
            (Step::Show(show), _) => self.edit_pivot("Value settings", cx, |p, _| {
                if let Some(v) = p.values.get_mut(i) {
                    v.show = show;
                }
            }),
            (Step::Settings, _) => self.open_value_settings(i, cx),
            (Step::Items, Some(f)) => self.open_items(vec![f], pos, cx),
            (Step::Group, Some(f)) => self.open_group(f, cx),
            (Step::Sort(descending), Some(f)) => self.edit_pivot("Sort", cx, |p, _| {
                p.fields[f].sort = PivotSort {
                    descending,
                    by_value: None,
                };
                p.fields[f].order.clear();
            }),
            (Step::Subtotal, Some(f)) => self.edit_pivot("Subtotals", cx, |p, _| {
                p.fields[f].subtotal = !p.fields[f].subtotal;
            }),
            (Step::Items | Step::Group | Step::Sort(_) | Step::Subtotal, None) => {}
        }
        cx.notify();
    }
}

fn name_of(area: PivotArea) -> &'static str {
    match area {
        PivotArea::Filters => "pivot-filters",
        PivotArea::Columns => "pivot-columns",
        PivotArea::Rows => "pivot-rows",
        PivotArea::Values => "pivot-values",
    }
}

fn ellipsis(text: SharedString) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::PivotField;

    fn pivot() -> Pivot {
        let field = |name: &str| PivotField {
            name: name.into(),
            ..PivotField::default()
        };
        Pivot {
            fields: ["Region", "Product", "Units", "Amount"].map(field).to_vec(),
            rows: vec![PivotAxis::Field(0), PivotAxis::Field(1)],
            ..Pivot::default()
        }
    }

    #[test]
    fn what_is_dragged_goes_where_it_is_dropped() {
        let mut p = pivot();
        move_to(
            &mut p,
            Dragged::Field(2),
            PivotArea::Values,
            usize::MAX,
            false,
        );
        move_to(&mut p, Dragged::Field(3), PivotArea::Values, 0, false);
        assert_eq!(p.values.iter().map(|v| v.field).collect::<Vec<_>>(), [3, 2]);
        assert_eq!(chips(&p, PivotArea::Columns), ["Σ Values"]);
        // Down by one, and up again.
        let chip = Dragged::Chip(PivotArea::Rows, 0);
        move_to(&mut p, chip, PivotArea::Rows, 2, false);
        assert_eq!(chips(&p, PivotArea::Rows), ["Product", "Region"]);
        let chip = Dragged::Chip(PivotArea::Rows, 1);
        move_to(&mut p, chip, PivotArea::Rows, 0, false);
        assert_eq!(chips(&p, PivotArea::Rows), ["Region", "Product"]);
        // The names of the values go to the rows, and never to the filters.
        let names = Dragged::Chip(PivotArea::Columns, 0);
        move_to(&mut p, names, PivotArea::Filters, 0, false);
        assert_eq!(chips(&p, PivotArea::Columns), ["Σ Values"]);
        move_to(&mut p, names, PivotArea::Rows, 1, false);
        assert_eq!(
            chips(&p, PivotArea::Rows),
            ["Region", "Σ Values", "Product"]
        );
        // A value dragged to the filters is no value any more.
        let value = Dragged::Chip(PivotArea::Values, 0);
        move_to(&mut p, value, PivotArea::Filters, 0, false);
        assert_eq!(chips(&p, PivotArea::Filters), ["Amount"]);
        assert_eq!(chips(&p, PivotArea::Rows), ["Region", "Product"]);
        assert_eq!(p.values.len(), 1);
    }

    #[test]
    fn the_menu_fits_the_field() {
        let mut p = pivot();
        move_to(&mut p, Dragged::Field(3), PivotArea::Values, 0, false);
        let has = |area, i, step| steps(&p, area, i).iter().any(|s| s.1 == step);
        assert!(has(PivotArea::Rows, 0, Step::Subtotal));
        assert!(!has(PivotArea::Rows, 1, Step::Subtotal));
        assert!(!has(PivotArea::Rows, 0, Step::Up));
        assert!(has(PivotArea::Values, 0, Step::Settings));
        assert!(!has(PivotArea::Values, 0, Step::To(PivotArea::Values)));
    }
}
