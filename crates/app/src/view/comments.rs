//! Comments beside the page: a card for each thread next to its text, the
//! box to write in, and the lines from the text to the cards.

use std::time::{SystemTime, UNIX_EPOCH};

use ed_editor::rich::{CommentCard, CommentText, Selection, author_color};
use ed_model::doc::CommentId;
use ed_ui::prompt::{NewLine, Prompt, Submit, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, AppContext, AvailableSpace, Bounds, ContentMask, Context, Div, Element,
    ElementId, Entity, Focusable, FontWeight, GlobalElementId, InspectorElementId, KeyBinding,
    LayoutId, MouseButton, PathBuilder, Pixels, SharedString, Stateful, Style, Subscription,
    Window, actions, div, point, prelude::*, px, relative, rgba, size,
};

use super::{DocumentView, PageGeometry, SCROLLBAR_WIDTH};

actions!(word_card, [CardClose]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("WordCard > Prompt");
    vec![
        KeyBinding::new("escape", CardClose, c),
        // As in Word: Enter begins a line, Ctrl+Enter is done.
        KeyBinding::new("enter", NewLine, c),
        KeyBinding::new("ctrl-enter", Submit, c),
    ]
}

/// Width of a card where there is room, and at least.
const CARD: f32 = 250.0;
const NARROW_CARD: f32 = 170.0;
/// Between the page and the cards, and between two cards.
const GAP: f32 = 8.0;
/// How much of each empty margin of the page the cards may take: the left
/// one goes out of view, the right one goes under them.
const SPARE: f32 = 80.0;
const DAY: i64 = 86_400;

/// What is being written.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A new comment on this selection, as long as the text is the same.
    New(Selection, u64),
    Reply(CommentId),
    /// The text of a comment or an answer, in the thread.
    Edit {
        thread: CommentId,
        id: CommentId,
    },
}

struct Writing {
    what: What,
    prompt: Entity<Prompt>,
    _sent: Subscription,
}

#[derive(Default)]
pub(super) struct Notes {
    /// The card that was clicked, while its text stays selected.
    chosen: Option<(CommentId, Selection)>,
    writing: Option<Writing>,
    /// The threads in view.
    cards: Vec<CommentCard>,
    /// The page makes room for cards.
    pub shown: bool,
}

/// Where the cards go: each wants to be at a height next to its text, the
/// open one gets its wish and the others move out of the way.
fn arrange(cards: &[(f32, f32)], open: Option<usize>) -> Vec<f32> {
    let mut out: Vec<f32> = cards.iter().map(|c| c.0).collect();
    let from = open.unwrap_or(0);
    for i in from + 1..cards.len() {
        out[i] = out[i].max(out[i - 1] + cards[i - 1].1 + GAP);
    }
    for i in (0..from).rev() {
        out[i] = out[i].min(out[i + 1] - cards[i].1 - GAP);
    }
    out
}

/// Seconds since 1970 of "2026-12-22T15:04:05Z".
fn seconds(iso: &str) -> Option<i64> {
    let number = |r: std::ops::Range<usize>| iso.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let time = number(11..13).unwrap_or(0) * 3600 + number(14..16).unwrap_or(0) * 60;
    // Days since 1970 with years that start in March.
    let y = if m > 2 { y } else { y - 1 };
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year;
    Some((days - 719_468) * DAY + time + number(17..19).unwrap_or(0))
}

