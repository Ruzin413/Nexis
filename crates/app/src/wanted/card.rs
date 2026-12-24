//! How the card looks: the question with its four answers, what was found
//! to choose from, the price, and what came.

use ed_ai_client::{License, Photo};
use ed_ui::Kind;
use ed_ui::controls::{check, choice, field, heading, icon_button, muted, small_button};
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::shape_picker::icon_tile;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, Context, Div, KeyDownEvent, ObjectFit, SharedString, Stateful, Window, div, img,
    prelude::*, px,
};

use crate::ai::settings::dollars;

use super::choice::{INVENTED, Line, Source, State, advice, order, price_words};
use super::desk::{Desk, DeskEvent};
use crate::ai::painting::TRIES;

const QUESTION: &str = "Where should it come from?";
const THUMB: (f32, f32) = (88., 66.);
/// About as wide as the card in the chat.
const WIDE: f32 = 320.;
/// The chat keeps room for the conversation.
const HIGHEST: f32 = 440.;

fn short(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => text.chars().take(most).collect::<String>() + "\u{2026}",
        false => text.to_owned(),
    }
}

/// A line's state in a word or two, for the list of several.
fn stands(state: &State) -> &'static str {
    match state {
        State::Ask | State::Words => "Where from?",
        State::Mine(_) | State::Photos(_) | State::Icons(_) | State::Tries(_) => "Choose one",
        State::Busy(what) => what,
        State::Price => "Paint it?",
        State::Done(_) => "Look at it",
        State::Kept(_) => "In its place",
        State::Twice(_) => "There already",
        State::Failed(_) => "Did not work",
        State::Away => "None",
    }
}

impl Desk {
    /// The line that is shown whole: the one the user opened, else the first
    /// without an answer.
    pub(super) fn current(&self) -> Option<&Line> {
        let of = |id: u64| self.lines.list.iter().find(|l| l.id == id);
        self.open
            .and_then(of)
            .or_else(|| self.lines.next().and_then(of))
            .or_else(|| self.lines.list.first())
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What is typed into the box of words belongs there.
        if !self.is_at_question(window) || e.keystroke.modifiers.modified() {
            return;
        }
        if e.keystroke.key == "enter" {
            self.enter(window, cx);
            return cx.stop_propagation();
        }
        if self.how_many {
            return;
        }
        let Some(line) = self.current() else { return };
        let id = line.id;
        let number = e.keystroke.key.parse::<usize>().ok();
        let source = number.and_then(|n| order(&line.wish).get(n.checked_sub(1)?).copied());
        let source = source.filter(|_| matches!(line.state, State::Ask));
        if let Some(source) = source {
            cx.stop_propagation();
            self.answer(id, source, window, cx);
        }
    }

