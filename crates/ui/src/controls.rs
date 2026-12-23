//! Small parts shared by the chat panel and the settings.

use gpui::{
    Div, ElementId, Entity, FontWeight, MouseButton, SharedString, Stateful, div, prelude::*, px,
};

use crate::icons::icon;
use crate::names::Named;
use crate::prompt::Prompt;
use crate::theme::{self, rgb};

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

/// A small label above a field.
pub fn label(text: &'static str) -> Div {
    heading(text).text_size(px(12.))
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(theme::MUTED))
        .child(text.into())
}

/// A small word beside a name, such as "Free".
pub fn tag(text: &'static str, color: u32, fill: u32) -> Div {
    div()
        .flex_none()
        .px_1()
        .rounded_sm()
        .bg(rgb(fill))
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(text)
}

/// The frame of a one-line text box.
pub fn field(prompt: Entity<Prompt>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(prompt)
}

pub fn search_field(prompt: Entity<Prompt>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(icon("search", 14., theme::MUTED))
        .child(div().flex_1().min_w_0().child(prompt))
}

/// A button that leaves the keyboard focus where it was.
pub fn small_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_md()
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| {
            if primary {
                d.bg(rgb(theme::FOCUS))
                    .border_color(rgb(theme::FOCUS))
                    .text_color(rgb(theme::ON_FOCUS))
                    .hover(|s| s.opacity(0.9))
            } else {
                d.bg(rgb(theme::SURFACE))
                    .border_color(rgb(theme::BORDER))
                    .text_color(rgb(theme::TEXT))
                    .hover(|s| s.bg(rgb(theme::HOVER)))
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .map(|d| {
            let label: SharedString = label.into();
            d.named(label.clone()).child(label)
        })
}

pub fn icon_button(id: impl Into<ElementId>, name: &str) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .named_by(&id)
        .p_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .child(icon(name, 16., theme::TEXT))
}

/// A box to tick, with its text.
pub fn check(id: impl Into<ElementId>, text: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .named_as(gpui::Role::CheckBox, text.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded_sm()
                .border_1()
                .map(|d| {
                    if on {
                        d.bg(rgb(theme::FOCUS))
                            .border_color(rgb(theme::FOCUS))
                            .child(icon("check", 12., theme::ON_FOCUS))
                    } else {
                        d.bg(rgb(theme::SURFACE)).border_color(rgb(theme::MUTED))
                    }
                }),
        )
        .child(text)
}

/// One of a row of choices, of which one is chosen.
pub fn choice(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    chosen: bool,
) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .named_as(gpui::Role::RadioButton, text.clone())
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .cursor_pointer()
        .map(|d| {
            // GPUI takes one hover style only.
            if chosen {
                d.bg(rgb(theme::SELECTED)).border_color(rgb(theme::FOCUS))
            } else {
                d.bg(rgb(theme::SURFACE))
                    .border_color(rgb(theme::BORDER))
                    .hover(|s| s.bg(rgb(theme::HOVER)))
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(text)
}
