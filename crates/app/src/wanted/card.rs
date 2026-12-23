//! How the card looks: the question with its four answers, what was found
//! to choose from, the price, and what came.

use ed_ai_client::{License, Photo};
use ed_ui::Kind;
use ed_ui::controls::{check, choice, field, heading, icon_button, muted, small_button};
use ed_ui::names::Named;
use ed_ui::shape_picker::icon_tile;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, Context, Div, KeyDownEvent, ObjectFit, SharedString, Stateful, Window, div, img,
    prelude::*, px,
};

use crate::ai::settings::dollars;

use super::choice::{Line, Source, State, advice, price_words};
use super::desk::{Desk, DeskEvent};

const QUESTION: &str = "Where should it come from?";
const THUMB: (f32, f32) = (88., 66.);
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
        State::Mine(_) | State::Photos(_) | State::Icons(_) => "Choose one",
        State::Busy(what) => what,
        State::Price => "Paint it?",
        State::Done(_) => "In its place",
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
        let number = e.keystroke.key.parse::<usize>().ok();
        let source = number.and_then(|n| Source::ALL.get(n.checked_sub(1)?));
        let asks = |l: &&Line| matches!(l.state, State::Ask);
        let id = self.current().filter(asks).map(|l| l.id);
        if let (Some(&source), Some(id)) = (source, id) {
            cx.stop_propagation();
            self.answer(id, source, window, cx);
        }
    }

    fn sources(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let known = !line.wish.shows.is_empty();
        let (best, reason) = advice(&line.wish);
        let rows =
            Source::ALL.into_iter().enumerate().map(|(i, source)| {
                let best = known && source == best;
                let missing = match source {
                    Source::Painted => self.offer.as_ref().err().cloned(),
                    _ => None,
                };
                let about = match (&missing, source) {
                    (Some(reason), _) => reason.clone(),
                    _ if best => format!("Best: {reason}"),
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
        let some = !self.words.read(cx).text().trim().is_empty();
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
            .when(!self.alone, |d| {
                d.child(
                    small_button("no-picture", "No picture here", false)
                        .on_click(cx.listener(move |this, _, _, cx| this.leave_out(id, cx))),
                )
            })
    }

    fn thumb(&self, key: &str) -> Div {
        let image = self.previews.get(key).cloned().flatten();
        div()
            .w(px(THUMB.0))
            .h(px(THUMB.1))
            .rounded_sm()
            .overflow_hidden()
            .bg(rgb(theme::PANEL))
            .children(image.map(|i| img(i).size_full().object_fit(ObjectFit::Cover)))
    }

    fn photo(&self, id: u64, n: usize, photo: &Photo, cx: &mut Context<Self>) -> Stateful<Div> {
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
            .child(self.thumb(&photo.preview))
            .child(muted(by).text_size(px(10.)).truncate())
            .child(
                muted(photo.license_name.clone())
                    .text_size(px(10.))
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_photo(id, taken.clone(), cx)))
    }

    fn photos_view(&self, id: u64, photos: &[Photo], cx: &mut Context<Self>) -> Div {
        let tiles = photos.iter().enumerate();
        let tiles: Vec<_> = tiles.map(|(n, p)| self.photo(id, n, p, cx)).collect();
        let alike = photos.iter().any(|p| p.license == License::BySa);
        let list = self.kind != Kind::Excel;
        div()
            .flex()
            .flex_col()
            .gap_2()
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

    fn price_view(&self, id: u64, cx: &mut Context<Self>) -> Div {
        let mut all = self.lines.to_paint();
        if !all.contains(&id) {
            all.push(id);
        }
        let button = |name: &'static str, ids: Vec<u64>, cx: &mut Context<Self>| {
            let count = ids.len();
            match self.price(count) {
                Ok(each) => div().child(
                    small_button(
                        name,
                        format!("Paint {}", price_words(count, each)),
                        name == "paint-all",
                    )
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(DeskEvent::Paint(ids.clone()))),
                    ),
                ),
                Err(reason) => muted(reason),
            }
        };
        let several = all.len() > 1;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(muted(
                "The description goes to the service that paints. You pay it with your key.",
            ))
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
    }

    fn detail(&self, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let body = div().flex().flex_col().gap_2();
        match &line.state {
            State::Ask => body.child(self.sources(line, cx)),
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
                        .child(self.thumb(key))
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
            State::Busy(what) => body.child(muted(*what)).child(
                div().flex().child(
                    small_button("stop-pictures", "Stop", false)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ),
            ),
            State::Photos(photos) => body
                .child(self.photos_view(id, photos, cx))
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
                .child(self.price_view(id, cx))
                .child(self.others(id, cx)),
            State::Done(what) => {
                let painted = line.source == Some(Source::Painted);
                body.child(muted(what.clone()))
                    .when(painted, |d| {
                        d.child(div().flex().child(
                            small_button("paint-again", "Paint it again", false).on_click(
                                cx.listener(move |this, _, _, cx| this.paint_again(id, cx)),
                            ),
                        ))
                    })
                    .child(self.others(id, cx))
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
            State::Away => body.child(self.others(id, cx)),
        }
    }

    /// Several pictures, a line each. The open one is chosen.
    fn list(&self, open: u64, cx: &mut Context<Self>) -> Div {
        let rows = self.lines.list.iter().enumerate().map(|(n, line)| {
            let id = line.id;
            let words = format!(
                "{}. {} \u{b7} {}",
                n + 1,
                short(&line.wish.shows, 34),
                stands(&line.state)
            );
            choice(("wanted", n), words, id == open)
                .text_size(px(12.))
                .px_2()
                .py_0()
                .truncate()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open = Some(id);
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();
        div().flex().flex_col().gap_1().children(rows)
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.lines.list.len();
        let asks = self
            .current()
            .is_some_and(|l| matches!(l.state, State::Ask));
        let inside: Vec<AnyElement> = match self.current() {
            None => Vec::new(),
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
                let detail = self.detail(line, cx).into_any_element();
                // What is asked comes first: the panel may be low.
                shows.into_iter().chain([detail]).chain(list).collect()
            }
        };
        let title = match count {
            _ if asks => QUESTION.to_owned(),
            _ if self.lines.is_over() => "The pictures are in".to_owned(),
            1 => "A picture is wanted".to_owned(),
            n => format!("{n} pictures are wanted"),
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(heading(title))
            .child(
                icon_button("close-pictures", "x")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DeskEvent::Close))),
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
