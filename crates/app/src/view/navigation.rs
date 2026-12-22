//! The headings of the document at the left of the page: a click goes to one,
//! and dragging one moves its whole chapter.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use ed_editor::rich::chapter_end;
use ed_model::doc::{BlockId, Heading};
use ed_ui::icons::icon;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, MouseButton, ScrollStrategy, SharedString, Stateful, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use super::DocumentView;

const WIDTH: f32 = 250.0;
const ROW: f32 = 26.0;
/// How much further in a heading is than one of the level above it.
const STEP: f32 = 14.0;
/// After typing the list waits for a pause: it is made from the whole
/// document.
const PAUSE: Duration = Duration::from_millis(400);

pub(super) struct NavigationPane {
    document: Entity<DocumentView>,
    focus: FocusHandle,
    headings: Rc<Vec<Heading>>,
    /// The changes of the document the list was made after.
    made: Option<u64>,
    waiting: bool,
    /// Headings whose lower ones are not shown.
    folded: HashSet<BlockId>,
    /// The heading the caret is under, and the one for the keyboard.
    here: Option<usize>,
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

/// A heading on its way to another place.
#[derive(Clone)]
struct Dragged {
    heading: BlockId,
    text: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .max_w(px(WIDTH))
            .truncate()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(self.text.clone())
    }
}

/// The headings that are seen when the ones under `folded` are not.
fn unfolded(headings: &[Heading], folded: &HashSet<BlockId>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < headings.len() {
        out.push(i);
        i = match folded.contains(&headings[i].block) {
            true => chapter_end(headings, i),
            false => i + 1,
        };
    }
    out
}

impl DocumentView {
    /// Shows or hides the list of headings.
    pub(super) fn toggle_navigation(&mut self, cx: &mut Context<Self>) {
        self.navigation = match self.navigation.take() {
            Some(_) => None,
            None if self.word().is_some() => {
                let document = cx.entity();
                Some(cx.new(|cx| NavigationPane::new(document, cx)))
            }
            None => None,
        };
        cx.notify();
    }
}

impl NavigationPane {
    fn new(document: Entity<DocumentView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(&document, |_, _, cx| cx.notify());
        NavigationPane {
            document,
            focus: cx.focus_handle(),
            headings: Rc::default(),
            made: None,
            waiting: false,
            folded: HashSet::new(),
            here: None,
            chosen: None,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    /// Makes the list again when the document changed, after a pause unless
    /// `now`.
    fn refresh(&mut self, now: bool, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let Some(e) = document.word() else { return };
        if self.made != Some(e.changes()) {
            if self.made.is_some() && !now {
                if !std::mem::replace(&mut self.waiting, true) {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PAUSE).await;
                        let _ = this.update(cx, |pane, cx| {
                            pane.waiting = false;
                            pane.refresh(true, cx);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                return;
            }
            self.made = Some(e.changes());
            self.headings = Rc::new(e.doc().headings());
            self.chosen = None;
        }
        let here = e.heading_here(&self.headings);
        if here != self.here {
            self.here = here;
            let shown = unfolded(&self.headings, &self.folded);
            let row = here.map(|h| shown.partition_point(|i| *i <= h));
            if let Some(row) = row.and_then(|r| r.checked_sub(1)) {
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
        }
    }

    /// An edit of the document, after which the list is right at once.
    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ed_editor::rich::DocEditor<super::AppShaper>),
    ) {
        self.document.update(cx, |v, cx| v.word_edit(window, cx, f));
        self.refresh(true, cx);
        cx.notify();
    }

    fn go_to(&mut self, i: usize, page: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(true, cx);
        let Some(block) = self.headings.get(i).map(|h| h.block) else {
            return;
        };
        self.chosen = Some(i);
        self.document.update(cx, |v, cx| {
            if v.word_mut().is_some_and(|e| e.go_to_heading(block)) {
                v.selection_changed(window, cx);
            }
            if page {
                window.focus(&v.focus, cx);
            }
        });
    }

    fn fold(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(h) = self.headings.get(i)
            && !self.folded.remove(&h.block)
        {
            self.folded.insert(h.block);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let shown = unfolded(&self.headings, &self.folded);
        let now = self.chosen.or(self.here).unwrap_or(0);
        let row = shown.partition_point(|i| *i <= now).saturating_sub(1);
        let key = &event.keystroke;
        let deeper = match (key.key.as_str(), key.modifiers.alt) {
            ("right", true) => Some(true),
            ("left", true) => Some(false),
            _ => None,
        };
        if let Some(deeper) = deeper
            && let Some(h) = self.headings.get(now).map(|h| h.block)
        {
            self.edit(window, cx, |e| {
                e.shift_chapter(h, deeper);
            });
            self.chosen = Some(now);
            return cx.stop_propagation();
        }
        let folded = self
            .headings
            .get(now)
            .map(|h| self.folded.contains(&h.block));
        let to = match key.key.as_str() {
            "up" => row.saturating_sub(1),
            "down" => row + 1,
            "home" => 0,
            "end" => usize::MAX,
            "enter" => return self.go_to(now, true, window, cx),
            "left" if folded == Some(false) => return self.fold(now, cx),
            "right" if folded == Some(true) => return self.fold(now, cx),
            _ => return,
        };
        cx.stop_propagation();
        let to = to.min(shown.len().saturating_sub(1));
        if let Some(i) = shown.get(to) {
            self.scroll.scroll_to_item(to, ScrollStrategy::Center);
            self.go_to(*i, false, window, cx);
        }
    }

    fn drop_on(
        &mut self,
        dragged: &Dragged,
        before: Option<BlockId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heading = dragged.heading;
        self.edit(window, cx, |e| {
            if e.move_chapter(heading, before) {
                e.go_to_heading(heading);
            }
        });
    }

    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let headings = self.headings.clone();
        let shown = unfolded(&headings, &self.folded);
        let range = range.start.min(shown.len())..range.end.min(shown.len());
        let rows = shown[range].iter();
        rows.map(|i| self.row(*i, &headings, cx).into_any_element())
            .collect()
    }

    fn row(&self, i: usize, headings: &[Heading], cx: &mut Context<Self>) -> Stateful<Div> {
        let h = &headings[i];
        let block = h.block;
        let folded = self.folded.contains(&block);
        let under = headings.get(i + 1).is_some_and(|n| n.level > h.level);
        // Inside a folded heading the caret is at that heading.
        let end = if folded {
            chapter_end(headings, i)
        } else {
            i + 1
        };
        let here = self.here.is_some_and(|k| (i..end).contains(&k));
        let text: SharedString = match h.text.is_empty() {
            true => "(no text)".into(),
            false => h.text.clone().into(),
        };
        let arrow = under.then(|| {
            let name = if folded {
                "chevron-right"
            } else {
                "chevron-down"
            };
            div()
                .id(("fold", i))
                .rounded_sm()
                .hover(|d| d.bg(rgb(theme::PRESSED)))
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.fold(i, cx);
                }))
                .child(icon(name, 14., theme::MUTED))
        });
        let dragged = Dragged {
            heading: block,
            text: text.clone(),
        };
        div()
            .id(("heading", i))
            .w_full()
            .h(px(ROW))
            .flex()
            .items_center()
            .gap_1()
            .pl(px(6.0 + STEP * f32::from(h.level.saturating_sub(1).min(8))))
            .pr_2()
            .border_t_2()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .map(|d| match here {
                true => d.bg(rgb(theme::SELECTED)),
                false => d.hover(|d| d.bg(rgb(theme::HOVER))),
            })
            .when(self.chosen == Some(i), |d| d.underline())
            .when(h.level == 1, |d| d.font_weight(FontWeight::MEDIUM))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |v, _: &ClickEvent, w, cx| v.go_to(i, true, w, cx)))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<Dragged>(|d, _, _, _| d.border_color(rgb(theme::FOCUS)))
            .on_drop(cx.listener(move |v, dragged: &Dragged, w, cx| {
                v.drop_on(dragged, Some(block), w, cx);
            }))
            .child(div().flex_none().w(px(14.)).children(arrow))
            .child(div().flex_1().min_w_0().truncate().child(text))
    }
}