    fn sources(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let known = !line.wish.shows.is_empty();
        let (best, reason) = advice(&line.wish);
        let rows = order(&line.wish)
            .into_iter()
            .enumerate()
            .map(|(i, source)| {
                let best = known && source == best;
                let missing = match source {
                    Source::Painted => self.offer.as_ref().err().cloned(),
                    _ => None,
                };
                let about = match (&missing, source) {
                    (Some(reason), _) => reason.clone(),
                    _ if best && line.wish.real => reason.into(),
                    _ if best => format!("Best: {reason}"),
                    (_, Source::Painted) if line.wish.real => INVENTED.into(),
                    (_, Source::Mine) => "from this PC or this file".into(),
                    (_, Source::Icon) => "a plain sign".into(),
                    (_, Source::Photo) => "with its author named".into(),
                    (_, Source::Painted) => match &self.offer {
                        Ok(offer) => match offer.price {
                            Some(p) => format!("about {}, {}", dollars(p), offer.model),
                            None => format!("price not known, {}", offer.model),
                        },
                        Err(_) => String::new(),
                    },
                };
                div()
                    .id(("source", i))
                    .named(source.name())
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(30.))
                    .px_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if best { theme::FOCUS } else { theme::BORDER }))
                    .when(best, |d| d.bg(rgb(theme::SELECTED)))
                    .when(!best, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_none()
                            .w(px(12.))
                            .text_color(rgb(theme::MUTED))
                            .child(format!("{}", i + 1)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .when(missing.is_some(), |d| d.text_color(rgb(theme::MUTED)))
                            .child(source.name()),
                    )
                    .child(
                        muted(about)
                            .text_size(px(11.))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(missing.is_some(), |d| {
                        d.child(small_button("to-settings", "Settings", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.settings(window, cx);
                            }),
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.answer(id, source, window, cx);
                    }))
            });
        let rows: Vec<_> = rows.collect();
        let open = self.lines.unanswered();
        div()
            .flex()
            .flex_col()
            .gap_1()
            // The card in the chat has it as its title.
            .when(self.alone, |d| d.child(heading(QUESTION)))
            // Before the answers: with it one answer is enough.
            .when(open > 1, |d| {
                let all = format!("The same for all {open}");
                d.child(
                    check("same-for-all", all, self.for_all).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.for_all = !this.for_all;
                            cx.notify();
                        },
                    )),
                )
            })
            .children(rows)
    }

    fn words_field(&self, cx: &mut Context<Self>) -> Div {
        let some = self.has_words(cx);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(field(self.words.clone()))
            .child(
                small_button("use-words", "OK", some)
                    .on_click(cx.listener(|this, _, _, cx| this.use_words(cx))),
            )
    }

    fn no_picture(&self, id: u64, cx: &mut Context<Self>) -> Div {
        div().flex().child(
            small_button("no-picture", "No picture here", false)
                .on_click(cx.listener(move |this, _, _, cx| this.leave_out(id, cx))),
        )
    }

    /// Back to the four sources, or no picture at all.
    fn others(&self, id: u64, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                small_button("another-source", "Another source", false)
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_again(id, cx))),
            )
            .when(!self.alone, |d| d.child(self.no_picture(id, cx)))
    }

    fn thumb(&self, key: &str, larger: f32) -> Div {
        let image = self.previews.get(key).cloned().flatten();
        div()
            .w(px(THUMB.0 * larger))
            .h(px(THUMB.1 * larger))
            .rounded_sm()
            .overflow_hidden()
            .bg(rgb(theme::PANEL))
            .flex()
            .items_center()
            .justify_center()
            .map(|d| match image {
                Some(i) => d.child(img(i).size_full().object_fit(ObjectFit::Cover)),
                // It is on its way.
                None => d.child(icon("image", 18., theme::MUTED)),
            })
    }

    fn photo(&self, id: u64, n: usize, photo: &Photo, cx: &mut Context<Self>) -> Stateful<Div> {
        let used = self.photo_in_use(id, photo, cx);
        let by = match photo.author.is_empty() {
            true => "Author not named".to_owned(),
            false => short(&photo.author, 26),
        };
        let taken = photo.clone();
        div()
            .id(("photo", n))
            .named(SharedString::from(photo.credit()))
            .w(px(THUMB.0))
            .cursor_pointer()
            .hover(|s| s.opacity(0.8))
            .child(self.thumb(&photo.preview, 1.))
            .children(used.map(|at| {
                let words = format!("Already {}", at.trim_start_matches("already "));
                div()
                    .text_size(px(10.))
                    .text_color(rgb(theme::BAD))
                    .truncate()
                    .child(words)
            }))
            .child(muted(by).text_size(px(10.)).truncate())
            .child(
                muted(photo.license_name.clone())
                    .text_size(px(10.))
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_photo(id, taken.clone(), cx)))
    }

    fn photos_view(&self, line: &Line, photos: &[Photo], cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let tiles = photos.iter().enumerate();
        let tiles: Vec<_> = tiles.map(|(n, p)| self.photo(id, n, p, cx)).collect();
        let alike = photos.iter().any(|p| p.license == License::BySa);
        let list = self.kind != Kind::Excel;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(line.note.clone())
            .child(div().flex().flex_wrap().gap_2().children(tiles))
            .child(self.words_field(cx))
            .when(alike, |d| {
                d.child(muted(
                    "BY-SA: when you change such a photo and pass it on, the changed photo has the same license.",
                ))
            })
            .when(list, |d| {
                let text = "Name the authors in one list at the end";
                d.child(
                    check("authors-at-end", text, self.list_at_end).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.list_at_end = !this.list_at_end;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(muted(
                "Only the search words go to Wikimedia Commons and Openverse, nothing of your file.",
            ))
    }

    /// All whose price is asked, this one among them.
    fn all_to_paint(&self, id: u64) -> Vec<u64> {
        let mut all = self.lines.to_paint();
        if !all.contains(&id) {
            all.push(id);
        }
        all
    }

    /// How many are painted for each picture.
    fn tries(&self) -> usize {
        self.offer.as_ref().map_or(1, |o| o.tries.max(1))
    }

    pub(super) fn paint_all(&mut self, id: u64, cx: &mut Context<Self>) {
        let all = self.all_to_paint(id);
        if self.price(all.len() * self.tries()).is_ok() {
            cx.emit(DeskEvent::Paint(all));
        }
    }

    /// One, two or four to choose from, each with its price.
    fn tries_view(&self, count: usize, cx: &mut Context<Self>) -> Div {
        let now = self.tries();
        let each = self.offer.as_ref().ok().and_then(|o| o.price);
        let tiles = TRIES.into_iter().map(|n| {
            let price = each.map(|p| format!(", {}", dollars(p * (n * count) as f64)));
            let words = format!("{n}{}", price.unwrap_or_default());
            choice(("tries", n), words, n == now)
                .text_size(px(12.))
                .px_2()
                .py_0()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DeskEvent::Tries(n))))
        });
        let tiles: Vec<_> = tiles.collect();
        let words = match count {
            1 => "Paint so many to choose from:",
            _ => "Paint so many of each to choose from:",
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(muted(words))
            .children(tiles)
    }

    fn price_view(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let all = self.all_to_paint(id);
        let tries = self.tries();
        let button = |name: &'static str, ids: Vec<u64>, cx: &mut Context<Self>| {
            let count = ids.len() * tries;
            match self.price(count) {
                Ok(each) => div().child(
                    small_button(
                        name,
                        format!("Paint {}", price_words(count, each)),
                        name == "paint-all",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        cx.emit(DeskEvent::Paint(ids.clone()));
                    })),
                ),
                Err(reason) => muted(reason),
            }
        };
        let several = all.len() > 1;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(line.wish.real, |d| d.child(format!("{INVENTED}.")))
            .child(self.tries_view(all.len(), cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("paint-all", all, cx))
                    .when(several, |d| d.child(button("paint-one", vec![id], cx))),
            )
            .child(muted("Something different? Say it in a sentence:"))
            .child(self.words_field(cx))
            .child(muted(
                "The description goes to the service that paints. You pay it with your key.",
            ))
    }

    fn detail(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let body = div().flex().flex_col().gap_2();
        match &line.state {
            State::Ask => body
                .child(self.sources(line, cx))
                .when(!self.alone, |d| d.child(self.no_picture(id, cx))),
            State::Words => body
                .child(heading("What should it show?"))
                .child(self.words_field(cx))
                .child(self.others(id, cx)),
            State::Mine(names) => {
                let tiles = names.iter().enumerate().map(|(n, key)| {
                    let taken = key.clone();
                    div()
                        .id(("own-picture", n))
                        .named(SharedString::from(format!("Picture {} of the file", n + 1)))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.8))
                        .child(self.thumb(key, 1.))
                        .on_click(cx.listener(move |this, _, _, cx| this.take_mine(id, &taken, cx)))
                });
                let tiles: Vec<_> = tiles.collect();
                body.child(
                    div().flex().child(
                        small_button("choose-file", "Choose a file\u{2026}", true)
                            .on_click(cx.listener(move |this, _, _, cx| this.pick(id, cx))),
                    ),
                )
                .child(muted("Or one that is in this file:"))
                .child(div().flex().flex_wrap().gap_2().children(tiles))
                .child(self.others(id, cx))
            }
            State::Busy(what) if self.is_chosen(id) => {
                let next = self.next_to_choose(id).map(|next| {
                    div()
                        .flex()
                        .child(small_button("next-picture", "Next picture", true).on_click(
                            cx.listener(move |this, _, window, cx| this.go_to(next, window, cx)),
                        ))
                });
                body.child(muted(*what))
                    .children(next)
                    .child(self.others(id, cx))
            }
            State::Busy(what) => body.child(muted(*what)).child(
                div().flex().child(
                    small_button("stop-pictures", "Stop", false)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ),
            ),
            State::Photos(photos) => body
                .child(self.photos_view(line, photos, cx))
                .child(self.others(id, cx)),
            State::Icons(icons) => {
                let tiles = icons.iter().enumerate().map(|(n, icon)| {
                    let name = icon.name;
                    icon_tile(("wanted-icon", n), icon)
                        .on_click(cx.listener(move |this, _, _, cx| this.take_icon(id, name, cx)))
                });
                let tiles: Vec<_> = tiles.collect();
                body.when(tiles.is_empty(), |d| {
                    d.child(muted("No icon is called so. Try other words, in English."))
                })
                .child(div().flex().flex_wrap().gap_1().children(tiles))
                .child(self.words_field(cx))
                .child(self.others(id, cx))
            }
            State::Price => body
                .child(self.price_view(line, cx))
                .child(self.others(id, cx)),
            State::Tries(keys) => {
                let tiles = keys.iter().enumerate().map(|(n, key)| {
                    let taken = key.clone();
                    div()
                        .id(("painted", n))
                        .named(SharedString::from(format!("Take painting {}", n + 1)))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.8))
                        .child(self.thumb(key, 1.5))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.take_try(id, &taken, cx);
                        }))
                });
                let tiles: Vec<_> = tiles.collect();
                body.child(muted("Take the one you like; the others are thrown away."))
                    .child(div().flex().flex_wrap().gap_2().children(tiles))
                    .child(self.others(id, cx))
            }
            State::Done(what) | State::Kept(what) => {
                let kept = matches!(line.state, State::Kept(_));
                let painted = line.source == Some(Source::Painted);
                body.children(self.picture(id))
                    .child(muted(what.clone()))
                    .when(!kept, |d| d.child(self.keep_view(line, cx)))
                    .when(painted, |d| {
                        d.child(div().flex().child(
                            small_button("paint-again", "Paint it again", false).on_click(
                                cx.listener(move |this, _, _, cx| this.paint_again(id, cx)),
                            ),
                        ))
                    })
                    .child(self.others(id, cx).when(!self.alone, |d| {
                        // A press on the picture itself goes nowhere.
                        d.child(
                            small_button("show-in-file", "Show it in the file", false).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.show_place(id, window, cx)
                                }),
                            ),
                        )
                    }))
            }
            State::Failed(text) => {
                body.child(div().text_color(rgb(theme::BAD)).child(text.clone()))
                    .when(line.source == Some(Source::Painted), |d| {
                        d.child(div().flex().child(
                            small_button("settings-of-pictures", "Settings", false).on_click(
                                cx.listener(|this, _, window, cx| this.settings(window, cx)),
                            ),
                        ))
                    })
                    .when(line.source != Some(Source::Mine), |d| {
                        d.child(self.words_field(cx))
                    })
                    .child(self.others(id, cx))
            }
            State::Twice(at) => body
                .child(format!("This picture is {at}."))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            small_button("choose-another", "Choose another", true).on_click(
                                cx.listener(move |this, _, _, cx| this.repeat(id, false, cx)),
                            ),
                        )
                        .child(small_button("use-again", "Use it again", false).on_click(
                            cx.listener(move |this, _, _, cx| this.repeat(id, true, cx)),
                        )),
                )
                .child(self.others(id, cx)),
            State::Away => body.child(self.others(id, cx)),
        }
    }

    /// The picture that came, as large as the card has room for.
    fn picture(&self, id: u64) -> Option<Div> {
        let shown = self.came.get(&id)?;
        let high = (WIDE / shown.ratio).clamp(24., 160.);
        Some(
            div()
                .flex()
                .justify_center()
                .w_full()
                .h(px(high))
                .rounded_md()
                .overflow_hidden()
                .bg(rgb(theme::PANEL))
                .child(
                    img(shown.image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
        )
    }

    /// The button that ends a picture, and the way to do all others alike.
    fn keep_view(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let others = |l: &&Line| l.id != id && l.state.is_open();
        let label = match self.lines.list.len() {
            1 => "Keep it",
            _ if self.lines.list.iter().any(|l| others(&l)) => "Keep it, next picture",
            _ => "Done",
        };
        let rest = self.lines.rest(id);
        let alike = line.source.filter(|_| !rest.is_empty());
        let alike = alike.and_then(|source| {
            let n = rest.len();
            let what = match (source, n) {
                (_, 1) => "the other one".to_owned(),
                (_, n) => format!("the other {n}"),
            };
            Some(match source {
                Source::Painted => {
                    let count = n * self.tries();
                    let each = self.price(count).ok()?;
                    let price = each.map(|p| dollars(p * count as f64));
                    let price = price.map_or("price not known".into(), |p| format!("about {p}"));
                    format!("Paint {what} too, {price}")
                }
                Source::Photo => format!("Free photos for {what} too"),
                Source::Icon => format!("Icons for {what} too"),
                Source::Mine => return None,
            })
        });
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                small_button("keep-picture", label, true)
                    .on_click(cx.listener(move |this, _, window, cx| this.keep(id, window, cx))),
            )
            .children(alike.map(|words| {
                small_button("same-for-rest", words, false).on_click(
                    cx.listener(move |this, _, window, cx| this.same_for_rest(id, window, cx)),
                )
            }))
    }

    /// The first question: how many of those wished for, and which.
    fn how_many_view(&self, cx: &mut Context<Self>) -> Div {
        let all: Vec<u64> = self.lines.list.iter().map(|l| l.id).collect();
        let n = all.len();
        let some = [3, 1].into_iter().filter(|k| *k < n);
        let mut counts = vec![(format!("All {n}"), n)];
        counts.extend(some.map(|k| (k.to_string(), k)));
        counts.push(("None".to_owned(), 0));
        let ticked: Vec<u64> = all
            .iter()
            .copied()
            .filter(|id| !self.unticked.contains(id))
            .collect();
        let buttons = counts.into_iter().map(|(words, k)| {
            let first: Vec<u64> = all.iter().copied().take(k).collect();
            small_button(("how-many", k), words, false).on_click(
                cx.listener(move |this, _, window, cx| this.take_only(&first, window, cx)),
            )
        });
        let buttons: Vec<_> = buttons.collect();
        let rows = self.lines.list.iter().enumerate().map(|(i, line)| {
            let id = line.id;
            let words = format!("{}. {}", i + 1, line.wish.shows);
            check(("want-it", i), "", !self.unticked.contains(&id))
                .named(SharedString::from(words.clone()))
                .text_size(px(12.))
                .w_full()
                .child(div().flex_1().min_w_0().truncate().child(words))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.unticked.remove(&id) {
                        this.unticked.insert(id);
                    }
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();
        let chosen = (!ticked.is_empty()).then(|| {
            let words = match ticked.len() {
                1 => "Go on with 1 picture".to_owned(),
                n => format!("Go on with {n} pictures"),
            };
            div()
                .flex()
                .child(small_button("take-ticked", words, true).on_click(
                    cx.listener(move |this, _, window, cx| this.take_only(&ticked, window, cx)),
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().flex_wrap().gap_2().children(buttons))
            .child(muted("With fewer, the first ones: they add most."))
            // Above the list: a low panel would hide it below.
            .children(chosen)
            .child(div().flex().flex_col().gap_1().children(rows))
    }

    /// Several pictures, a line each. The open one is chosen.
    fn list(&self, open: u64, cx: &mut Context<Self>) -> Div {
        let rows = self.lines.list.iter().enumerate().map(|(n, line)| {
            let id = line.id;
            let words = format!(
                "{}. {} \u{b7} {}",
                n + 1,
                short(&line.wish.shows, 34),
                match self.is_chosen(id) {
                    true => "Chosen",
                    false => stands(&line.state),
                }
            );
            let kept = matches!(line.state, State::Kept(_));
            let row = choice(("wanted", n), words, id == open)
                .text_size(px(12.))
                .px_2()
                .py_0()
                .flex_1()
                .min_w_0()
                .truncate()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open = Some(id);
                    cx.notify();
                }));
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(row)
                .when(kept, |d| d.child(icon("check", 14., theme::GOOD)))
        });
        let rows: Vec<_> = rows.collect();
        div().flex().flex_col().gap_1().children(rows)
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.current();
        let now = now.map(|l| (l.id, std::mem::discriminant(&l.state), self.how_many));
        if self.turned != now {
            self.turned = now;
            self.scroll.set_offset(gpui::Point::default());
            cx.emit(DeskEvent::Turned);
        }
        let count = self.lines.list.len();
        let asks = self
            .current()
            .is_some_and(|l| matches!(l.state, State::Ask));
        let inside: Vec<AnyElement> = match self.current() {
            None => Vec::new(),
            Some(_) if self.how_many => vec![self.how_many_view(cx).into_any_element()],
            Some(line) => {
                let several = count > 1;
                let shows = (!line.wish.shows.is_empty()).then(|| {
                    let why = Some(line.wish.why.clone()).filter(|w| !w.is_empty());
                    let number = self.lines.list.iter().position(|l| l.id == line.id);
                    let number = number.map_or(0, |n| n + 1);
                    let shows = match several {
                        true => format!("{number} of {count} \u{b7} {}", line.wish.shows),
                        false => line.wish.shows.clone(),
                    };
                    // Of several only what tells them apart: the panel is low.
                    let why = why.filter(|_| !several);
                    div()
                        .child(div().truncate().child(shows))
                        .children(why.map(|w| muted(w).truncate()))
                        .into_any_element()
                });
                let list = several.then(|| self.list(line.id, cx).into_any_element());
                let asked = (several && asks).then(|| muted(QUESTION).into_any_element());
                let detail = self.detail(line, cx).into_any_element();
                // What is asked comes first: the panel may be low.
                shows
                    .into_iter()
                    .chain(asked)
                    .chain([detail])
                    .chain(list)
                    .collect()
            }
        };
        let title = match count {
            _ if self.how_many => "How many pictures?".to_owned(),
            _ if self.lines.is_over() => "The pictures are in".to_owned(),
            1 if asks => QUESTION.to_owned(),
            1 => "A picture is wanted".to_owned(),
            n => match self.lines.lacking().saturating_sub(self.chosen()) {
                0 if self.chosen() > 0 => "All pictures are chosen".to_owned(),
                0 => "All pictures are there".to_owned(),
                open => format!("{open} of {n} pictures still wanted"),
            },
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(heading(title))
            .child(
                icon_button("close-pictures", "x")
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            );
        div()
            .id("wanted-pictures")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .min_h_0()
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .max_h(px(HIGHEST))
            .when(self.alone, |d| d.w_full())
            .when(!self.alone, |d| {
                d.m_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
                    .bg(rgb(theme::SURFACE))
                    .child(head)
            })
            .children(inside.into_iter().map(|part| div().flex_none().child(part)))
    }
}
