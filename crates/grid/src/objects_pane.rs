//! The Selection Pane: every object of the sheet by name, the one on top
//! first, to select, hide, rename and put in another order.

use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, Render, SharedString, Stateful,
    Subscription, Window, div, prelude::*, px, rgb, svg, uniform_list,
};

use crate::field::{Field, FieldEvent};
use crate::objects_edit::{ObjectOrder, moved_to};
use crate::view::{SheetView, theme};

const WIDTH: f32 = 248.0;
const ROW: f32 = 28.0;

#[derive(Default)]
pub(crate) struct Pane {
    open: bool,
    /// The object that gets another name, and the box for it.
    naming: Option<(usize, Entity<Field>, Subscription)>,
}

/// A row that is dragged: the place of its object.
#[derive(Clone)]
struct Dragged(usize, SharedString);

impl Render for Dragged {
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
            .child(self.1.clone())
    }
}

fn icon(name: &'static str, color: u32) -> impl IntoElement {
    svg()
        .path(name)
        .size(px(15.))
        .flex_none()
        .text_color(rgb(color))
}

fn press(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
        .child(label)
}

impl SheetView {
    /// Opens or closes the list of the objects.
    pub fn toggle_objects_pane(&mut self, cx: &mut Context<Self>) {
        let pane = &mut self.drawings.objects.pane;
        pane.open = !pane.open;
        pane.naming = None;
        cx.notify();
    }

    pub fn objects_pane_shows(&self) -> bool {
        self.drawings.objects.pane.open
    }

    /// Shows or hides one object.
    fn show_object(&mut self, index: usize, show: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let mut list = self.book.drawings(self.sheet).to_vec();
        if let Some(d) = list.get_mut(index) {
            d.hidden = !show;
            let label = if show { "Show object" } else { "Hide object" };
            self.change_drawings(label, list, cx);
        }
        self.done(cx);
    }

    /// Shows or hides all objects of the sheet.
    pub fn show_all_objects(&mut self, show: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let mut list = self.book.drawings(self.sheet).to_vec();
        if list.iter().any(|d| d.hidden == show) {
            list.iter_mut().for_each(|d| d.hidden = !show);
            let label = if show { "Show objects" } else { "Hide objects" };
            self.change_drawings(label, list, cx);
        }
        self.done(cx);
    }

    fn name_object(&mut self, index: usize, cx: &mut Context<Self>) {
        let naming = self.drawings.objects.pane.naming.as_ref();
        if naming.is_some_and(|n| n.0 == index) || !self.finish_edit(cx) {
            return;
        }
        let Some(d) = self.book.drawings(self.sheet).get(index) else {
            return;
        };
        let name = d.name.clone();
        let field = cx.new(|cx| {
            let mut f = Field::new(&name, "Name", cx);
            f.select_all(cx);
            f
        });
        let watch = cx.subscribe(&field, |v: &mut SheetView, f, e, cx| match e {
            FieldEvent::Enter { .. } | FieldEvent::Tab { .. } => {
                let name = f.read(cx).text().trim().to_owned();
                v.keep_name(&name, cx);
            }
            FieldEvent::Escape => {
                v.drawings.objects.pane.naming = None;
                v.focus_next = Some(v.focus.clone());
                cx.notify();
            }
            _ => {}
        });
        self.focus_next = Some(gpui::Focusable::focus_handle(field.read(cx), cx));
        self.drawings.objects.pane.naming = Some((index, field, watch));
        cx.notify();
    }

    fn keep_name(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some((index, ..)) = self.drawings.objects.pane.naming.take() else {
            return;
        };
        self.focus_next = Some(self.focus.clone());
        let mut list = self.book.drawings(self.sheet).to_vec();
        if let Some(d) = list.get_mut(index)
            && !name.is_empty()
            && d.name != name
        {
            d.name = name.to_owned();
            self.change_drawings("Rename object", list, cx);
        }
        self.done(cx);
    }

    /// Puts an object at the place of another one in the pile.
    fn drop_row(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let old = self.book.drawings(self.sheet);
        if from != to && from < old.len() && to < old.len() && self.finish_edit(cx) {
            let order = moved_to(self.book.drawings(self.sheet).len(), from, to);
            self.pile("Order", &order, cx);
            self.choose(vec![to]);
        }
        self.done(cx);
    }

