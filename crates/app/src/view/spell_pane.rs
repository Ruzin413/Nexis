//! Spelling & Grammar beside the page: goes from mistake to mistake while
//! the page can be worked in.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use ed_model::doc::BlockId;
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, KeyDownEvent,
    MouseButton, SharedString, StyledText, Subscription, Window, div, prelude::*, px,
};

use super::DocumentView;
use super::bar::{button, grouped};
use super::spell::{Found, check};

const ID: &str = "spelling";
/// After the page was changed, so long passes before it is read again.
const PAUSE: Duration = Duration::from_millis(400);
/// So many changed paragraphs are checked at once; more in the background.
const FEW: usize = 8;
/// Paragraphs handed to the background at a time.
const PART: usize = 400;

struct Known {
    text: String,
    found: Vec<Found>,
}

pub(super) struct SpellPane {
    document: Entity<DocumentView>,
    focus: FocusHandle,
    known: HashMap<BlockId, Known>,
    /// The changes of the document and the round of rules it was read at.
    made: Option<(u64, u64)>,
    /// Everything wrong, in reading order.
    all: Rc<Vec<Found>>,
    now: Option<usize>,
    /// Where to look for the next.
    place: Option<(BlockId, usize)>,
    suggestions: Vec<String>,
    chosen: usize,
    own: Entity<Prompt>,
    waiting: bool,
    /// Select what is found next on the page. Not while somebody types there.
    jump: bool,
    /// Paragraphs not read yet.
    left: usize,
    _subscriptions: [Subscription; 2],
}

impl DocumentView {
    pub(super) fn spelling_open(&self) -> bool {
        self.spell_pane.upgrade().is_some()
    }

