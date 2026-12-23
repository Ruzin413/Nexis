//! The settings page for pictures by AI: who paints, with which key and
//! model, and how much a file may cost.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use crate::ai_settings::{AiSettings, KeyState, ServiceEvent};
use crate::controls::{check, choice, field, label, muted, small_button};
use crate::icons::icon;
use crate::names::Named;
use crate::theme::{self, rgb};

#[derive(Clone, Debug, PartialEq)]
pub struct PaintServiceRow {
    pub id: SharedString,
    pub name: SharedString,
    pub chosen: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintRow {
    pub id: SharedString,
    pub name: SharedString,
    /// Such as "about $0.01 a picture".
    pub price: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum PaintModels {
    #[default]
    NotLoaded,
    Loading,
    Failed(SharedString),
    Loaded(Vec<PaintRow>),
}

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaintState {
    pub services: Vec<PaintServiceRow>,
    /// The name of the chosen one.
    pub service: SharedString,
    /// It has a key of its own, not the one the chat uses.
    pub own_key: bool,
    pub key: KeyState,
    pub note: Option<SharedString>,
    pub models: PaintModels,
    pub selected: Option<SharedString>,
    /// Dollars, as they are typed.
    pub limit: SharedString,
    pub problem: Option<SharedString>,
}

/// What the user did. Not `Debug`: keys are secret.
pub enum PaintChange {
    /// The user came to the page.
    Shown,
    Service(String),
    /// Use a key of its own, or the one the chat uses.
    OwnKey(bool),
    SaveKey(String),
    RemoveKey,
    Model(String),
    /// Dollars one file may cost, as typed.
    Limit(String),
    /// Read the models again.
    Again,
}

fn send(change: PaintChange, cx: &mut Context<AiSettings>) {
    cx.emit(ServiceEvent::Paint(change));
}

impl AiSettings {
    fn paint_key(&self, s: &PaintState, cx: &mut Context<Self>) -> Div {
        let shared = format!("Use the key of {} that the chat uses", s.service);
        let saved = s.key == KeyState::Saved;
        let state = match (&s.key, s.own_key) {
            (KeyState::Failed(why), _) => why.clone(),
            (KeyState::NotUsed, _) => "It needs no key.".into(),
            (KeyState::Saved, true) => "A key for pictures is saved.".into(),
            (KeyState::Saved, false) => "That key is saved.".into(),
            (KeyState::Missing, true) => "Paste the key for pictures and press Enter.".into(),
            (KeyState::Missing, false) => {
                "That key is not saved yet: save it under Services and models, or use one of its own."
                    .into()
            }
        };
        let own = s.own_key;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(label("Key"))
            .child(
                check("paint-shared-key", shared, !own)
                    .on_click(cx.listener(move |_, _, _, cx| send(PaintChange::OwnKey(!own), cx))),
            )
            .child(muted(state))
            .when(own && !saved, |d| {
                d.child(div().flex().child(field(self.paint_key.clone())))
            })
            .when(own && saved, |d| {
                d.child(
                    div().flex().child(
                        small_button("paint-remove-key", "Remove key", false)
                            .on_click(cx.listener(|_, _, _, cx| send(PaintChange::RemoveKey, cx))),
                    ),
                )
            })
    }

    fn paint_models(&self, s: &PaintState, cx: &mut Context<Self>) -> Div {
        let part = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label("Model, the cheapest first"));
        let rows = match &s.models {
            PaintModels::NotLoaded => {
                return part.child(muted("The models are listed once there is a key."));
            }
            PaintModels::Loading => {
                return part.child(muted("Asking for the models and their prices\u{2026}"));
            }
            PaintModels::Failed(why) => {
                return part
                    .child(div().text_color(rgb(theme::BAD)).child(why.clone()))
                    .child(
                        div().flex().child(
                            small_button("paint-again", "Try again", false)
                                .on_click(cx.listener(|_, _, _, cx| send(PaintChange::Again, cx))),
                        ),
                    );
            }
            PaintModels::Loaded(rows) => rows,
        };
        let rows = rows.iter().enumerate().map(|(i, m)| {
            let chosen = s.selected.as_ref() == Some(&m.id);
            let id = m.id.to_string();
            div()
                .id(("paint-model", i))
                .named(m.name.clone())
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .when(chosen, |d| d.bg(rgb(theme::SELECTED)))
                .when(!chosen, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
                .child(div().flex_1().min_w_0().truncate().child(m.name.clone()))
                .child(muted(m.price.clone()))
                .when(chosen, |d| d.child(icon("check", 14., theme::FOCUS)))
                .on_click(cx.listener(move |_, _, _, cx| send(PaintChange::Model(id.clone()), cx)))
        });
        let rows: Vec<_> = rows.collect();
        part.child(
            div()
                .id("paint-models")
                .flex()
                .flex_col()
                .max_h(px(260.))
                .overflow_y_scroll()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .children(rows),
        )
    }

    pub(crate) fn pictures_page(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.paints();
        let services = s.services.iter().enumerate().map(|(i, row)| {
            let id = row.id.to_string();
            choice(("paint-service", i), row.name.clone(), row.chosen).on_click(
                cx.listener(move |_, _, _, cx| send(PaintChange::Service(id.clone()), cx)),
            )
        });
        let services: Vec<_> = services.collect();
        let typed = self.limit.read(cx).text().trim() != s.limit.as_ref();
        div()
            .id("ai-pictures")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap_4()
            .child(muted(
                "Whenever a picture is wanted you are asked where it comes from: your own, an icon, a free photo, or painted by AI. This is for the last one. Nothing is painted before you have seen the price and said yes.",
            ))
            .when_some(s.problem.clone(), |d, why| {
                d.child(div().text_color(rgb(theme::BAD)).child(why))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("Service that paints"))
                    .child(div().flex().flex_wrap().gap_2().children(services))
                    .children(s.note.clone().map(muted)),
            )
            .child(self.paint_key(s, cx))
            .child(self.paint_models(s, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("Most that the pictures of one file may cost, in dollars"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex().w(px(110.)).child(field(self.limit.clone())))
                            .child(small_button("save-limit", "Save", typed).on_click(
                                cx.listener(|this, _, _, cx| {
                                    let text = this.limit.read(cx).text().to_owned();
                                    send(PaintChange::Limit(text), cx);
                                }),
                            )),
                    ),
            )
            .child(muted(
                "Free photos need no key: only the search words go to Wikimedia Commons and Openverse.",
            ))
    }
}
