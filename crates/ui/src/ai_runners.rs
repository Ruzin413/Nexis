//! "Who runs the model" in the AI settings, for services that pass requests
//! on to several companies. Tab goes from one control to the next here, and
//! Space presses it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Context, Div, FocusHandle, KeyBinding, MouseButton,
    ScrollHandle, SharedString, Stateful, Window, actions, canvas, div, point, prelude::*, px,
};

use crate::ai_settings::{AiSettings, ServiceEvent};
use crate::controls::{check, choice, label, muted, small_button, tag};
use crate::icons::icon;
use crate::names::Named;
use crate::theme::{self, rgb};

actions!(ai_settings, [NextControl, ControlBefore]);

/// The key context of the AI settings.
pub(crate) const CONTEXT: &str = "AiSettings";

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", ControlBefore, Some(CONTEXT)),
    ]);
}

/// The choice for the model in use, as it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Runners {
    /// The wishes the service takes, such as "Cheapest".
    pub wishes: Vec<SharedString>,
    /// The chosen one's place among them.
    pub wish: usize,
    /// What it means, in one sentence.
    pub about: SharedString,
    /// The chosen companies cannot run the model now, and why.
    pub warning: Option<SharedString>,
    /// The companies, while one chooses oneself.
    pub companies: Option<Companies>,
    /// Only companies that keep nothing; `None` where there is no such
    /// choice.
    pub keep_nothing: Option<bool>,
    /// What to know about that.
    pub keep_nothing_note: Option<SharedString>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Companies {
    pub list: CompanyList,
    pub rows: Vec<CompanyRow>,
    /// Another one may take over; `None` where the service never does that.
    pub others: Option<bool>,
    /// Companies can be marked as never used.
    pub never: bool,
}

/// How reading the companies went.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CompanyList {
    #[default]
    Reading,
    /// What was read, in words.
    Read(SharedString),
    Failed(SharedString),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    /// Used, as the first, second, ... of so many.
    Used {
        place: usize,
        of: usize,
    },
    Never,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompanyRow {
    pub id: SharedString,
    pub name: SharedString,
    /// Price, speed and so on, in one line.
    pub detail: SharedString,
    pub mark: Mark,
    /// The service no longer lists it for this model.
    pub gone: bool,
}

/// What the user changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerChange {
    /// By its place in [`Runners::wishes`].
    Wish(usize),
    /// Use this company, or no longer.
    Use(String),
    /// Never use this company, or allow it again.
    Never(String),
    Move {
        id: String,
        up: bool,
    },
    Others(bool),
    KeepNothing(bool),
    ReadAgain,
}

/// The controls that Tab reaches.
#[derive(Default)]
pub(crate) struct Reach {
    stops: RefCell<HashMap<SharedString, FocusHandle>>,
    /// Tab was pressed: the control it reached is scrolled into view.
    follow: Rc<Cell<bool>>,
    pub(crate) scroll: ScrollHandle,
}

impl Reach {
    /// Other controls are shown from now on.
    pub(crate) fn forget(&self) {
        self.stops.borrow_mut().clear();
    }

    pub(crate) fn go(&self, back: bool, window: &mut Window, cx: &mut App) {
        self.follow.set(true);
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    }

    /// Makes `control` one that Tab reaches.
    fn stop(
        &self,
        id: impl Into<SharedString>,
        control: Stateful<Div>,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let handle = self
            .stops
            .borrow_mut()
            .entry(id.into())
            .or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true))
            .clone();
        control
            .track_focus(&handle)
            .focus_visible(|s| {
                // A ring around it, since a chosen one is blue already.
                let ring = |color, width| BoxShadow {
                    color: rgb(color).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(width),
                    inset: false,
                };
                s.shadow(vec![ring(theme::FOCUS, 3.), ring(theme::PANEL, 1.5)])
            })
            .children(self.follower(&handle, window))
    }

    fn follower(&self, handle: &FocusHandle, window: &Window) -> Option<AnyElement> {
        if !self.follow.get() || !handle.is_focused(window) {
            return None;
        }
        let (scroll, follow) = (self.scroll.clone(), Rc::clone(&self.follow));
        let look = canvas(
            move |place, window, cx| {
                follow.set(false);
                let seen = scroll.bounds();
                let by = if place.top() < seen.top() {
                    seen.top() - place.top() + px(8.)
                } else if place.bottom() > seen.bottom() {
                    seen.bottom() - place.bottom() - px(8.)
                } else {
                    return;
                };
                window.defer(cx, move |window, _| {
                    let mut offset = scroll.offset();
                    offset.y += by;
                    scroll.set_offset(offset);
                    window.refresh();
                });
            },
            |_, _, _, _| {},
        );
        let look = look.absolute().top_0().left_0().size_full();
        Some(look.into_any_element())
    }
}