/// "5 min ago", or the day when it was longer ago.
fn ago(iso: &str, now: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Some(then) = seconds(iso) else {
        return String::new();
    };
    match now - then {
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..DAY => format!("{} h ago", s / 3600),
        _ => {
            let month = iso[5..7].parse::<usize>().unwrap_or(1);
            let day = iso[8..10].trim_start_matches('0');
            format!("{day} {} {}", MONTHS[(month - 1) % 12], &iso[..4])
        }
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

/// A small word to click on.
fn act(id: impl Into<ElementId>, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_1()
        .rounded_sm()
        .cursor_pointer()
        .text_color(rgb(theme::FOCUS))
        .hover(|s| s.bg(rgb(theme::HOVER)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(label)
}

impl DocumentView {
    // ---- What happens ----

    /// Opens the card of a comment whose text was just selected.
    pub(super) fn choose_comment(
        &mut self,
        id: Option<CommentId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = self.word().map(|e| e.selection());
        self.notes.chosen = id.zip(selection);
        self.selection_changed(window, cx);
    }

    /// The thread that is open: the one being written in, the one clicked,
    /// or the one the caret is in.
    fn open_thread(&self) -> Option<CommentId> {
        if let Some(w) = &self.notes.writing {
            return match w.what {
                What::New(..) => None,
                What::Reply(id) | What::Edit { thread: id, .. } => Some(id),
            };
        }
        let e = self.word()?;
        match self.notes.chosen {
            Some((id, sel)) if sel == e.selection() => Some(id),
            _ => e.comment_here(),
        }
    }

    pub(super) fn draft_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word().filter(|e| e.can_comment()) else {
            return;
        };
        self.write(What::New(e.selection(), e.changes()), "", window, cx);
    }

    fn write(&mut self, what: What, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match what {
            What::New(..) => "Write a comment",
            What::Reply(_) => "Write a reply",
            What::Edit { .. } => "Comment",
        };
        let prompt = cx.new(|cx| {
            let mut p = Prompt::new(hint, cx);
            p.set_text(text, cx);
            p
        });
        let sent = cx.subscribe_in(&prompt, window, |v: &mut Self, _, s: &Submitted, w, cx| {
            v.written(&s.0, w, cx);
        });
        window.focus(&prompt.focus_handle(cx), cx);
        self.notes.writing = Some(Writing {
            what,
            prompt,
            _sent: sent,
        });
        cx.notify();
    }

    fn written(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = self.notes.writing.take() else {
            return;
        };
        let mut open = None;
        self.word_edit(window, cx, |e| match w.what {
            What::New(sel, changes) => {
                if e.changes() == changes {
                    e.select_range(sel.anchor, sel.head);
                }
                open = e.add_comment(text);
            }
            What::Reply(id) => {
                e.reply_to_comment(id, text);
                open = Some(id);
            }
            What::Edit { thread, id } => {
                e.set_comment_text(id, text);
                open = Some(thread);
            }
        });
        window.focus(&self.focus, cx);
        self.choose_comment(open, window, cx);
    }

    fn stop_writing(&mut self, _: &CardClose, window: &mut Window, cx: &mut Context<Self>) {
        self.notes.writing = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn click_card(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        if self.notes.writing.is_some() {
            return;
        }
        let found = self.word_mut().is_some_and(|e| e.show_comment(id));
        window.focus(&self.focus, cx);
        self.choose_comment(found.then_some(id), window, cx);
    }

    // ---- What it looks like ----

    /// Before the page is drawn: which cards there are.
    pub(super) fn find_cards(&mut self) {
        let writing = self.notes.writing.is_some();
        let Some(e) = self.word_mut() else { return };
        let shown = e.has_comments() || writing;
        let cards = match shown {
            true => e.comment_cards(),
            false => Vec::new(),
        };
        self.notes.cards = cards;
        self.notes.shown = shown;
    }

    /// The page's left edge from the view's, when `free` is all the width
    /// there is and cards are beside a page `page` wide.
    /// How wide cards are beside a page `page` wide in a view `free` wide.
    fn card_width(&self, free: f32, page: f32) -> f32 {
        let left = free - (page - 2.0 * SPARE * self.zoom) - 2.0 * GAP;
        left.clamp(NARROW_CARD, CARD)
    }

    pub(super) fn left_with_cards(&self, free: f32, page: f32) -> f32 {
        let need = page + self.card_width(free, page) + 2.0 * GAP;
        let left = (free - need) / 2.0;
        left.max((free - need).max(-SPARE * self.zoom).min(super::PAGE_GAP))
    }

    fn name_line(&self, note: &CommentText, now: i64) -> Div {
        let color = author_color(&note.author);
        let first = note.author.chars().next().unwrap_or('?');
        let badge = div()
            .flex_none()
            .size(px(20.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgb(color))
            .text_color(gpui::rgb(0xffffff))
            .text_size(px(11.))
            .child(first.to_uppercase().to_string());
        let date = note.date.as_deref().map(|d| ago(d, now));
        let name = match note.author.as_str() {
            "" => "Unknown".into(),
            name => SharedString::from(name.to_string()),
        };
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(badge)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(name),
            )
            .children(date.map(|d| {
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(theme::MUTED))
                    .child(d)
            }))
    }

    /// The box to write in, with what to press.
    fn writing_box(&self, w: &Writing, cx: &mut Context<Self>) -> Div {
        let label = match w.what {
            What::New(..) => "Comment",
            What::Reply(_) => "Reply",
            What::Edit { .. } => "Save",
        };
        let prompt = w.prompt.clone();
        div()
            .key_context("WordCard")
            .on_action(cx.listener(Self::stop_writing))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_1p5()
                    .py_1()
                    .border_1()
                    .border_color(rgb(theme::FOCUS))
                    .rounded_sm()
                    .bg(rgb(theme::SURFACE))
                    .child(prompt.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        act("card-send", label)
                            .on_click(move |_, _, cx| prompt.update(cx, |p, cx| p.submit(cx))),
                    )
                    .child(
                        act("card-cancel", "Cancel")
                            .on_click(cx.listener(|v, _, w, cx| v.stop_writing(&CardClose, w, cx))),
                    ),
            )
    }

    fn card_frame(id: ElementId, color: u32, open: bool) -> Stateful<Div> {
        div()
            .id(id)
            .occlude()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(match open {
                true => gpui::rgb(color),
                false => rgb(theme::BORDER),
            })
            .bg(rgb(theme::SURFACE))
            .when(open, |d| d.shadow_md())
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .cursor_default()
    }

    fn draft_card(&self, w: &Writing, cx: &mut Context<Self>) -> AnyElement {
        let author = self.word().map_or("", |e| e.author());
        let note = CommentText {
            id: CommentId(0),
            author: author.to_string(),
            date: None,
            text: String::new(),
        };
        Self::card_frame("draft-card".into(), author_color(author), true)
            .child(self.name_line(&note, 0))
            .child(self.writing_box(w, cx))
            .into_any_element()
    }

    fn card(&self, card: &CommentCard, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = card.id;
        let now = now();
        let color = card.notes.first().map_or(0, |n| author_color(&n.author));
        let frame = Self::card_frame(("comment-card", id.0).into(), color, open)
            .when(!open, |d| d.cursor_pointer())
            .on_click(cx.listener(move |v, _, w, cx| v.click_card(id, w, cx)));
        let resolved = card.resolved.then(|| {
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::GOOD))
                .child("Resolved")
        });
        if !open {
            let more = card.notes.len().saturating_sub(1);
            let more = match more {
                0 => None,
                1 => Some("1 reply".to_string()),
                n => Some(format!("{n} replies")),
            };
            let first = card.notes.first();
            return frame
                .when(card.resolved, |d| d.opacity(0.65))
                .children(first.map(|n| self.name_line(n, now)))
                .children(first.map(|n| {
                    let lines = if card.resolved { 1 } else { 3 };
                    div().line_clamp(lines).child(n.text.clone())
                }))
                .children(more.map(|m| {
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(m)
                }))
                .children(resolved)
                .into_any_element();
        }
        let writing = self.notes.writing.as_ref();
        let edited = writing.and_then(|w| match w.what {
            What::Edit { id, .. } => Some(id),
            _ => None,
        });
        let note = |n: &CommentText, cx: &mut Context<Self>| {
            let (note, text) = (n.id, n.text.clone());
            let body = match writing.filter(|_| edited == Some(note)) {
                Some(w) => self.writing_box(w, cx),
                None => div().child(n.text.clone()),
            };
            let acts = writing.is_none().then(|| {
                let edit = act(("edit-comment", note.0), "Edit").on_click(cx.listener(
                    move |v, _, w, cx| {
                        cx.stop_propagation();
                        let what = What::Edit {
                            thread: id,
                            id: note,
                        };
                        v.write(what, &text, w, cx);
                    },
                ));
                let delete = act(("delete-comment", note.0), "Delete").on_click(cx.listener(
                    move |v, _, w, cx| {
                        cx.stop_propagation();
                        v.word_edit(w, cx, |e| {
                            e.delete_comment(note);
                        });
                    },
                ));
                div()
                    .flex()
                    .gap_1()
                    .text_size(px(11.))
                    .child(edit)
                    .child(delete)
            });
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(self.name_line(n, now))
                .child(body)
                .children(acts)
        };
        let tall = (self.viewport.1 * 0.7).max(120.0);
        let notes: Vec<Div> = card.notes.iter().map(|n| note(n, cx)).collect();
        let foot = match writing {
            Some(w) if matches!(w.what, What::Reply(_)) => Some(self.writing_box(w, cx)),
            Some(_) => None,
            None => {
                let label = if card.resolved { "Reopen" } else { "Resolve" };
                let to = !card.resolved;
                Some(
                    div()
                        .flex()
                        .gap_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(theme::BORDER))
                        .child(act("card-reply", "Reply").on_click(cx.listener(
                            move |v, _, w, cx| {
                                cx.stop_propagation();
                                v.write(What::Reply(id), "", w, cx);
                            },
                        )))
                        .child(act("card-resolve", label).on_click(cx.listener(
                            move |v, _, w, cx| {
                                cx.stop_propagation();
                                v.word_edit(w, cx, |e| {
                                    e.resolve_comment(id, to);
                                });
                            },
                        ))),
                )
            }
        };
        frame
            .child(
                div()
                    .id("card-notes")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .max_h(px(tall))
                    .overflow_y_scroll()
                    .children(notes),
            )
            .children(resolved)
            .children(foot)
            .into_any_element()
    }

    /// The cards to show: where each wants to be, its line's colour and
    /// whether it is the open one.
    fn card_elements(&mut self, cx: &mut Context<Self>) -> Vec<Card> {
        let open = self.open_thread();
        let (z, writing) = (self.zoom, self.notes.writing.as_ref());
        let mut out = Vec::new();
        for c in &self.notes.cards {
            let is = open == Some(c.id);
            out.push(Card {
                from: gpui::point(c.x * z, (c.y + c.height) * z),
                y: c.y * z,
                color: c.notes.first().map_or(0, |n| author_color(&n.author)),
                open: is,
                element: self.card(c, is, cx),
            });
        }
        if let Some(w) = writing.filter(|w| matches!(w.what, What::New(..))) {
            let element = self.draft_card(w, cx);
            let color = author_color(self.word().map_or("", |e| e.author()));
            if let Some(e) = self.word_mut() {
                let at = e.caret_box();
                let y = at.y * z;
                let k = out.partition_point(|c: &Card| c.y <= y);
                out.insert(
                    k,
                    Card {
                        from: gpui::point(at.x * z, (at.y + at.h) * z),
                        y,
                        color,
                        open: true,
                        element,
                    },
                );
            }
        }
        out
    }
}

