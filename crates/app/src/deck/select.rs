//! The Selection Pane of a slide: every shape by name, the one on top first,
//! to select, hide and rename.

use ed_model::slides::{ShapeId, SlideError, SlideId};
use ed_slides::SlideEditor;
use ed_slides::select::ListedShape;
use ed_ui::controls::{icon_button, muted, small_button};
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::icons::icon;
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, SharedString,
    Subscription, WeakEntity, Window, div, prelude::*, px as gpx, uniform_list,
};

use super::SlidesView;
use crate::view::AppShaper;

const PANE: &str = "slide-objects";
const ROW: f32 = 30.0;

struct ShapesPane {
    view: WeakEntity<SlidesView>,
    focus: FocusHandle,
    list: Vec<ListedShape>,
    /// The changes, the slide and the selection the list is of.
    of: Option<(u64, Option<SlideId>, Vec<ShapeId>)>,
    _watch: Subscription,
}

impl Focusable for ShapesPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ShapesPane {
    fn new(view: &Entity<SlidesView>, cx: &mut Context<Self>) -> Self {
        let _watch = cx.observe(view, |this: &mut Self, _, cx| this.sync(cx));
        let mut this = Self {
            view: view.downgrade(),
            focus: cx.focus_handle(),
            list: Vec::new(),
            of: None,
            _watch,
        };
        this.sync(cx);
        this
    }

    /// Reads the list again when the slide or the selection is another.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let view = self.view.upgrade();
        let e = view.as_ref().map(|v| &v.read(cx).editor);
        let of = e.map(|e| {
            let chosen = e.selected_shapes().to_vec();
            (e.changes(), e.current_slide(), chosen)
        });
        if of != self.of {
            self.list = e.map(|e| e.shape_list()).unwrap_or_default();
            self.of = of;
            cx.notify();
        }
    }

    /// Does something to the slide, and gives the keyboard back to it.
    fn edit(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut SlideEditor<AppShaper>) -> Result<(), SlideError>,
    ) {
        if let Some(view) = self.view.upgrade() {
            view.update(cx, |v, cx| {
                let r = f(&mut v.editor);
                v.report(r, w, cx);
            });
            let page = view.focus_handle(cx);
            w.focus(&page, cx);
        }
    }

    fn rename(&self, o: &ListedShape, w: &mut Window, cx: &mut Context<Self>) {
        let (id, this) = (o.id, cx.entity());
        Dialog::new("Name of the Object")
            .rows([Row::new("Name", Input::text("name", o.name.clone()))])
            .on_ok(move |form, w, cx| {
                let name = form.text("name").trim().to_string();
                if name.is_empty() {
                    return Err("Type a name.".into());
                }
                this.update(cx, |this, cx| {
                    this.edit(w, cx, |e| e.rename_shape(id, &name));
                });
                Ok(())
            })
            .open(w, cx);
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.list.get(i)?.clone();
        let ink = if o.hidden { theme::MUTED } else { theme::TEXT };
        let (id, hidden) = (o.id, o.hidden);
        let eye = if hidden { "eye-off" } else { "eye" };
        let name = SharedString::from(o.name.clone());
        let row = div()
            .id(("slide-object", i))
            .w_full()
            .h(gpx(ROW))
            .pr_2()
            .pl(gpx(8. + 14. * o.depth.min(6) as f32))
            .flex()
            .items_center()
            .gap_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(ink))
            .when(o.chosen, |d| d.bg(rgb(theme::SELECTED)))
            .when(!o.chosen, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(
                div()
                    .id(("slide-object-eye", i))
                    .p_1()
                    .rounded_sm()
                    .hover(|s| s.bg(rgb(theme::BORDER)))
                    .child(icon(eye, 16., ink))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.edit(w, cx, |e| e.show_shapes(&[id], hidden));
                    })),
            )
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, w, cx| {
                if ev.click_count() >= 2 {
                    return this.rename(&o, w, cx);
                }
                let keys = ev.modifiers();
                let more = keys.shift || keys.control;
                this.edit(w, cx, |e| {
                    match more {
                        true => e.toggle_shape(id),
                        false => e.select_shapes(vec![id]),
                    }
                    Ok(())
                });
            }));
        Some(row.into_any_element())
    }
}

impl Render for ShapesPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .text_size(gpx(13.))
            .text_color(rgb(theme::TEXT));
        if self.list.is_empty() {
            return body.child(muted(
                "Texts, pictures, shapes and charts of the slide are listed here.",
            ));
        }
        let all = |show: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, w, cx| {
                let top = this.list.iter().filter(|o| show || o.depth == 0);
                let all: Vec<ShapeId> = top.map(|o| o.id).collect();
                this.edit(w, cx, |e| e.show_shapes(&all, show));
            })
        };
        let step = |front: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, w, cx| {
                this.edit(w, cx, |e| e.step_shapes(front));
            })
        };
        let movable = self.list.iter().any(|o| o.chosen && o.depth == 0);
        let steps = div()
            .flex()
            .when(!movable, |d| d.opacity(0.4))
            .child(icon_button("slide-object-up", "chevron-up").on_click(step(true)))
            .child(icon_button("slide-object-down", "chevron-down").on_click(step(false)));
        let bar = div()
            .flex()
            .items_center()
            .gap_1()
            .child(small_button("slide-objects-show", "Show All", false).on_click(all(true)))
            .child(small_button("slide-objects-hide", "Hide All", false).on_click(all(false)))
            .child(div().flex_1())
            .child(steps);
        let rows = uniform_list(
            "slide-objects",
            self.list.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
            }),
        );
        body.child(bar)
            .child(rows.flex_1().min_h_0())
            .child(muted("Click twice to give another name."))
    }
}

impl SlidesView {
    pub(super) fn toggle_shapes_pane(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if pane::is_shown(PANE, w, cx) {
            return pane::hide(PANE, w, cx);
        }
        let this = cx.entity();
        // The pane reads the slide, which is being changed here.
        w.defer(cx, move |w, cx| {
            let view = cx.new(|cx| ShapesPane::new(&this, cx));
            let page = this.focus_handle(cx);
            let pane = Pane::new(PANE, "Selection", "list-checks", view, cx);
            pane::show(pane.on_close(move |w, cx| w.focus(&page, cx)), w, cx);
        });
    }
}
