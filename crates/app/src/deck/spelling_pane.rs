//! Spelling & Grammar beside the slide: goes from mistake to mistake through
//! the whole presentation while the slides can be worked on.

use std::time::Duration;

use ed_slides::spelling::NOTES;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, KeyDownEvent,
    MouseButton, SharedString, StyledText, Subscription, Window, div, prelude::*, px,
};

use super::SlidesView;
use super::bar::button;
use super::spelling::{CheckSpelling, Place, Words, read};
use crate::view::spell::Found;
use crate::view::spell_dialogs::open_options;

const ID: &str = "slide-spelling";
/// After the slides were changed, so long passes before they are read again.
const PAUSE: Duration = Duration::from_millis(400);
/// So many changed paragraphs are checked at once; more in the background.
const FEW: usize = 8;
/// Paragraphs handed to the background at a time.
const PART: usize = 400;

pub(super) struct SpellPane {
    slides: Entity<SlidesView>,
    focus: FocusHandle,
    /// The changes of the slides and the round of rules they were read at.
    made: Option<(u64, u64)>,
    /// Everything wrong, in reading order.
    all: Vec<(Place, Found)>,
    now: Option<usize>,
    /// Where to look for the next.
    from: Option<(Place, usize)>,
    suggestions: Vec<String>,
    chosen: usize,
    own: Entity<Prompt>,
    waiting: bool,
    /// Select what is found next on the slide. Not while somebody types there.
    jump: bool,
    /// Paragraphs not read yet.
    left: usize,
    _subscriptions: [Subscription; 2],
}

impl SlidesView {
    pub(super) fn spelling_open(&self) -> bool {
        self.spelling.pane().is_some()
    }

    pub(super) fn spelling_key(
        &mut self,
        _: &CheckSpelling,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_spelling(window, cx);
    }

    /// F7: opens the pane, or goes to the next mistake.
    pub(super) fn check_spelling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_speller(cx);
        if let Some(pane) = self.spelling.pane() {
            pane::focus(ID, window, cx);
            // The pane asks this view, which is being changed now.
            window.defer(cx, move |window, cx| {
                pane.update(cx, |p, cx| p.step(true, window, cx));
            });
            return;
        }
        let slides = cx.entity();
        let from = self.editor.text_selection().map(|(a, h)| {
            let first = match (a.para, a.offset) <= (h.para, h.offset) {
                true => a,
                false => h,
            };
            let word = self.editor.words_here().map(|w| w.0.range.start);
            ((first.loc, first.para), word.unwrap_or(first.offset))
        });
        let notes = self.notes.as_ref().filter(|n| {
            let focus = n.text.focus_handle(cx);
            focus.is_focused(window)
        });
        let caret = notes.map(|n| n.text.read(cx).selection().start);
        let from = caret.and_then(|at| self.line_of_notes(at)).or(from);
        // Without a caret from the slide shown on.
        let shown = self.editor.proof_shown().first().map(|p| (*p, 0));
        let view = cx.new(|cx| SpellPane::new(slides, from.or(shown), window, cx));
        self.spelling.pane = Some(view.downgrade());
        let own = cx.entity().downgrade();
        let pane = Pane::new(ID, "Spelling & Grammar", "spell-check", view.clone(), cx);
        let pane = pane.on_close(move |_, cx| {
            let _ = own.update(cx, |_, cx| cx.notify());
        });
        pane::show(pane, window, cx);
        pane::focus(ID, window, cx);
        window.defer(cx, move |window, cx| {
            view.update(cx, |p, cx| p.refresh(true, window, cx));
        });
        cx.notify();
    }
}