struct Card {
    /// The foot of the line where the commented text starts, from the
    /// page's left edge and the view's top.
    from: gpui::Point<f32>,
    y: f32,
    color: u32,
    open: bool,
    element: AnyElement,
}

/// The cards and their lines, over the page.
pub(super) struct CommentLayer {
    pub view: Entity<DocumentView>,
}

pub(super) struct Placed {
    cards: Vec<(Card, gpui::Point<Pixels>)>,
    page: PageGeometry,
}

impl Element for CommentLayer {
    type RequestLayoutState = ();
    type PrepaintState = Option<Placed>;

    fn id(&self) -> Option<ElementId> {
        Some("comment-layer".into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        style.inset.left = px(0.).into();
        style.inset.top = px(0.).into();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Placed> {
        if !self.view.read(cx).notes.shown {
            return None;
        }
        let page = self.view.read(cx).page_geometry()?;
        let mut cards = self.view.update(cx, |v, cx| v.card_elements(cx));
        let free = bounds.size.width.as_f32() - SCROLLBAR_WIDTH;
        let wide = self.view.read(cx).card_width(free, page.page_width);
        let right = bounds.origin.x + px(free - wide - GAP);
        let left = page.origin.x + px(page.page_width + GAP);
        // In a narrow window only the open card covers the text.
        if right < page.origin.x + px(page.page_width * 0.75) {
            cards.retain(|c| c.open);
        }
        let x = left.min(right).max(bounds.origin.x + px(GAP));
        let room = size(
            AvailableSpace::Definite(px(wide)),
            AvailableSpace::MinContent,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let sizes: Vec<(f32, f32)> = cards
                .iter_mut()
                .map(|c| {
                    (
                        c.y,
                        c.element.layout_as_root(room, window, cx).height.as_f32(),
                    )
                })
                .collect();
            let ys = arrange(&sizes, cards.iter().position(|c| c.open));
            let cards = cards
                .into_iter()
                .zip(ys)
                .map(|(mut c, y)| {
                    let at = point(x, bounds.origin.y + px(y));
                    c.element.prepaint_at(at, window, cx);
                    (c, at)
                })
                .collect();
            Some(Placed { cards, page })
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        placed: &mut Option<Placed>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(Placed { cards, page }) = placed else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (card, at) in cards.iter() {
                let from = page.origin + point(px(card.from.x), px(card.from.y));
                let edge = (page.origin.x + px(page.page_width) - px(24.0)).min(at.x - px(16.0));
                let mut line = PathBuilder::stroke(px(if card.open { 1.5 } else { 1.0 }));
                line.move_to(from);
                line.line_to(point(edge.max(from.x), from.y));
                line.line_to(*at + point(px(0.0), px(18.0)));
                if let Ok(path) = line.build() {
                    let strength = if card.open { 0xFF } else { 0x50 };
                    window.paint_path(path, rgba(card.color << 8 | strength));
                }
            }
            for (card, _) in cards.iter_mut() {
                card.element.paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_never_overlap_and_the_open_one_is_at_its_text() {
        let cards = [(100.0, 50.0), (110.0, 40.0), (112.0, 60.0), (400.0, 30.0)];
        // From the top: each below the one before it.
        assert_eq!(arrange(&cards, None), [100.0, 158.0, 206.0, 400.0]);
        // The third stays; those above it move up.
        assert_eq!(arrange(&cards, Some(2)), [6.0, 64.0, 112.0, 400.0]);
        assert_eq!(arrange(&cards, Some(0)), arrange(&cards, None));
        assert!(arrange(&[], None).is_empty());
    }

    #[test]
    fn times_are_told_as_people_say_them() {
        assert_eq!(seconds("1970-01-02T00:00:01Z"), Some(DAY + 1));
        assert_eq!(seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
        let now = seconds("2026-12-22T15:00:00Z").unwrap();
        assert_eq!(now, 1_797_951_600);
        assert_eq!(ago("2026-12-22T14:59:30Z", now), "Just now");
        assert_eq!(ago("2026-12-22T14:55:00Z", now), "5 min ago");
        assert_eq!(ago("2026-12-22T09:00:00Z", now), "6 h ago");
        assert_eq!(ago("2026-12-02T09:00:00Z", now), "2 Dec 2026");
        // Written in Word, which gives local time as if it was UTC.
        assert_eq!(ago("2026-12-22T17:00:00Z", now), "22 Dec 2026");
        assert_eq!(ago("yesterday", now), "");
        assert_eq!(ago("2026-13-40", now), "");
        assert_eq!(ago("२०२६-१२-२२", now), "");
    }
}