    /// F7: opens the pane, or goes to the next mistake.
    pub(super) fn check_spelling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_speller(cx);
        if let Some(pane) = self.spell_pane.upgrade() {
            pane::focus(ID, window, cx);
            // The pane asks this view, which is being changed now.
            window.defer(cx, move |window, cx| {
                pane.update(cx, |p, cx| p.step(true, window, cx));
            });
            return;
        }
        let document = cx.entity();
        let place = self.word().map(|e| {
            let start = e.selection_range().0;
            let word = e.words_here().filter(|w| w.0 == start.block);
            (start.block, word.map_or(start.offset, |w| w.1.start))
        });
        let view = cx.new(|cx| SpellPane::new(document, place, window, cx));
        self.spell_pane = view.downgrade();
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
        document: Entity<DocumentView>,
        place: Option<(BlockId, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own = cx.new(|cx| Prompt::new("Or write it yourself", cx).keeps_enter());
        let sent = cx.subscribe_in(&own, window, |p, _, s: &Submitted, w, cx| {
            p.change(&s.0.clone(), w, cx);
        });
        let watch = cx.observe(&document, |_, _, cx| cx.notify());
        SpellPane {
            document,
            focus: cx.focus_handle(),
            known: HashMap::new(),
            made: None,
            all: Rc::default(),
            now: None,
            place,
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
        let view = self.document.read(cx);
        let Some(e) = view.word() else { return };
        let state = (e.changes(), view.proof.round);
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
        let order = e.proof_order();
        if self.made.is_none_or(|m| m.1 != state.1) {
            self.known.clear();
        }
        let raw = |b: BlockId| e.doc().paragraph(b).map(|p| p.text.text.as_str());
        let is_new = |b: &BlockId| match (raw(*b), self.known.get(b)) {
            (Some(text), Some(known)) => known.text != text,
            (Some(text), None) => !text.is_empty(),
            _ => false,
        };
        let new: Vec<BlockId> = order.iter().copied().filter(is_new).collect();
        self.made = Some(state);
        if new.len() > FEW {
            return self.read(new, window, cx);
        }
        for b in new {
            let text = raw(b).unwrap_or_default().to_string();
            let found = view.problems_in(b);
            self.known.insert(b, Known { text, found });
        }
        self.gather(order, window, cx);
    }

    /// Reads many paragraphs, in the background and some at a time.
    fn read(&mut self, new: Vec<BlockId>, window: &mut Window, cx: &mut Context<Self>) {
        self.left = new.len();
        cx.spawn_in(window, async move |this, cx| {
            for part in new.chunks(PART) {
                let work = this.update(cx, |p, cx| {
                    let view = p.document.read(cx);
                    let (checker, once) = view.checker()?;
                    let e = view.word()?;
                    let texts = part.iter().filter_map(|b| {
                        let raw = e.doc().paragraph(*b)?.text.text.clone();
                        Some((*b, raw, e.proof_text(*b)?))
                    });
                    Some((checker, once, texts.collect::<Vec<_>>()))
                });
                let Ok(work) = work else { return };
                let Some((checker, once, texts)) = work else {
                    break;
                };
                let found = cx.background_executor().spawn(async move {
                    let each = texts.into_iter().map(|(b, text, p)| {
                        let found = check(&checker, &once, b, &p);
                        (b, Known { text, found })
                    });
                    each.collect::<Vec<_>>()
                });
                let found = found.await;
                let go_on = this.update_in(cx, |p, _, cx| {
                    p.left = p.left.saturating_sub(part.len()).max(1);
                    p.known.extend(found);
                    cx.notify();
                });
                if go_on.is_err() {
                    return;
                }
            }
            let _ = this.update_in(cx, |p, w, cx| {
                p.left = 0;
                let order = p.document.read(cx).word().map(|e| e.proof_order());
                p.gather(order.unwrap_or_default(), w, cx);
                // What was changed meanwhile.
                p.refresh(false, w, cx);
            });
        })
        .detach();
    }

    /// Lists what was found and goes to the first from the place on.
    fn gather(&mut self, order: Vec<BlockId>, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.current().cloned();
        let jump = std::mem::take(&mut self.jump);
        let at = |b: BlockId| order.iter().position(|o| *o == b);
        let place = self.place.and_then(|(b, i)| Some((at(b)?, i)));
        let mut all = Vec::new();
        let mut now = None;
        for (nth, b) in order.iter().enumerate() {
            for f in self.known.get(b).into_iter().flat_map(|k| &k.found) {
                if now.is_none() && place.is_none_or(|p| (nth, f.range.start) >= p) {
                    now = Some(all.len());
                }
                all.push(f.clone());
            }
        }
        // From the end on to the beginning.
        self.now = now.or((!all.is_empty()).then_some(0));
        self.all = Rc::new(all);
        if jump || self.current() != was.as_ref() {
            self.show(jump, window, cx);
        }
        cx.notify();
    }

    fn current(&self) -> Option<&Found> {
        self.all.get(self.now?)
    }

    /// Gets the suggestions for the mistake, and selects it on the page.
    fn show(&mut self, select: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.current().cloned() else {
            self.suggestions.clear();
            return;
        };
        self.place = Some((f.block, f.range.start));
        self.suggestions = self.document.update(cx, |v, cx| {
            if select
                && v.word_mut()
                    .is_some_and(|e| e.show_part(f.block, f.range.clone()))
            {
                v.selection_changed(window, cx);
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
        f: impl FnOnce(&mut DocumentView, &Found, &mut Window, &mut Context<DocumentView>) -> usize,
    ) {
        let Some(found) = self.current().cloned() else {
            return;
        };
        let end = self.document.update(cx, |v, cx| f(v, &found, window, cx));
        self.place = Some((found.block, end));
        self.jump = true;
        self.refresh(true, window, cx);
        cx.notify();
    }

    fn change(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let with = with.to_string();
        self.settle(window, cx, |v, f, w, cx| {
            v.correct_word(f, &with, w, cx);
            let caret = v.word().map(|e| e.selection().head);
            caret.map_or(f.range.end, |c| c.offset)
        });
    }

    fn change_all(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(word) = self.current().map(|f| f.word.clone()) else {
            return;
        };
        let same = self.all.iter().filter(|f| f.is_word() && f.word == word);
        let places: Vec<_> = same.map(|f| (f.block, f.range.clone())).collect();
        let with = with.to_string();
        self.settle(window, cx, |v, f, w, cx| {
            v.word_edit(w, cx, |e| {
                e.correct_all(places, &with);
            });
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
                let focus = self.document.read(cx).focus.clone();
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

    fn render_found(&self, f: &Found, can_edit: bool, cx: &mut Context<Self>) -> Div {
        let rows = self.suggestions.iter().enumerate().map(|(i, s)| {
            let with = s.clone();
            div()
                .id(("suggestion", i))
                .px_2()
                .py_1()
                .rounded_md()
                .when(can_edit, |d| {
                    d.cursor_pointer().hover(|d| d.bg(rgb(theme::HOVER)))
                })
                .when(i == self.chosen, |d| d.bg(rgb(theme::SELECTED)))
                .child(SharedString::from(f.label(s)))
                .when(can_edit, |d| {
                    d.on_click(cx.listener(move |p, _, w, cx| p.change(&with, w, cx)))
                })
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| {
            div()
                .px_2()
                .text_color(rgb(theme::MUTED))
                .child("No suggestions")
        });
        let same = self.all.iter().filter(|o| o.is_word() && o.word == f.word);
        let same = same.count();
        let press = |id: &'static str, name: String| button(id, name, false);
        let change = can_edit.then(|| {
            press("change", "Change".into()).on_click(cx.listener(|p, _, w, cx| {
                if let Some(word) = p.chosen_word(cx) {
                    p.change(&word, w, cx);
                }
            }))
        });
        let change_all = (can_edit && same > 1).then(|| {
            let name = format!("Change All {}", grouped(same));
            press("change-all", name).on_click(cx.listener(|p, _, w, cx| {
                if let Some(word) = p.chosen_word(cx) {
                    p.change_all(&word, w, cx);
                }
            }))
        });
        let ignore = press("ignore", "Ignore".into()).on_click(cx.listener(|p, _, w, cx| {
            p.settle(w, cx, |v, f, _, cx| {
                v.ignore_once(f, cx);
                f.range.end
            });
        }));
        let for_word = f.is_word().then(|| {
            [
                press("ignore-all", "Ignore All".into()).on_click(cx.listener(|p, _, w, cx| {
                    p.settle(w, cx, |v, f, _, cx| {
                        v.ignore_all(&f.word, cx);
                        f.range.end
                    });
                })),
                press("add-word", "Add to Dictionary".into()).on_click(cx.listener(
                    |p, _, w, cx| {
                        p.settle(w, cx, |v, f, _, cx| {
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
                    p.settle(w, cx, |v, f, _, cx| {
                        v.stop_checking(f.problem.kind, cx);
                        f.range.end
                    });
                },
            ))
        });
        let own = can_edit.then(|| {
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .child(self.own.clone())
        });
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
            .children(own)
            .child(line().children(change).children(change_all))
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
        let view = self.document.read(cx);
        let can_edit = view.word().is_some_and(|e| e.can_edit());
        let found = self.current().cloned();
        let muted = || div().text_color(rgb(theme::MUTED));
        let head = match (self.now, self.left) {
            (_, left) if left > 0 => format!("Reading, {} paragraphs to go...", grouped(left)),
            (Some(now), _) => format!("{} of {}", grouped(now + 1), grouped(self.all.len())),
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
        let body = match &found {
            Some(f) => Some(self.render_found(f, can_edit, cx)),
            None if self.left > 0 => None,
            None => Some(muted().child("Nothing is wrong with the spelling and grammar.")),
        };
        let options =
            button("spell-options", "Options...", false).on_click(cx.listener(|p, _, w, cx| {
                p.document.update(cx, |v, cx| v.ask_proofing(0, w, cx));
            }));
        div()
            .id("spelling")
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