impl Focusable for NavigationPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NavigationPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, cx);
        let count = unfolded(&self.headings, &self.folded).len();
        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px_2()
            .py_1p5()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Headings"))
            .child(
                div()
                    .id("close-navigation")
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::HOVER)))
                    .child(icon("x", 14., theme::TEXT))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.document.update(cx, |v, cx| {
                            v.toggle_navigation(cx);
                            w.focus(&v.focus, cx);
                        });
                    })),
            );
        let list = uniform_list(
            "headings",
            count,
            cx.processor(|v, range, _, cx| v.rows(range, cx)),
        )
        .track_scroll(&self.scroll);
        // What is let go below the last heading goes to the end.
        let rest = div()
            .id("after-headings")
            .flex_1()
            .min_h(px(ROW))
            .border_t_2()
            .border_color(gpui::transparent_black())
            .drag_over::<Dragged>(|d, _, _, _| d.border_color(rgb(theme::FOCUS)))
            .on_drop(cx.listener(|v, dragged: &Dragged, w, cx| v.drop_on(dragged, None, w, cx)));
        let body = match count {
            0 => div()
                .px_2()
                .text_color(rgb(theme::MUTED))
                .child("Give titles the style Heading 1, 2 or 3 and they are listed here: a click goes there, and dragging one moves its chapter.")
                .into_any_element(),
            n => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    list.flex_shrink_1()
                        .min_h_0()
                        .h(px(n as f32 * ROW)),
                )
                .child(rest)
                .into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .child(title)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_heading_hides_the_lower_ones() {
        let levels = [1, 2, 3, 2, 1, 3];
        let headings: Vec<_> = levels
            .iter()
            .zip(1..)
            .map(|(level, n)| Heading {
                block: BlockId(n),
                level: *level,
                text: String::new(),
            })
            .collect();
        let shown = |folded: &[usize]| {
            let folded = folded.iter().map(|i| headings[*i].block).collect();
            unfolded(&headings, &folded)
        };
        assert_eq!(shown(&[]), [0, 1, 2, 3, 4, 5]);
        assert_eq!(shown(&[1]), [0, 1, 3, 4, 5]);
        assert_eq!(shown(&[0, 1]), [0, 4, 5]);
        assert_eq!(shown(&[4]), [0, 1, 2, 3, 4]);
    }
}