    fn pane_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let all = self.book.drawings(self.sheet);
        let rows: Vec<(usize, SharedString, bool)> = range
            .filter_map(|row| {
                let i = all.len().checked_sub(row + 1)?;
                Some((i, all[i].name.clone().into(), all[i].hidden))
            })
            .collect();
        let chosen = self.chosen();
        rows.into_iter()
            .map(|(i, name, hidden)| {
                let naming = self.drawings.objects.pane.naming.as_ref();
                let field = naming.filter(|n| n.0 == i).map(|n| n.1.clone());
                let on = chosen.binary_search(&i).is_ok();
                let ink = if hidden { theme::MUTED } else { theme::TEXT };
                let label = match field {
                    Some(f) => div().flex_1().min_w_0().child(f).into_any_element(),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(name.clone())
                        .into_any_element(),
                };
                let eye = match hidden {
                    true => "icons/eye-off.svg",
                    false => "icons/eye.svg",
                };
                div()
                    .id(("object-row", i))
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(ink))
                    .border_t_1()
                    .border_color(rgb(theme::SURFACE))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(theme::HEADER_ACTIVE)))
                    .when(!on, |d| d.hover(|s| s.bg(rgb(theme::RIBBON))))
                    .child(label)
                    .child(
                        div()
                            .id(("object-eye", i))
                            .p_1()
                            .rounded_sm()
                            .hover(|s| s.bg(rgb(theme::BORDER)))
                            .child(icon(eye, ink))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.show_object(i, hidden, cx);
                            })),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
                            if e.click_count == 2 {
                                v.name_object(i, cx);
                            }
                        }),
                    )
                    .on_click(cx.listener(move |v, e: &gpui::ClickEvent, _, cx| {
                        let keys = e.modifiers();
                        v.pick_row(i, keys.shift || keys.control, cx);
                    }))
                    .on_drag(Dragged(i, name), |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<Dragged>(|d, _, _, _| d.border_color(rgb(theme::EXCEL)))
                    .on_drop(cx.listener(move |v, d: &Dragged, _, cx| v.drop_row(d.0, i, cx)))
                    .into_any_element()
            })
            .collect()
    }

    fn pick_row(&mut self, index: usize, more: bool, cx: &mut Context<Self>) {
        let naming = self.drawings.objects.pane.naming.as_ref();
        if naming.is_some_and(|n| n.0 == index) || !self.finish_edit(cx) {
            return;
        }
        self.drawings.objects.pane.naming = None;
        match more {
            true => self.choose_too(index),
            false => self.choose(vec![index]),
        }
        let anchor = self.book.drawings(self.sheet).get(index).map(|d| d.anchor);
        let seen = self.drawings.placed.iter().any(|p| p.index == index);
        if let Some(at) = anchor.filter(|_| !seen && !more) {
            self.scroll_to(crate::objects_edit::corner_of(&at).cell);
        }
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    pub(crate) fn render_objects_pane(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.drawings.objects.pane.open {
            return None;
        }
        let count = self.book.drawings(self.sheet).len();
        let some = !self.chosen().is_empty();
        let head = div()
            .flex()
            .items_center()
            .px_2()
            .child(
                div()
                    .flex_1()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Selection"),
            )
            .child(
                div()
                    .id("objects-pane-close")
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_color(rgb(theme::MUTED))
                    .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                    .child("✕")
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_objects_pane(cx))),
            );
        let step = |id: &'static str, path: &'static str, how: ObjectOrder| {
            let color = if some { theme::TEXT } else { theme::BORDER };
            div()
                .id(id)
                .p_1()
                .rounded_sm()
                .child(icon(path, color))
                .when(some, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                        .on_click(cx.listener(move |v, _, _, cx| v.order_objects(how, cx)))
                })
        };
        let (up, down) = (
            step("object-up", "icons/chevron-up.svg", ObjectOrder::Forward),
            step(
                "object-down",
                "icons/chevron-down.svg",
                ObjectOrder::Backward,
            ),
        );
        let bar = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .child(
                press("objects-show", "Show all")
                    .on_click(cx.listener(|v, _, _, cx| v.show_all_objects(true, cx))),
            )
            .child(
                press("objects-hide", "Hide all")
                    .on_click(cx.listener(|v, _, _, cx| v.show_all_objects(false, cx))),
            )
            .child(div().flex_1())
            .child(up)
            .child(down);
        let list = match count {
            0 => div()
                .px_2()
                .text_color(rgb(theme::MUTED))
                .child("Pictures, shapes and charts of this sheet are listed here.")
                .into_any_element(),
            _ => uniform_list(
                "objects",
                count,
                cx.processor(|v, range, _, cx| v.pane_rows(range, cx)),
            )
            .flex_1()
            .min_h_0()
            .into_any_element(),
        };
        let pane = div()
            .id("objects-pane")
            .occlude()
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(head)
            .child(bar)
            .child(list);
        Some(pane.into_any_element())
    }
}