/// A small button whose name says more than its face.
fn face(id: SharedString, name: String) -> Stateful<Div> {
    div()
        .id(id)
        .named(name)
        .flex()
        .flex_none()
        .items_center()
        .px_1()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .text_size(px(11.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

impl AiSettings {
    /// `service` and `model` are the ones the choice is for.
    pub(crate) fn runners(
        &self,
        service: &SharedString,
        model: &SharedString,
        shown: &Runners,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let view = cx.entity().downgrade();
        let on = |change: RunnerChange| {
            let (view, service, model) = (view.clone(), service.to_string(), model.to_string());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let event = ServiceEvent::ChangeRunners {
                    service: service.clone(),
                    model: model.clone(),
                    change: change.clone(),
                };
                // The settings are closed when the view is gone.
                let _ = view.update(cx, |_, cx| cx.emit(event));
            }
        };
        let mut wishes = Vec::new();
        for (i, name) in shown.wishes.iter().enumerate() {
            let id = SharedString::from(format!("runner-wish-{i}"));
            let button = choice(id.clone(), name.clone(), i == shown.wish)
                .text_size(px(12.))
                .on_click(on(RunnerChange::Wish(i)));
            wishes.push(self.reach.stop(id, button, window, cx));
        }
        let companies = shown.companies.as_ref().map(|companies| {
            let again = small_button("runners-again", "Read again", false)
                .on_click(on(RunnerChange::ReadAgain));
            let again = self.reach.stop("runners-again", again, window, cx);
            let head = div().flex().items_center().gap_2();
            let head = match &companies.list {
                CompanyList::Reading => head.child(muted("Reading who runs this model\u{2026}")),
                CompanyList::Read(what) => head.child(muted(what.clone())).child(again),
                CompanyList::Failed(why) => head
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(theme::BAD))
                            .child(why.clone()),
                    )
                    .child(again),
            };
            let mut rows = Vec::new();
            for row in &companies.rows {
                let id = |what: &str| SharedString::from(format!("runner-{what}-{}", row.id));
                let used = check(
                    id("use"),
                    row.name.clone(),
                    matches!(row.mark, Mark::Used { .. }),
                )
                .rounded_sm()
                .pr_1()
                .when(row.mark == Mark::Never, |d| d.text_color(rgb(theme::MUTED)))
                .on_click(on(RunnerChange::Use(row.id.to_string())));
                let mut line = div().flex().items_center().gap_2().child(self.reach.stop(
                    id("use"),
                    used,
                    window,
                    cx,
                ));
                if row.gone {
                    line = line.child(tag("No longer runs this model", theme::BAD, theme::PANEL));
                }
                if row.mark == Mark::Never {
                    line = line.child(tag("Never", theme::MUTED, theme::PANEL));
                }
                line = line.child(div().flex_1());
                if let Mark::Used { place, of } = row.mark
                    && of > 1
                {
                    line = line.child(muted(format!("{} of {of}", place + 1)));
                    for (up, possible, image, word) in [
                        (true, place > 0, "chevron-up", "up"),
                        (false, place + 1 < of, "chevron-down", "down"),
                    ] {
                        // It keeps its place, so that the other one does too.
                        let color = if possible { theme::TEXT } else { theme::BORDER };
                        let change = RunnerChange::Move {
                            id: row.id.to_string(),
                            up,
                        };
                        let button = face(id(word), format!("Move {} {word}", row.name))
                            .child(icon(image, 14., color))
                            .on_click(on(change));
                        line = line.child(self.reach.stop(id(word), button, window, cx));
                    }
                }
                if companies.never {
                    let (name, word) = if row.mark == Mark::Never {
                        (format!("Allow {} again", row.name), "Allow again")
                    } else {
                        (format!("Never use {}", row.name), "Never")
                    };
                    let button = face(id("never"), name)
                        .child(word)
                        .on_click(on(RunnerChange::Never(row.id.to_string())));
                    line = line.child(self.reach.stop(id("never"), button, window, cx));
                }
                rows.push(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .py_0p5()
                        .border_b_1()
                        .border_color(rgb(theme::BORDER))
                        .child(line)
                        .when(!row.detail.is_empty(), |d| {
                            d.child(
                                div()
                                    .pl(px(24.))
                                    .text_size(px(11.))
                                    .text_color(rgb(theme::MUTED))
                                    .child(row.detail.clone()),
                            )
                        }),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(head)
                .child(div().flex().flex_col().children(rows))
        });
        // Above the companies, because there can be a hundred of them.
        let others = shown.companies.as_ref().and_then(|c| c.others);
        let others = others.map(|others| {
            let switch = check("runner-others", "Use another one when mine is down", others)
                .rounded_sm()
                .pr_1()
                .on_click(on(RunnerChange::Others(!others)));
            div()
                .flex()
                .child(self.reach.stop("runner-others", switch, window, cx))
        });
        let keep_nothing = shown.keep_nothing.map(|kept| {
            let switch = check(
                "runner-keep-nothing",
                "Only companies that keep nothing",
                kept,
            )
            .rounded_sm()
            .pr_1()
            .on_click(on(RunnerChange::KeepNothing(!kept)));
            let note = shown.keep_nothing_note.clone().filter(|_| kept);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().flex().child(self.reach.stop(
                    "runner-keep-nothing",
                    switch,
                    window,
                    cx,
                )))
                .children(note.map(|n| muted(n).pl(px(24.))))
        });
        let warning = shown.warning.clone().map(|why| {
            div()
                .p_2()
                .rounded_md()
                .bg(rgb(theme::WARN))
                .border_1()
                .border_color(rgb(theme::WARN_BORDER))
                .child(why)
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .pt_2()
            .pb_4()
            .child(label("Who runs the model"))
            .child(div().flex().flex_wrap().gap_2().children(wishes))
            .child(muted(shown.about.clone()))
            .children(warning)
            .children(others)
            .children(keep_nothing)
            .children(companies)
    }
}
