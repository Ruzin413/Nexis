//! The speaker notes under the slide, and the list of animations beside it.

use ed_model::slides::{AnimationStart, SlideId, slide_char};
use ed_ui::actions::{Redo, Undo};
use ed_ui::prompt::{NewLine, Prompt};
use ed_ui::theme;
use gpui::{
    AppContext, Context, Div, Entity, Focusable, KeyBinding, MouseButton, MouseDownEvent,
    Subscription, Window, div, prelude::*, px as gpx, rgb,
};

use super::SlidesView;
use super::bar::button;

pub const NOTES: &str = "SlideNotes";
/// Of the notes under the slide.
const HEIGHT: f32 = 110.0;

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("SlideNotes > Prompt");
    vec![
        KeyBinding::new("enter", NewLine, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
    ]
}

pub struct Notes {
    pub(super) text: Entity<Prompt>,
    /// The slide whose notes the box holds.
    of: Option<SlideId>,
    _watch: Subscription,
}

impl SlidesView {
    pub(super) fn toggle_notes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.notes.take().is_some() {
            return;
        }
        self.open_notes(cx);
        if let Some(n) = &self.notes {
            window_focus(w, &n.text, cx);
        }
    }

    pub(super) fn open_notes(&mut self, cx: &mut Context<Self>) {
        if self.notes.is_some() {
            return;
        }
        let text = cx.new(|cx| Prompt::new("Click to add notes", cx));
        let watch = cx.observe(&text, |v: &mut Self, text, cx| {
            let current = v.editor.current_slide();
            if v.notes.as_ref().is_none_or(|n| n.of != current) {
                return;
            }
            let typed = text.read(cx).text();
            if typed == v.editor.notes() {
                return;
            }
            let typed = typed.replace("\r\n", "\n");
            let clean: String = typed.chars().filter(|c| slide_char(*c)).collect();
            if let Err(e) = v.editor.set_notes(&clean) {
                eprintln!("notes could not be changed: {e}");
            }
            cx.notify();
        });
        self.notes = Some(Notes {
            text,
            of: None,
            _watch: watch,
        });
        self.sync_notes(cx);
    }

    /// Puts the current slide's notes in the box, when they are not what it
    /// shows: after going to another slide, or an undo.
    pub(super) fn sync_notes(&mut self, cx: &mut Context<Self>) {
        let Some(n) = &mut self.notes else { return };
        let current = self.editor.current_slide();
        let notes = self.editor.notes();
        if n.of == current && n.text.read(cx).text() == notes {
            return;
        }
        n.of = current;
        n.text.update(cx, |t, cx| t.set_text(notes, cx));
    }

    /// The box scrolls when the text is higher than its place.
    pub(super) fn fit_notes(&mut self, cx: &mut Context<Self>) {
        let high = match self.zoom.page {
            true => self.page_notes_height(),
            false => Some(HEIGHT - 18.0),
        };
        if let (Some(n), Some(_)) = (&self.notes, high) {
            n.text.update(cx, |t, cx| t.set_most(high, cx));
        }
    }

    /// Forgets which slide the box is of: another presentation came.
    pub(super) fn reset_notes(&mut self) {
        if let Some(n) = &mut self.notes {
            n.of = None;
        }
    }

    /// A click below the last line of the notes is one in them too.
    pub(super) fn focus_notes(
        &mut self,
        _: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(n) = &self.notes {
            window.focus(&n.text.focus_handle(cx), cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn render_notes(&self, cx: &mut Context<Self>) -> Option<Div> {
        let n = self.notes.as_ref().filter(|_| !self.zoom.page)?;
        Some(
            div()
                .key_context(NOTES)
                .on_action(cx.listener(Self::undo))
                .on_action(cx.listener(Self::redo))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::focus_notes))
                .on_mouse_down(MouseButton::Right, cx.listener(Self::notes_menu))
                .flex_none()
                .h(gpx(HEIGHT))
                .px_4()
                .py_2()
                .bg(rgb(theme::SURFACE))
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::TEXT))
                .overflow_hidden()
                .child(n.text.clone()),
        )
    }

    // ---- Animations ----

    pub(super) fn render_animations(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.animation_pane {
            return None;
        }
        let listed = self.editor.listed_animations();
        let all = self.editor.animations();
        let slide = self
            .editor
            .current_slide()
            .and_then(|s| self.editor.presentation().slide(s))?;
        let chosen = self.editor.chosen_animations();
        let mut click = 0;
        let mut under = None;
        let mut rows = Vec::new();
        for (row, &i) in listed.iter().enumerate() {
            let a = &all[i];
            let trigger = slide.trigger(a);
            if trigger != under {
                (under, click) = (trigger, 0);
                let shape = trigger.and_then(|id| slide.find_shape(id));
                let name = shape.map_or("", |s| s.name.as_str());
                rows.push(
                    div()
                        .id(("animation-trigger", i))
                        .px_2()
                        .pt_3()
                        .pb_1()
                        .text_color(rgb(theme::MUTED))
                        .child(format!("On a click of {name}")),
                );
            }
            let with = |other: &usize| slide.trigger(&all[*other]) == trigger;
            let when = match a.start {
                AnimationStart::OnClick => {
                    click += 1;
                    click.to_string()
                }
                AnimationStart::WithPrevious => "with".into(),
                AnimationStart::AfterPrevious => "after".into(),
            };
            let name = slide.find_shape(a.shape).map_or("", |s| s.name.as_str());
            let on = chosen.contains(&i);
            let before = row.checked_sub(1).map(|r| listed[r]).filter(with);
            let after = listed.get(row + 1).copied().filter(with).map(|n| n + 1);
            let step = |id: &'static str, label: &'static str, gap: Option<usize>| {
                button((id, i), label, false)
                    .when(gap.is_none(), |d| d.opacity(0.4))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        if let Some(gap) = gap {
                            let r = v.editor.move_animation(i, gap);
                            v.report(r, w, cx);
                        }
                    }))
            };
            rows.push(
                div()
                    .id(("animation", i))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(theme::PRESSED)))
                    .hover(|s| s.bg(rgb(theme::HOVER)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.editor.choose_animation(i);
                        v.changed(w, cx);
                    }))
                    .child(
                        div()
                            .w(gpx(34.))
                            .flex_none()
                            .text_color(rgb(theme::MUTED))
                            .child(when),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(name.to_string()))
                            .child(
                                div()
                                    .text_size(gpx(11.))
                                    .text_color(rgb(theme::MUTED))
                                    .child(super::effects::name_of(a)),
                            ),
                    )
                    .child(step("animation-up", "\u{2191}", before))
                    .child(step("animation-down", "\u{2193}", after))
                    .child(
                        button(("animation-delete", i), "\u{d7}", false).on_click(cx.listener(
                            move |v, _, w, cx| {
                                cx.stop_propagation();
                                let r = v.editor.remove_animation(i);
                                v.report(r, w, cx);
                            },
                        )),
                    ),
            );
        }
        let hint = rows.is_empty().then(|| {
            div()
                .p_3()
                .text_color(rgb(theme::MUTED))
                .child("Select a shape, then choose an effect in the Animations tab.")
        });
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(gpx(260.))
                .h_full()
                .bg(rgb(theme::PANEL))
                .border_l_1()
                .border_color(rgb(theme::BORDER))
                .text_size(gpx(13.))
                .text_color(rgb(theme::TEXT))
                .child(div().px_3().py_2().child("Animations, in order"))
                .children(hint)
                .child(
                    div()
                        .id("animation-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows),
                ),
        )
    }
}

fn window_focus(w: &mut Window, text: &Entity<Prompt>, cx: &mut Context<SlidesView>) {
    let focus = gpui::Focusable::focus_handle(text.read(cx), cx);
    w.focus(&focus, cx);
}