impl SpellPane {
    fn new(
        slides: Entity<SlidesView>,
        from: Option<(Place, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own = cx.new(|cx| Prompt::new("Or write it yourself", cx).keeps_enter());
        let sent = cx.subscribe_in(&own, window, |p, _, s: &Submitted, w, cx| {
            p.change(&s.0.clone(), w, cx);
        });
        let watch = cx.observe(&slides, |_, _, cx| cx.notify());
        SpellPane {
            slides,
            focus: cx.focus_handle(),
            made: None,
            all: Vec::new(),
            now: None,
            from,
            suggestions: Vec::new(),
            chosen: 0,
            own,
            waiting: false,
            jump: true,
            left: 0,
            _subscriptions: [sent, watch],
        }
    }

    /// Reads what changed, after a pause unless `now`.
    fn refresh(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.slides.read(cx);
        let state = (view.editor.changes(), view.spelling.round);
        if self.left > 0 || self.made == Some(state) {
            return;
        }
        if !now {
            if !std::mem::replace(&mut self.waiting, true) {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = this.update_in(cx, |p, w, cx| {
                        p.waiting = false;
                        p.refresh(true, w, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            return;
        }
        let order = view.editor.proof_order();
        let words = order.iter().filter_map(|p| view.words(*p));
        let new: Vec<Words> = words.filter(|w| !view.is_known(w)).collect();
        self.made = Some(state);
        match new.len() > FEW {
            true => self.read(new, window, cx),
            false => self.gather(order, window, cx),
        }
    }

    /// Reads many paragraphs, in the background and some at a time.
    fn read(&mut self, new: Vec<Words>, window: &mut Window, cx: &mut Context<Self>) {
        self.left = new.len();
        let slides = self.slides.clone();
        cx.spawn_in(window, async move |this, cx| {
            for part in new.chunks(PART) {
                let part = part.to_vec();
                let work = this.update(cx, |p, cx| {
                    let view = p.slides.read(cx);
                    Some((view.checker()?, view.spelling.round))
                });
                let Ok(Some((checker, round))) = work else {
                    break;
                };
                let count = part.len();
                let look = async move { read(&checker, part) };
                let found = cx.background_executor().spawn(look).await;
                let _ = slides.update(cx, |v, _| {
                    // By other rules by now: read again below.
                    if v.spelling.round == round {
                        v.learn(found);
                    }
                });
                let go_on = this.update(cx, |p, cx| {
                    p.left = p.left.saturating_sub(count).max(1);
                    cx.notify();
                });
                if go_on.is_err() {
                    return;
                }
            }
            let _ = this.update_in(cx, |p, w, cx| {
                p.left = 0;
                let order = p.slides.read(cx).editor.proof_order();
                p.gather(order, w, cx);
                // What was changed meanwhile.
                p.refresh(false, w, cx);
            });
        })
        .detach();
    }

    /// Lists what was found and goes to the first from the place on.
    fn gather(&mut self, order: Vec<Place>, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.current().cloned();
        let jump = std::mem::take(&mut self.jump);
        let at = |p: Place| order.iter().position(|o| *o == p);
        let from = self.from.and_then(|(p, i)| Some((at(p)?, i)));
        let mut all = Vec::new();
        let mut now = None;
        self.slides.update(cx, |v, _| {
            for (nth, place) in order.iter().enumerate() {
                for f in v.problems_in(*place) {
                    if now.is_none() && from.is_none_or(|p| (nth, f.range.start) >= p) {
                        now = Some(all.len());
                    }
                    all.push((*place, f));
                }
            }
        });
        // From the end on to the beginning.
        self.now = now.or((!all.is_empty()).then_some(0));
        self.all = all;
        if jump || self.current() != was.as_ref() {
            self.show(jump, window, cx);
        }
        cx.notify();
    }

    fn current(&self) -> Option<&(Place, Found)> {
        self.all.get(self.now?)
    }

    /// Gets the suggestions for the mistake, and selects it on its slide.
    fn show(&mut self, select: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((place, f)) = self.current().cloned() else {
            self.suggestions.clear();
            return;
        };
        self.from = Some((place, f.range.start));
        self.suggestions = self.slides.update(cx, |v, cx| {
            if select && v.editor.show_part(place.0, place.1, f.range.clone()) {
                v.leave_outline();
                if place.0.shape == NOTES {
                    v.open_notes(cx);
                    v.sync_notes(cx);
                    v.select_in_notes(place.1, f.range.clone(), cx);
                }
                v.changed(window, cx);
            }
            v.suggestions(&f)
        });
        self.chosen = 0;
        self.own.update(cx, |p, cx| p.set_text("", cx));
        cx.notify();
    }

    /// To the next mistake or the one before.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.all.len();
        let Some(now) = self.now.filter(|_| n > 0) else {
            self.jump = true;
            return self.refresh(true, window, cx);
        };
        self.now = Some(match forward {
            true => (now + 1) % n,
            false => (now + n - 1) % n,
        });
        self.show(true, window, cx);
    }

    /// Does something about the current mistake and goes to the next.
    fn settle(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut SlidesView, Place, &Found, &mut Window, &mut Context<SlidesView>) -> usize,
    ) {
        let Some((place, found)) = self.current().cloned() else {
            return;
        };
        let slides = self.slides.clone();
        let end = slides.update(cx, |v, cx| f(v, place, &found, window, cx));
        self.from = Some((place, end));
        self.jump = true;
        self.refresh(true, window, cx);
        cx.notify();
    }

    fn change(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let with = with.to_string();
        self.settle(window, cx, |v, place, f, w, cx| {
            v.correct_word(place, f, &with, w, cx);
            let caret = v.editor.text_selection();
            caret.map_or(f.range.start + with.len(), |(_, h)| h.offset)
        });
    }

    fn change_all(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(word) = self.current().map(|(_, f)| f.word.clone()) else {
            return;
        };
        let same = |(_, f): &&(Place, Found)| f.is_word() && f.word == word;
        let place = |((loc, para), f): &(Place, Found)| ed_slides::find::Found {
            loc: *loc,
            para: *para,
            range: f.range.clone(),
        };
        let places: Vec<_> = self.all.iter().filter(same).map(place).collect();
        let with = with.to_string();
        self.settle(window, cx, |v, _, f, w, cx| {
            let r = v.editor.correct_all(&places, &with);
            v.report(r.map(|_| ()), w, cx);
            f.range.start
        });
    }

    fn chosen_word(&self, cx: &App) -> Option<String> {
        let own = self.own.read(cx).text().trim().to_string();
        match own.is_empty() {
            true => self.suggestions.get(self.chosen).cloned(),
            false => Some(own),
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What is typed into the box is for the box.
        if !self.focus.is_focused(window) {
            return;
        }
        let n = self.suggestions.len();
        match ev.keystroke.key.as_str() {
            "down" if n > 0 => self.chosen = (self.chosen + 1) % n,
            "up" if n > 0 => self.chosen = (self.chosen + n - 1) % n,
            "enter" => {
                if let Some(word) = self.chosen_word(cx) {
                    self.change(&word, window, cx);
                }
            }
            "f7" => self.step(!ev.keystroke.modifiers.shift, window, cx),
            "escape" => {
                let focus = self.slides.read(cx).focus.clone();
                window.focus(&focus, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_sentence(&self, f: &Found) -> Div {
        let text = format!("{}{}{}", f.before, f.word, f.after);
        let range = f.before.len()..f.before.len() + f.word.len();
        let color = match f.is_word() {
            true => theme::BAD,
            false => theme::FOCUS,
        };
        let mark = HighlightStyle {
            color: Some(rgb(color).into()),
            font_weight: Some(FontWeight::BOLD),
            background_color: Some(rgb(theme::SELECTED).into()),
            ..HighlightStyle::default()
        };
        div()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(StyledText::new(text).with_highlights([(range, mark)]))
    }

    fn render_found(&self, f: &Found, cx: &mut Context<Self>) -> Div {
        let rows = self.suggestions.iter().enumerate().map(|(i, s)| {
            let with = s.clone();
            div()
                .id(("suggestion", i))
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::HOVER)))
                .when(i == self.chosen, |d| d.bg(rgb(theme::SELECTED)))
                .child(SharedString::from(f.label(s)))
                .on_click(cx.listener(move |p, _, w, cx| p.change(&with, w, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| {
            div()
                .px_2()
                .text_color(rgb(theme::MUTED))
                .child("No suggestions")
        });
        let same = |(_, o): &&(Place, Found)| o.is_word() && o.word == f.word;
        let same = self.all.iter().filter(same).count();
        let press = |id: &'static str, name: String| button(id, name, false);
        let change = press("change", "Change".into()).on_click(cx.listener(|p, _, w, cx| {
            if let Some(word) = p.chosen_word(cx) {
                p.change(&word, w, cx);
            }
        }));
        let change_all = (same > 1).then(|| {
            press("change-all", format!("Change All {same}")).on_click(cx.listener(
                |p, _, w, cx| {
                    if let Some(word) = p.chosen_word(cx) {
                        p.change_all(&word, w, cx);
                    }
                },
            ))
        });
        let ignore = press("ignore", "Ignore".into()).on_click(cx.listener(|p, _, w, cx| {
            p.settle(w, cx, |v, place, f, _, cx| {
                v.ignore_once(place, f, cx);
                f.range.end
            });
        }));
        let for_word = f.is_word().then(|| {
            [
                press("ignore-all", "Ignore All".into()).on_click(cx.listener(|p, _, w, cx| {
                    p.settle(w, cx, |v, _, f, _, cx| {
                        v.ignore_all(&f.word, cx);
                        f.range.end
                    });
                })),
                press("add-word", "Add to Dictionary".into()).on_click(cx.listener(
                    |p, _, w, cx| {
                        p.settle(w, cx, |v, _, f, _, cx| {
                            v.add_to_dictionary(&f.word, cx);
                            f.range.end
                        });
                    },
                )),
            ]
        });
        let stop = (!f.is_word()).then(|| {
            press("stop-kind", "Do Not Check This Again".into()).on_click(cx.listener(
                |p, _, w, cx| {
                    p.settle(w, cx, |v, _, f, _, cx| {
                        v.stop_checking(f.problem.kind, cx);
                        f.range.end
                    });
                },
            ))
        });
        let own = div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .child(self.own.clone());
        let line = || div().flex().flex_wrap().gap_1();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(f.problem.message.to_string()),
            )
            .child(self.render_sentence(f))
            .child(div().flex().flex_col().children(rows).children(none))
            .child(own)
            .child(line().child(change).children(change_all))
            .child(
                line()
                    .child(ignore)
                    .children(for_word.into_iter().flatten())
                    .children(stop),
            )
    }
}

impl Focusable for SpellPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SpellPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, window, cx);
        let muted = || div().text_color(rgb(theme::MUTED));
        let current = self.current().cloned();
        let slides = self.slides.read(cx).editor.presentation();
        let slide = current
            .as_ref()
            .and_then(|(p, _)| slides.slide_index(p.0.slide));
        let head = match (self.now, slide, self.left) {
            (_, _, left) if left > 0 => format!("Reading, {left} paragraphs to go..."),
            (Some(now), Some(slide), _) => {
                let notes = current.as_ref().is_some_and(|c| c.0.0.shape == NOTES);
                let part = if notes { ", notes" } else { "" };
                format!(
                    "{} of {}, slide {}{part}",
                    now + 1,
                    self.all.len(),
                    slide + 1
                )
            }
            _ => String::new(),
        };
        let some = self.all.len() > 1;
        let head = div()
            .flex()
            .items_center()
            .gap_1()
            .child(muted().flex_1().child(head))
            .when(some, |d| {
                d.child(
                    button("previous", "Previous", false)
                        .on_click(cx.listener(|p, _, w, cx| p.step(false, w, cx))),
                )
                .child(
                    button("next", "Next", false)
                        .on_click(cx.listener(|p, _, w, cx| p.step(true, w, cx))),
                )
            });
        let body = match &current {
            Some((_, f)) => Some(self.render_found(f, cx)),
            None if self.left > 0 => None,
            None => Some(muted().child("Nothing is wrong with the spelling and grammar.")),
        };
        let options = button("spell-options", "Options...", false)
            .on_click(cx.listener(|_, _, w, cx| open_options(0, w, cx)));
        div()
            .id("slide-spelling")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_3()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .children(body)
            .child(div().flex().child(options))
    }
}
